//! Diagnóstico de conexão: mede DNS, TCP e TLS separadamente (o reqwest não expõe
//! essas etapas) e lê a sessão TLS e a cadeia de certificados.
//!
//! Nenhum byte HTTP é enviado: a conexão é aberta, o TLS é negociado e a conexão é
//! fechada. As configurações da requisição são respeitadas: timeout de conexão,
//! CAs adicionais, uso das CAs do sistema, validação ligada/desligada, certificado
//! de cliente e ALPN conforme a versão HTTP escolhida. Proxies não são usados (a
//! conexão é direta ao servidor) e isso é informado nas notas.
//!
//! Para mostrar a cadeia mesmo quando ela não é confiável, o verificador registra
//! o resultado da validação real e deixa a negociação terminar. Com certificado de
//! cliente configurado, uma cadeia não confiável encerra a negociação antes de o
//! certificado do cliente ser enviado.

use crate::cancelled;
use crate::classify::{connect_reason, describe_tls};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use sha2::Digest as _;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use workbench_core::diagnostics::{CertInfo, ConnectionDiagnosis, DiagStep, DiagStepKind, TlsInfo};
use workbench_core::{ErrorKind, ExecutionError, HttpRequest, HttpVersionPref, Phase, ProxyMode};

/// Espera por um alerta do servidor logo após a negociação (recusa do certificado
/// de cliente no TLS 1.3). Não entra no tempo medido do TLS.
const POST_HANDSHAKE_WAIT: Duration = Duration::from_millis(300);

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn step(kind: DiagStepKind, d: Option<Duration>, detail: impl Into<String>) -> DiagStep {
    DiagStep { kind, duration_ms: d.map(ms), ok: true, detail: detail.into(), error: None }
}

fn failed(kind: DiagStepKind, d: Duration, error: ExecutionError) -> DiagStep {
    DiagStep { kind, duration_ms: Some(ms(d)), ok: false, detail: error.message.clone(), error: Some(error) }
}

