//! Carregamento de certificados de CA e de identidade de cliente (mTLS).

use crate::local_file_error;
use workbench_core::{ClientIdentity, ErrorKind, ExecutionError, Phase, TlsSettings};

/// Aplica as configurações TLS ao `ClientBuilder`.
pub(crate) fn apply(
    mut builder: reqwest::ClientBuilder,
    tls: &TlsSettings,
) -> Result<reqwest::ClientBuilder, ExecutionError> {
    let mut roots = Vec::new();
    for path in &tls.extra_ca_certs {
        let bytes = std::fs::read(path).map_err(|e| local_file_error("certificado de CA", path, &e))?;
        let certs = if looks_like_pem(&bytes) {
            reqwest::Certificate::from_pem_bundle(&bytes)
        } else {
            reqwest::Certificate::from_der(&bytes).map(|c| vec![c])
        }
        .map_err(|e| {
            ExecutionError::new(
                ErrorKind::Validation,
                Phase::Prepare,
                format!("Certificado de CA inválido em {}: o arquivo deve estar em PEM ou DER.", path.display()),
            )
            .with_details(crate::classify::chain(&e))
        })?;
        roots.extend(certs);
    }
    if tls.use_builtin_roots {
        if !roots.is_empty() {
            builder = builder.tls_certs_merge(roots);
        }
    } else {
        builder = builder.tls_certs_only(roots);
    }

    match &tls.client_identity {
        None => {}
        Some(ClientIdentity::Pem { cert_path, key_path }) => {
            let mut pem = std::fs::read(cert_path)
                .map_err(|e| local_file_error("certificado de cliente", cert_path, &e))?;
            if let Some(key_path) = key_path {
                let key = std::fs::read(key_path)
                    .map_err(|e| local_file_error("chave privada do cliente", key_path, &e))?;
                pem.push(b'\n');
                pem.extend_from_slice(&key);
            }
            let identity = reqwest::Identity::from_pem(&pem).map_err(|e| {
                ExecutionError::new(
                    ErrorKind::Validation,
                    Phase::Prepare,
                    "Certificado de cliente inválido: é necessário um certificado e uma chave privada PEM (PKCS#8, PKCS#1 ou SEC1).",
                )
                .with_details(crate::classify::chain(&e))
            })?;
            builder = builder.identity(identity);
        }
        Some(ClientIdentity::Pkcs12 { .. }) => {
            return Err(ExecutionError::new(
                ErrorKind::Unsupported,
                Phase::Prepare,
                "Certificados PFX/P12 não são suportados pelo backend TLS atual (rustls). Converta para PEM.",
            ));
        }
    }

    if !tls.verify {
        builder = builder.tls_danger_accept_invalid_certs(true);
    }
    Ok(builder)
}

fn looks_like_pem(bytes: &[u8]) -> bool {
    bytes.windows(10).any(|w| w == b"-----BEGIN")
}
