//! Diagnóstico de conexão (DNS, TCP, TLS e cadeia) contra servidores locais.

use rcgen::{BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, Issuer, KeyPair};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use workbench_core::diagnostics::DiagStepKind;
use workbench_core::*;
use workbench_executor::CancellationToken;
use workbench_executor::diagnose::diagnose;

struct Server {
    port: u16,
    ca_path: std::path::PathBuf,
    /// Bytes de aplicação recebidos (o diagnóstico não deve enviar nenhum).
    received: Arc<AtomicUsize>,
    _dir: tempfile::TempDir,
}

async fn tls_server(alpn: &[&str]) -> Server {
    let ca_key = KeyPair::generate().unwrap();
    let mut ca_params = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params.distinguished_name = DistinguishedName::new();
    ca_params.distinguished_name.push(DnType::CommonName, "Diag CA");
    let ca_cert = ca_params.self_signed(&ca_key).unwrap();
    let issuer = Issuer::new(ca_params, ca_key);
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(vec!["localhost".to_string()]).unwrap();
    params.distinguished_name.push(DnType::CommonName, "localhost");
    let cert = params.signed_by(&key, &issuer).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let ca_path = dir.path().join("ca.pem");
    std::fs::write(&ca_path, ca_cert.pem()).unwrap();

    let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone(), ca_cert.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        )
        .unwrap();
    config.alpn_protocols = alpn.iter().map(|p| p.as_bytes().to_vec()).collect();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let received = Arc::new(AtomicUsize::new(0));
    let r = received.clone();
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else { return };
            let acceptor = acceptor.clone();
            let r = r.clone();
            tokio::spawn(async move {
                use tokio::io::AsyncReadExt;
                let Ok(mut tls) = acceptor.accept(tcp).await else { return };
                let mut buf = vec![0u8; 1024];
                while let Ok(n) = tls.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    r.fetch_add(n, Ordering::SeqCst);
                }
            });
        }
    });
    Server { port, ca_path, received, _dir: dir }
}

fn req(url: &str) -> HttpRequest {
    let mut r = HttpRequest::new(Method::Get, url);
    r.settings.proxy = ProxyMode::Direct;
    r
}

#[tokio::test]
async fn tls_with_extra_ca_is_verified_and_sends_no_http() {
    let s = tls_server(&["h2", "http/1.1"]).await;
    let mut r = req(&format!("https://localhost:{}/x", s.port));
    r.settings.tls.extra_ca_certs.push(s.ca_path.clone());
    let d = diagnose(&r, &CancellationToken::new()).await.unwrap();
    assert!(d.ok(), "{:#?}", d.steps);
    let kinds: Vec<DiagStepKind> = d.steps.iter().map(|s| s.kind).collect();
    assert_eq!(kinds, vec![DiagStepKind::Dns, DiagStepKind::Tcp, DiagStepKind::Tls]);
    assert!(d.steps[0].duration_ms.is_some() && !d.addresses.is_empty());
    let tls = d.tls.unwrap();
    assert!(tls.verified, "{:?}", tls.verification_message);
    assert_eq!(tls.alpn.as_deref(), Some("h2"));
    assert!(tls.version.starts_with("TLS 1."));
    assert_eq!(tls.chain.len(), 2);
    assert_eq!(tls.chain[0].dns_names, vec!["localhost"]);
    assert!(tls.chain[0].subject.contains("localhost") && tls.chain[0].issuer.contains("Diag CA"));
    assert!(tls.chain[1].is_ca && tls.chain[1].self_signed && !tls.chain[0].is_ca);
    assert!(tls.chain[0].days_left > 300 && tls.chain[0].public_key.starts_with("EC"));
    assert_eq!(tls.chain[0].sha256.len(), 32 * 3 - 1);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(s.received.load(Ordering::SeqCst), 0, "nenhum byte HTTP enviado");

    // HTTP/1.1 apenas: ALPN oferece só http/1.1.
    r.settings.http_version = HttpVersionPref::Http1Only;
    let tls = diagnose(&r, &CancellationToken::new()).await.unwrap().tls.unwrap();
    assert_eq!((tls.alpn.as_deref(), tls.alpn_offered), (Some("http/1.1"), vec!["http/1.1".to_string()]));
}

#[tokio::test]
async fn untrusted_chain_is_still_shown() {
    let s = tls_server(&[]).await;
    let r = req(&format!("https://localhost:{}/", s.port));
    let d = diagnose(&r, &CancellationToken::new()).await.unwrap();
    let tls = d.tls.unwrap();
    assert!(!tls.verified);
    assert!(tls.verification_message.unwrap().contains("autoridade desconhecida"));
    assert_eq!(tls.chain.len(), 2);
    assert!(tls.alpn.is_none() && d.notes.iter().any(|n| n.contains("ALPN")));

    let mut off = r.clone();
    off.settings.tls.verify = false;
    let tls = diagnose(&off, &CancellationToken::new()).await.unwrap().tls.unwrap();
    assert!(tls.verification_message.unwrap().contains("desligada"));
}

#[tokio::test]
async fn http_dns_and_tcp_failures() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let d = diagnose(&req(&format!("http://127.0.0.1:{port}/")), &CancellationToken::new()).await.unwrap();
    assert!(d.ok() && d.tls.is_none());
    assert_eq!(d.steps[0].duration_ms, None, "IP dispensa DNS");
    assert_eq!(d.connected_to.as_deref(), Some(format!("127.0.0.1:{port}").as_str()));
    drop(l);

    let d = diagnose(&req(&format!("http://127.0.0.1:{port}/")), &CancellationToken::new()).await.unwrap();
    let tcp = d.steps.last().unwrap();
    assert!(!tcp.ok && tcp.kind == DiagStepKind::Tcp);
    assert_eq!(tcp.error.as_ref().unwrap().kind, ErrorKind::Connection);
    assert!(tcp.error.as_ref().unwrap().details[0].contains("recusada"));

    let d = diagnose(&req("http://nao-existe.invalid/"), &CancellationToken::new()).await.unwrap();
    assert_eq!(d.steps.len(), 1);
    assert_eq!(d.steps[0].error.as_ref().unwrap().kind, ErrorKind::Dns);
}