/// Verificador que guarda a cadeia e o resultado da validação real.
#[derive(Debug)]
struct Recording {
    inner: Option<Arc<dyn ServerCertVerifier>>,
    chain: Mutex<Vec<CertificateDer<'static>>>,
    outcome: Mutex<Option<Result<(), rustls::Error>>>,
    /// Interromper se a cadeia não for confiável (há certificado de cliente).
    strict: bool,
    schemes: Vec<SignatureScheme>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl ServerCertVerifier for Recording {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let mut chain = vec![end_entity.clone().into_owned()];
        chain.extend(intermediates.iter().map(|c| c.clone().into_owned()));
        if let Ok(mut c) = self.chain.lock() {
            *c = chain;
        }
        let result = match &self.inner {
            Some(v) => v.verify_server_cert(end_entity, intermediates, server_name, ocsp, now).map(|_| ()),
            None => Ok(()),
        };
        if let Ok(mut o) = self.outcome.lock() {
            *o = Some(result.clone());
        }
        match result {
            Err(e) if self.strict => Err(e),
            _ => Ok(ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes.clone()
    }
}

fn alpn_for(pref: HttpVersionPref) -> Vec<String> {
    match pref {
        HttpVersionPref::Http1Only => vec!["http/1.1".into()],
        HttpVersionPref::Http2Only => vec!["h2".into()],
        HttpVersionPref::Auto | HttpVersionPref::Http3 => vec!["h2".into(), "http/1.1".into()],
    }
}

/// Diagnostica a conexão com o servidor da requisição (já resolvida e validada).
pub async fn diagnose(req: &HttpRequest, cancel: &CancellationToken) -> Result<ConnectionDiagnosis, ExecutionError> {
    let prepared = req.prepare();
    let url = url::Url::parse(&prepared.url)
        .map_err(|e| ExecutionError::new(ErrorKind::Validation, Phase::Prepare, format!("URL inválida: {e}.")))?;
    let host = url
        .host_str()
        .ok_or_else(|| ExecutionError::new(ErrorKind::Validation, Phase::Prepare, "A URL não tem host."))?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    let port = url.port_or_known_default().unwrap_or(80);
    let https = url.scheme() == "https";
    let timeout = req.settings.timeouts.connect_ms.map(Duration::from_millis).unwrap_or(Duration::from_secs(30));
    let started = Instant::now();
    let mut d = ConnectionDiagnosis {
        host: host.clone(),
        port,
        steps: Vec::new(),
        addresses: Vec::new(),
        connected_to: None,
        tls: None,
        notes: vec!["Nenhuma requisição HTTP é enviada: a conexão é aberta, o TLS é negociado e a conexão é fechada.".into()],
        total_ms: 0.0,
    };
    match &req.settings.proxy {
        ProxyMode::Direct => {}
        ProxyMode::Custom(_) => d.notes.push("A requisição usa um proxy, mas o diagnóstico conecta direto ao servidor; o caminho real passa pelo proxy.".into()),
        ProxyMode::System | ProxyMode::Inherit => {
            d.notes.push("O diagnóstico conecta direto ao servidor. Se houver proxy do sistema ou global, o envio real passa por ele.".into())
        }
    }
    let finish = |mut d: ConnectionDiagnosis, waited: Duration| {
        d.total_ms = ms(started.elapsed().saturating_sub(waited));
        Ok(d)
    };

    // DNS
    let addrs: Vec<SocketAddr> = if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        d.steps.push(step(DiagStepKind::Dns, None, "Não necessário: o host já é um endereço IP."));
        vec![SocketAddr::new(ip, port)]
    } else {
        let t = Instant::now();
        let lookup = tokio::time::timeout(timeout, tokio::net::lookup_host((host.as_str(), port)));
        let result = tokio::select! {
            _ = cancel.cancelled() => return Err(cancelled(Phase::Connect)),
            r = lookup => r,
        };
        match result {
            Ok(Ok(list)) => {
                let mut v: Vec<SocketAddr> = Vec::new();
                for a in list {
                    if !v.contains(&a) {
                        v.push(a);
                    }
                }
                let shown: Vec<String> = v.iter().map(|a| a.ip().to_string()).collect();
                d.steps.push(step(DiagStepKind::Dns, Some(t.elapsed()), format!("{} endereço(s): {}", v.len(), shown.join(", "))));
                v
            }
            Ok(Err(e)) => {
                let err = ExecutionError::new(ErrorKind::Dns, Phase::Connect, format!("Não foi possível resolver \"{host}\" (DNS)."))
                    .with_details(vec![e.to_string()]);
                d.steps.push(failed(DiagStepKind::Dns, t.elapsed(), err));
                return finish(d, Duration::ZERO);
            }
            Err(_) => {
                let err = ExecutionError::new(ErrorKind::Timeout, Phase::Connect, format!("A resolução DNS passou do limite de {} ms.", timeout.as_millis()));
                d.steps.push(failed(DiagStepKind::Dns, t.elapsed(), err));
                return finish(d, Duration::ZERO);
            }
        }
    };
    d.addresses = addrs.iter().map(|a| a.ip().to_string()).collect();

    // TCP: tenta os endereços na ordem, como o motor.
    let mut stream = None;
    let mut tcp_failures = Vec::new();
    let t_all = Instant::now();
    for addr in &addrs {
        let t = Instant::now();
        let connect = tokio::time::timeout(timeout, tokio::net::TcpStream::connect(addr));
        let r = tokio::select! {
            _ = cancel.cancelled() => return Err(cancelled(Phase::Connect)),
            r = connect => r,
        };
        match r {
            Ok(Ok(s)) => {
                stream = Some((s, *addr, t.elapsed()));
                break;
            }
            Ok(Err(e)) => tcp_failures.push(format!("{addr}: {}", connect_reason(Some(&e), &e.to_string().to_ascii_lowercase()))),
            Err(_) => tcp_failures.push(format!("{addr}: sem resposta em {} ms.", timeout.as_millis())),
        }
    }
    let Some((tcp, addr, tcp_time)) = stream else {
        let err = ExecutionError::new(ErrorKind::Connection, Phase::Connect, format!("Não foi possível conectar a {host}:{port}."))
            .with_details(tcp_failures);
        d.steps.push(failed(DiagStepKind::Tcp, t_all.elapsed(), err));
        return finish(d, Duration::ZERO);
    };
    let _ = tcp.set_nodelay(true);
    let mut detail = format!("Conectado a {addr}");
    if !tcp_failures.is_empty() {
        detail.push_str(&format!(" (antes falhou: {})", tcp_failures.join("; ")));
    }
    d.steps.push(step(DiagStepKind::Tcp, Some(tcp_time), detail));
    d.connected_to = Some(addr.to_string());

    if !https {
        d.notes.push("URL http://: não há negociação TLS.".into());
        return finish(d, Duration::ZERO);
    }

    // TLS
    let tls = &req.settings.tls;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let inner: Option<Arc<dyn ServerCertVerifier>> = if !tls.verify {
        None
    } else {
        let extra = crate::tls::extra_roots(tls)?;
        let v: Arc<dyn ServerCertVerifier> = if tls.use_builtin_roots {
            Arc::new(rustls_platform_verifier::Verifier::new_with_extra_roots(extra, provider.clone()).map_err(|e| {
                ExecutionError::new(ErrorKind::Tls, Phase::TlsHandshake, "Não foi possível carregar as autoridades certificadoras do sistema.")
                    .with_details(vec![e.to_string()])
            })?)
        } else {
            let mut roots = rustls::RootCertStore::empty();
            for c in extra {
                roots.add(c).map_err(|e| {
                    ExecutionError::new(ErrorKind::Validation, Phase::Prepare, "Certificado de CA inválido.").with_details(vec![e.to_string()])
                })?;
            }
            rustls::client::WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone()).build().map_err(|e| {
                ExecutionError::new(ErrorKind::Validation, Phase::Prepare, "Nenhuma autoridade certificadora configurada.").with_details(vec![e.to_string()])
            })?
        };
        Some(v)
    };
    let recording = Arc::new(Recording {
        schemes: provider.signature_verification_algorithms.supported_schemes(),
        inner,
        chain: Mutex::new(Vec::new()),
        outcome: Mutex::new(None),
        strict: tls.client_identity.is_some(),
        provider: provider.clone(),
    });
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| ExecutionError::new(ErrorKind::Internal, Phase::TlsHandshake, "Configuração TLS inválida.").with_details(vec![e.to_string()]))?
        .dangerous()
        .with_custom_certificate_verifier(recording.clone());
    let mut config = match &tls.client_identity {
        None => builder.with_no_client_auth(),
        Some(id) => {
            let (certs, key) = crate::tls::identity_rustls(id)?;
            builder.with_client_auth_cert(certs, key).map_err(|e| {
                ExecutionError::new(ErrorKind::Validation, Phase::Prepare, "Certificado de cliente recusado pelo TLS.").with_details(vec![e.to_string()])
            })?
        }
    };
    let offered = alpn_for(req.settings.http_version);
    config.alpn_protocols = offered.iter().map(|p| p.as_bytes().to_vec()).collect();
    let name = ServerName::try_from(host.clone())
        .map_err(|_| ExecutionError::new(ErrorKind::Validation, Phase::Prepare, format!("\"{host}\" não é um nome de servidor válido para TLS.")))?;
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let t = Instant::now();
    let handshake = tokio::time::timeout(timeout, connector.connect(name, tcp));
    let r = tokio::select! {
        _ = cancel.cancelled() => return Err(cancelled(Phase::TlsHandshake)),
        r = handshake => r,
    };
    let chain: Vec<CertInfo> = recording.chain.lock().map(|c| c.iter().map(|der| cert_info(der)).collect()).unwrap_or_default();
    let outcome = recording.outcome.lock().ok().and_then(|o| o.clone());
    let (verified, verification_message) = match (&outcome, tls.verify) {
        (_, false) => (false, Some("Validação TLS desligada nesta requisição: a cadeia não foi conferida.".to_string())),
        (Some(Ok(())), true) => (true, None),
        (Some(Err(e)), true) => (false, Some(describe_tls(e))),
        (None, true) => (false, Some("O servidor não chegou a apresentar o certificado.".to_string())),
    };
    let elapsed = t.elapsed();
    // No TLS 1.3 o servidor confere o certificado do cliente depois que o cliente
    // termina a negociação: uma recusa chega como alerta logo em seguida. Espera um
    // instante por esse alerta (sem enviar nada).
    let mut waited = Duration::ZERO;
    let r = match r {
        Ok(Ok(mut stream)) => {
            use tokio::io::AsyncReadExt as _;
            let mut one = [0u8; 1];
            let w = Instant::now();
            let read = tokio::time::timeout(POST_HANDSHAKE_WAIT, stream.read(&mut one)).await;
            waited = w.elapsed();
            match read {
                Ok(Err(e)) => Ok(Err(e)),
                Ok(Ok(0)) => {
                    d.notes.push("O servidor fechou a conexão logo após a negociação TLS.".into());
                    Ok(Ok(stream))
                }
                _ => Ok(Ok(stream)),
            }
        }
        other => other,
    };
    match r {
        Ok(Ok(mut stream)) => {
            let (_, conn) = stream.get_ref();
            let version = match conn.protocol_version() {
                Some(rustls::ProtocolVersion::TLSv1_3) => "TLS 1.3".to_string(),
                Some(rustls::ProtocolVersion::TLSv1_2) => "TLS 1.2".to_string(),
                Some(v) => format!("{v:?}"),
                None => "desconhecida".into(),
            };
            let cipher_suite = conn.negotiated_cipher_suite().map(|c| format!("{:?}", c.suite())).unwrap_or_default();
            let alpn = conn.alpn_protocol().map(|p| String::from_utf8_lossy(p).into_owned());
            let mut detail = format!("{version}, {cipher_suite}");
            if let Some(a) = &alpn {
                detail.push_str(&format!(", ALPN {a}"));
            }
            if !verified {
                detail.push_str(" (cadeia não confiável)");
            }
            d.steps.push(step(DiagStepKind::Tls, Some(elapsed), detail));
            if alpn.is_none() {
                d.notes.push("O servidor não negociou protocolo por ALPN: o motor usará HTTP/1.1.".into());
            }
            d.tls = Some(TlsInfo {
                version,
                cipher_suite,
                alpn,
                alpn_offered: offered,
                verified,
                verification_message,
                chain,
                client_certificate: tls.client_identity.is_some(),
            });
            use tokio::io::AsyncWriteExt as _;
            let _ = tokio::time::timeout(Duration::from_secs(2), stream.shutdown()).await;
        }
        Ok(Err(e)) => {
            let msg = e
                .get_ref()
                .and_then(|inner| inner.downcast_ref::<rustls::Error>())
                .map(describe_tls)
                .unwrap_or_else(|| format!("Falha na negociação TLS: {}", connect_reason(Some(&e), &e.to_string().to_ascii_lowercase())));
            let err = ExecutionError::new(ErrorKind::Tls, Phase::TlsHandshake, msg).with_details(vec![e.to_string()]);
            d.steps.push(failed(DiagStepKind::Tls, elapsed, err));
            if !chain.is_empty() {
                d.tls = Some(TlsInfo {
                    version: String::new(),
                    cipher_suite: String::new(),
                    alpn: None,
                    alpn_offered: offered,
                    verified,
                    verification_message,
                    chain,
                    client_certificate: tls.client_identity.is_some(),
                });
            }
        }
        Err(_) => {
            let err = ExecutionError::new(ErrorKind::Timeout, Phase::TlsHandshake, format!("A negociação TLS passou do limite de {} ms.", timeout.as_millis()));
            d.steps.push(failed(DiagStepKind::Tls, elapsed, err));
        }
    }
    finish(d, waited)
}

