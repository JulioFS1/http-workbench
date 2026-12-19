//! Carregamento de certificados de CA e de identidade de cliente (mTLS).

use crate::local_file_error;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use workbench_core::{ClientIdentity, ErrorKind, ExecutionError, Phase, TlsSettings};

/// Certificados de CA adicionais (PEM com um ou vários blocos, ou DER), em DER.
pub(crate) fn extra_roots(tls: &TlsSettings) -> Result<Vec<CertificateDer<'static>>, ExecutionError> {
    let mut roots = Vec::new();
    for path in &tls.extra_ca_certs {
        let bytes = std::fs::read(path).map_err(|e| local_file_error("certificado de CA", path, &e))?;
        let invalid = |detail: String| {
            ExecutionError::new(
                ErrorKind::Validation,
                Phase::Prepare,
                format!("Certificado de CA inválido em {}: o arquivo deve estar em PEM ou DER.", path.display()),
            )
            .with_details(vec![detail])
        };
        if looks_like_pem(&bytes) {
            let certs = CertificateDer::pem_slice_iter(&bytes).collect::<Result<Vec<_>, _>>().map_err(|e| invalid(format!("{e:?}")))?;
            if certs.is_empty() {
                return Err(invalid("nenhum bloco CERTIFICATE".into()));
            }
            roots.extend(certs);
        } else {
            x509_parser::parse_x509_certificate(&bytes).map_err(|e| invalid(e.to_string()))?;
            roots.push(CertificateDer::from(bytes));
        }
    }
    Ok(roots)
}

/// Certificado e chave do cliente (mTLS) em PEM, de arquivos PEM ou de um PFX/P12.
pub(crate) fn identity_pem(identity: &ClientIdentity) -> Result<Vec<u8>, ExecutionError> {
    match identity {
        ClientIdentity::Pem { cert_path, key_path } => {
            let mut pem = std::fs::read(cert_path).map_err(|e| local_file_error("certificado de cliente", cert_path, &e))?;
            if let Some(key_path) = key_path {
                let key = std::fs::read(key_path).map_err(|e| local_file_error("chave privada do cliente", key_path, &e))?;
                pem.push(b'\n');
                pem.extend_from_slice(&key);
            }
            Ok(pem)
        }
        ClientIdentity::Pkcs12 { path, password } => {
            let data = std::fs::read(path).map_err(|e| local_file_error("arquivo PFX/P12", path, &e))?;
            Ok(pkcs12_to_pem(&data, password.expose())?.into_bytes())
        }
    }
}

fn identity_error(identity: &ClientIdentity) -> &'static str {
    match identity {
        ClientIdentity::Pem { .. } => {
            "Certificado de cliente inválido: é necessário um certificado e uma chave privada PEM (PKCS#8, PKCS#1 ou SEC1)."
        }
        ClientIdentity::Pkcs12 { .. } => {
            "O arquivo PFX/P12 foi aberto, mas a chave privada não é aceita pelo TLS (use RSA, ECDSA P-256/P-384 ou Ed25519)."
        }
    }
}

/// Certificados e chave do cliente prontos para o rustls (usado pelo diagnóstico).
pub(crate) fn identity_rustls(
    identity: &ClientIdentity,
) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), ExecutionError> {
    let pem = identity_pem(identity)?;
    let bad = |d: String| ExecutionError::new(ErrorKind::Validation, Phase::Prepare, identity_error(identity)).with_details(vec![d]);
    let certs = CertificateDer::pem_slice_iter(&pem).collect::<Result<Vec<_>, _>>().map_err(|e| bad(format!("{e:?}")))?;
    let key = PrivateKeyDer::from_pem_slice(&pem).map_err(|e| bad(format!("{e:?}")))?;
    if certs.is_empty() {
        return Err(bad("nenhum certificado".into()));
    }
    Ok((certs, key))
}

/// Aplica as configurações TLS ao `ClientBuilder`.
pub(crate) fn apply(
    mut builder: reqwest::ClientBuilder,
    tls: &TlsSettings,
) -> Result<reqwest::ClientBuilder, ExecutionError> {
    let roots: Vec<reqwest::Certificate> = extra_roots(tls)?
        .iter()
        .map(|der| reqwest::Certificate::from_der(der))
        .collect::<Result<_, _>>()
        .map_err(|e| {
            ExecutionError::new(ErrorKind::Validation, Phase::Prepare, "Certificado de CA inválido.")
                .with_details(crate::classify::chain(&e))
        })?;
    if tls.use_builtin_roots {
        if !roots.is_empty() {
            builder = builder.tls_certs_merge(roots);
        }
    } else {
        builder = builder.tls_certs_only(roots);
    }

    if let Some(identity) = &tls.client_identity {
        let pem = identity_pem(identity)?;
        let id = reqwest::Identity::from_pem(&pem).map_err(|e| {
            ExecutionError::new(ErrorKind::Validation, Phase::Prepare, identity_error(identity))
                .with_details(crate::classify::chain(&e))
        })?;
        builder = builder.identity(id);
    }

    if !tls.verify {
        builder = builder.tls_danger_accept_invalid_certs(true);
    }
    Ok(builder)
}

fn looks_like_pem(bytes: &[u8]) -> bool {
    bytes.windows(10).any(|w| w == b"-----BEGIN")
}

/// Converte um PKCS#12 (.pfx/.p12) em PEM (chave PKCS#8 + cadeia), em memória.
///
/// O rustls não lê PKCS#12; a conversão é feita por `p12-keystore` (Rust puro,
/// PBES2/AES e os algoritmos legados 3DES/RC2). Nada é gravado em disco.
pub(crate) fn pkcs12_to_pem(data: &[u8], password: &str) -> Result<String, ExecutionError> {
    use base64::Engine;
    use p12_keystore::{KeyStore, Pkcs12ImportPolicy};

    let invalid = |msg: &str, detail: String| {
        ExecutionError::new(ErrorKind::Validation, Phase::Prepare, msg.to_string()).with_details(vec![detail])
    };
    let store = KeyStore::from_pkcs12(data, password, Pkcs12ImportPolicy::Relaxed).map_err(|e| match e {
        p12_keystore::error::Error::MacError(_) => {
            invalid("Senha do PFX/P12 incorreta (a verificação de integridade falhou).", e.to_string())
        }
        other => invalid("Não foi possível ler o arquivo PFX/P12.", other.to_string()),
    })?;
    let (_, chain) = store
        .private_key_chain()
        .ok_or_else(|| invalid("O arquivo PFX/P12 não contém uma chave privada.", "nenhuma entrada de chave".into()))?;
    if chain.certs().is_empty() {
        return Err(invalid(
            "O arquivo PFX/P12 contém a chave privada, mas não o certificado correspondente.",
            "cadeia vazia".into(),
        ));
    }
    let block = |label: &str, der: &[u8]| {
        let b64 = base64::engine::general_purpose::STANDARD.encode(der);
        let mut out = format!("-----BEGIN {label}-----\n");
        for line in b64.as_bytes().chunks(64) {
            out.push_str(std::str::from_utf8(line).unwrap_or_default());
            out.push('\n');
        }
        out.push_str(&format!("-----END {label}-----\n"));
        out
    };
    let mut pem = block("PRIVATE KEY", chain.key().as_der());
    for cert in chain.certs() {
        pem.push_str(&block("CERTIFICATE", cert.as_der()));
    }
    Ok(pem)
}
