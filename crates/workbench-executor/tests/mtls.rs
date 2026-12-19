//! CT17 — certificado de cliente (mTLS) de ponta a ponta.
//!
//! Gera uma CA, um certificado de servidor e um de cliente (rcgen), sobe um
//! servidor TLS local (tokio-rustls) que EXIGE certificado de cliente assinado
//! pela CA e executa requisições com identidade PEM e PFX/P12.

mod common;

use common::request;
use rcgen::{BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, Issuer, KeyPair};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::server::WebPkiClientVerifier;
use tokio_rustls::rustls::{RootCertStore, ServerConfig};
use workbench_core::*;
use workbench_executor::{CancellationToken, Executor, ExecutorConfig};

struct Pki {
    dir: tempfile::TempDir,
    ca_pem: String,
    ca_der: CertificateDer<'static>,
    server_cert: CertificateDer<'static>,
    server_key: Vec<u8>,
    client_cert_pem: String,
    client_cert_der: Vec<u8>,
    client_key_pem: String,
    client_key_der: Vec<u8>,
}

impl Pki {
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
}

fn pki() -> Pki {
    let ca_key = KeyPair::generate().unwrap();
    let mut ca_params = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params.distinguished_name = DistinguishedName::new();
    ca_params.distinguished_name.push(DnType::CommonName, "Workbench Teste CA");
    let ca_cert = ca_params.self_signed(&ca_key).unwrap();
    let issuer = Issuer::new(ca_params, ca_key);

    let server_key = KeyPair::generate().unwrap();
    let server_params = CertificateParams::new(vec!["localhost".to_string()]).unwrap();
    let server_cert = server_params.signed_by(&server_key, &issuer).unwrap();

    let client_key = KeyPair::generate().unwrap();
    let mut client_params = CertificateParams::new(Vec::<String>::new()).unwrap();
    client_params.distinguished_name.push(DnType::CommonName, "cliente-teste");
    let client_cert = client_params.signed_by(&client_key, &issuer).unwrap();

    let p = Pki {
        dir: tempfile::tempdir().unwrap(),
        ca_pem: ca_cert.pem(),
        ca_der: ca_cert.der().clone(),
        server_cert: server_cert.der().clone(),
        server_key: server_key.serialize_der(),
        client_cert_pem: client_cert.pem(),
        client_cert_der: client_cert.der().to_vec(),
        client_key_pem: client_key.serialize_pem(),
        client_key_der: client_key.serialize_der(),
    };
    std::fs::write(p.path("ca.pem"), &p.ca_pem).unwrap();
    std::fs::write(p.path("cliente.crt"), &p.client_cert_pem).unwrap();
    std::fs::write(p.path("cliente.key"), &p.client_key_pem).unwrap();
    p
}

fn write_p12(p: &Pki, password: &str) -> PathBuf {
    use p12_keystore::{Certificate, KeyStore, KeyStoreEntry, PrivateKey, PrivateKeyChain};
    let mut ks = KeyStore::new();
    let chain = PrivateKeyChain::new(
        p12_keystore::LocalKeyId(vec![1u8, 2, 3, 4]),
        PrivateKey::from_der(&p.client_key_der).unwrap(),
        [Certificate::from_der(&p.client_cert_der).unwrap(), Certificate::from_der(&p.ca_der).unwrap()],
    );
    ks.add_entry("cliente", KeyStoreEntry::PrivateKeyChain(chain));
    let bytes = ks.writer(password).write().unwrap();
    let path = p.path("cliente.p12");
    std::fs::write(&path, bytes).unwrap();
    path
}