fn hex_colon(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

/// Lê os campos de um certificado. Certificados que não puderem ser lidos aparecem
/// com o motivo no assunto.
pub(crate) fn cert_info(der: &CertificateDer<'_>) -> CertInfo {
    use x509_parser::prelude::*;
    let sha256 = hex_colon(&sha2::Sha256::digest(der.as_ref()));
    let Ok((_, cert)) = parse_x509_certificate(der.as_ref()) else {
        return CertInfo {
            subject: "(certificado ilegível)".into(),
            issuer: String::new(),
            serial: String::new(),
            not_before: String::new(),
            not_after: String::new(),
            days_left: 0,
            dns_names: Vec::new(),
            ip_addresses: Vec::new(),
            signature_algorithm: String::new(),
            public_key: String::new(),
            sha256,
            is_ca: false,
            self_signed: false,
        };
    };
    let registry = oid_registry();
    let oid_name = |oid: &x509_parser::der_parser::oid::Oid| oid2sn(oid, registry).map(str::to_string).unwrap_or_else(|_| oid.to_id_string());
    let mut dns_names = Vec::new();
    let mut ip_addresses = Vec::new();
    if let Ok(Some(san)) = cert.subject_alternative_name() {
        for n in &san.value.general_names {
            match n {
                GeneralName::DNSName(s) => dns_names.push(s.to_string()),
                GeneralName::IPAddress(b) => match b.len() {
                    4 => ip_addresses.push(std::net::Ipv4Addr::new(b[0], b[1], b[2], b[3]).to_string()),
                    16 => {
                        let mut a = [0u8; 16];
                        a.copy_from_slice(b);
                        ip_addresses.push(std::net::Ipv6Addr::from(a).to_string());
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }
    let spki = cert.public_key();
    let public_key = match spki.parsed() {
        Ok(x509_parser::public_key::PublicKey::RSA(k)) => format!("RSA {} bits", k.key_size()),
        Ok(x509_parser::public_key::PublicKey::EC(k)) => {
            let curve = spki
                .algorithm
                .parameters
                .as_ref()
                .and_then(|p| p.as_oid().ok())
                .map(|o| oid_name(&o))
                .unwrap_or_else(|| "curva desconhecida".into());
            format!("EC {curve} ({} bits)", k.key_size())
        }
        _ => oid_name(&spki.algorithm.algorithm),
    };
    let not_before = cert.validity().not_before.timestamp();
    let not_after = cert.validity().not_after.timestamp();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    CertInfo {
        subject: cert.subject().to_string(),
        issuer: cert.issuer().to_string(),
        serial: cert.raw_serial_as_string().to_ascii_uppercase(),
        not_before: workbench_core::format::iso8601(not_before * 1000),
        not_after: workbench_core::format::iso8601(not_after * 1000),
        days_left: (not_after - now).div_euclid(86_400),
        dns_names,
        ip_addresses,
        signature_algorithm: oid_name(&cert.signature_algorithm.algorithm),
        public_key,
        sha256,
        is_ca: cert.is_ca(),
        self_signed: cert.subject().as_raw() == cert.issuer().as_raw(),
    }
}
