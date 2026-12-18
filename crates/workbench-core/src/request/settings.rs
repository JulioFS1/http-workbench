//! Configurações avançadas por requisição (RF02).

use crate::Secret;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RequestSettings {
    pub http_version: HttpVersionPref,
    pub tls: TlsSettings,
    pub proxy: ProxyMode,
    pub timeouts: Timeouts,
    pub redirects: RedirectSettings,
    /// Adicionado como header `User-Agent` quando o usuário não definiu um.
    pub user_agent: Option<String>,
    /// Pedir e descompactar respostas comprimidas (gzip, br, deflate, zstd). Quando
    /// desativado, nenhum `Accept-Encoding` é adicionado e o corpo é entregue como
    /// recebido.
    pub decompress: bool,
    /// Enviar nomes de headers em "Title-Case" no HTTP/1.1 (`Content-Type` em vez de
    /// `content-type`). O motor não preserva a grafia exata de cada header; veja a
    /// documentação do executor.
    pub http1_title_case_headers: bool,
    pub retry: RetryPolicy,
    /// Bytes da resposta mantidos em memória; o excedente vai para arquivo temporário.
    pub max_body_in_memory: u64,
}

impl Default for RequestSettings {
    fn default() -> Self {
        Self {
            http_version: HttpVersionPref::Auto,
            tls: TlsSettings::default(),
            proxy: ProxyMode::Inherit,
            timeouts: Timeouts::default(),
            redirects: RedirectSettings::default(),
            user_agent: None,
            decompress: true,
            http1_title_case_headers: false,
            retry: RetryPolicy::default(),
            max_body_in_memory: 10 * 1024 * 1024,
        }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HttpVersionPref {
    /// HTTP/2 via ALPN quando o servidor oferece (HTTPS); HTTP/1.1 caso contrário.
    #[default]
    Auto,
    Http1Only,
    /// Apenas HTTP/2. Em `http://` usa *prior knowledge* (h2c).
    Http2Only,
    /// Ainda não suportado de forma estável pelo motor; a validação rejeita.
    Http3,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TlsSettings {
    /// Validar a cadeia de certificados e o nome do host. Desativar é inseguro.
    pub verify: bool,
    /// Usar as autoridades certificadoras do sistema/embutidas.
    pub use_builtin_roots: bool,
    /// Certificados de CA adicionais (PEM ou DER).
    pub extra_ca_certs: Vec<PathBuf>,
    /// Certificado de cliente para mTLS.
    pub client_identity: Option<ClientIdentity>,
}

impl Default for TlsSettings {
    fn default() -> Self {
        Self { verify: true, use_builtin_roots: true, extra_ca_certs: Vec::new(), client_identity: None }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "format", rename_all = "snake_case")]
pub enum ClientIdentity {
    /// Certificado e chave privada em PEM. Se `key_path` for `None`, a chave deve
    /// estar no mesmo arquivo do certificado.
    Pem { cert_path: PathBuf, key_path: Option<PathBuf> },
    /// Arquivo PKCS#12 (.pfx/.p12). Convertido para PEM em memória pelo executor.
    Pkcs12 { path: PathBuf, password: Secret },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ProxyMode {
    /// Usa a configuração global do executor.
    #[default]
    Inherit,
    /// Conexão direta, ignorando proxies do sistema.
    Direct,
    /// Proxies definidos no sistema / variáveis de ambiente.
    System,
    Custom(ProxyConfig),
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ProxyConfig {
    /// Proxy para URLs `http://` (ex.: `http://proxy:3128`, `socks5://h:1080`).
    pub http: Option<String>,
    /// Proxy para URLs `https://`.
    pub https: Option<String>,
    pub auth: Option<ProxyAuth>,
    /// Lista de exceções no formato de `NO_PROXY` (ex.: `localhost,.interno`).
    pub no_proxy: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyAuth {
    pub username: String,
    pub password: Secret,
}

/// Timeouts em milissegundos. `None` desativa o limite correspondente.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timeouts {
    pub connect_ms: Option<u64>,
    /// Tempo máximo sem receber dados durante a leitura.
    pub read_ms: Option<u64>,
    /// Tempo máximo da requisição inteira (incluindo redirecionamentos e corpo).
    pub total_ms: Option<u64>,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self { connect_ms: Some(30_000), read_ms: Some(60_000), total_ms: None }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RedirectSettings {
    pub follow: bool,
    pub max: u32,
}

impl Default for RedirectSettings {
    fn default() -> Self {
        Self { follow: true, max: 10 }
    }
}

/// Política de repetição. **Desativada por padrão** (`max_retries = 0`), e métodos
/// não idempotentes só são repetidos com `allow_non_idempotent = true`.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RetryPolicy {
    pub max_retries: u32,
    pub delay_ms: u64,
    pub on_connect_error: bool,
    pub on_timeout: bool,
    /// Códigos HTTP que disparam nova tentativa (ex.: 502, 503).
    pub on_status: Vec<u16>,
    pub allow_non_idempotent: bool,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 0,
            delay_ms: 500,
            on_connect_error: true,
            on_timeout: false,
            on_status: Vec::new(),
            allow_non_idempotent: false,
        }
    }
}