/// Servidor HTTPS que exige certificado de cliente. Responde 200 com o número de
/// certificados apresentados pelo cliente.
async fn spawn_mtls(p: &Pki) -> u16 {
    let mut roots = RootCertStore::empty();
    roots.add(p.ca_der.clone()).unwrap();
    let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
    let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone()).build().unwrap();
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_client_cert_verifier(verifier)
        .with_single_cert(
            vec![p.server_cert.clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(p.server_key.clone())),
        )
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else { return };
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(tcp).await else { return };
                let certs = tls.get_ref().1.peer_certificates().map_or(0, <[_]>::len);
                let mut buf = vec![0u8; 4096];
                let _ = tls.read(&mut buf).await;
                let body = format!("certificados do cliente: {certs}");
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = tls.write_all(resp.as_bytes()).await;
                let _ = tls.shutdown().await;
            });
        }
    });
    port
}

fn req(port: u16, ca: &Path, identity: Option<ClientIdentity>) -> HttpRequest {
    let mut r = request(Method::Get, &format!("https://localhost:{port}/"));
    r.settings.tls.use_builtin_roots = false;
    r.settings.tls.extra_ca_certs = vec![ca.to_path_buf()];
    r.settings.tls.client_identity = identity;
    r
}

async fn run(r: &HttpRequest) -> Result<HttpResponse, ExecutionError> {
    Executor::new(ExecutorConfig { default_proxy: ProxyMode::Direct }).execute(r, &CancellationToken::new()).await
}

#[tokio::test]
async fn ct17_mtls_with_pem_identity() {
    let p = pki();
    let port = spawn_mtls(&p).await;
    let identity = ClientIdentity::Pem { cert_path: p.path("cliente.crt"), key_path: Some(p.path("cliente.key")) };
    let resp = run(&req(port, &p.path("ca.pem"), Some(identity))).await.unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(String::from_utf8_lossy(&resp.body.head), "certificados do cliente: 1");
}

#[tokio::test]
async fn ct17_mtls_with_pkcs12_identity() {
    let p = pki();
    let port = spawn_mtls(&p).await;
    let path = write_p12(&p, "s3nha");
    let identity = ClientIdentity::Pkcs12 { path, password: Secret::new("s3nha") };
    let resp = run(&req(port, &p.path("ca.pem"), Some(identity))).await.unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(String::from_utf8_lossy(&resp.body.head), "certificados do cliente: 2", "folha + CA do P12");
}

#[tokio::test]
async fn pkcs12_wrong_password_is_a_clear_validation_error() {
    let p = pki();
    let port = spawn_mtls(&p).await;
    let path = write_p12(&p, "certa");
    let identity = ClientIdentity::Pkcs12 { path, password: Secret::new("errada") };
    let err = run(&req(port, &p.path("ca.pem"), Some(identity))).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    assert!(err.message.contains("Senha do PFX/P12 incorreta"), "{}", err.message);
    assert!(!format!("{err:?}").contains("errada"), "a senha não aparece no erro");
}

#[tokio::test]
async fn mtls_without_client_certificate_fails_as_transport_error() {
    let p = pki();
    let port = spawn_mtls(&p).await;
    let err = run(&req(port, &p.path("ca.pem"), None)).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Tls, "{}", err.message);
    assert!(err.message.contains("certificado de cliente"), "{}", err.message);
}

#[tokio::test]
async fn diagnose_offers_client_certificate() {
    let p = pki();
    let port = spawn_mtls(&p).await;
    let mut r = request(Method::Get, &format!("https://localhost:{port}/"));
    r.settings.tls.extra_ca_certs.push(p.path("ca.pem"));
    let d = workbench_executor::diagnose::diagnose(&r, &CancellationToken::new()).await.unwrap();
    let tls_step = d.steps.last().unwrap();
    assert!(!tls_step.ok, "sem certificado de cliente o servidor recusa: {tls_step:?}");
    assert!(tls_step.detail.contains("certificado de cliente"), "{}", tls_step.detail);

    r.settings.tls.client_identity = Some(ClientIdentity::Pem { cert_path: p.path("cliente.crt"), key_path: Some(p.path("cliente.key")) });
    let d = workbench_executor::diagnose::diagnose(&r, &CancellationToken::new()).await.unwrap();
    assert!(d.ok(), "{:#?}", d.steps);
    let tls = d.tls.unwrap();
    assert!(tls.verified && tls.client_certificate);
}
