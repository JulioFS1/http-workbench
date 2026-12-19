//! Autenticação.
//!
//! Cada variante descreve credenciais; a conversão em headers/parâmetros acontece em
//! [`super::HttpRequest::prepare`], de modo que a interface e o motor exibem e enviam
//! exatamente a mesma coisa.
//!
//! Digest depende de um desafio do servidor: `prepare` não gera header para ele; o
//! executor responde ao `401` (ver [`crate::digest_auth`]).

use super::url::QueryParam;
use crate::{Header, Secret};
use base64::Engine as _;
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Auth {
    #[default]
    None,
    Basic {
        username: String,
        password: Secret,
    },
    Bearer {
        token: Secret,
        /// Prefixo do esquema; padrão `Bearer`.
        #[serde(default)]
        prefix: Option<String>,
    },
    ApiKey {
        name: String,
        value: Secret,
        location: ApiKeyLocation,
    },
    /// OAuth 2.0. O token é obtido por ação explícita do usuário ("Obter token"),
    /// fora da execução; aqui ele vira `Authorization: Bearer <token>`.
    #[serde(rename = "oauth2")]
    OAuth2(Box<OAuth2Config>),
    /// HTTP Digest (RFC 7616). A primeira tentativa vai sem credenciais; o
    /// executor responde ao desafio `401` e reenvia.
    Digest {
        username: String,
        password: Secret,
    },
    /// Autenticação personalizada: headers e/ou parâmetros de URL arbitrários,
    /// tratados como sensíveis.
    Custom {
        #[serde(default)]
        headers: Vec<Header>,
        #[serde(default)]
        query: Vec<QueryParam>,
    },
}

/// Fluxos OAuth 2.0 suportados.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OAuth2Grant {
    #[default]
    ClientCredentials,
    /// Authorization Code (com PKCE por padrão): abre o navegador do sistema e
    /// recebe o retorno em `http://127.0.0.1:<porta>/callback`.
    AuthorizationCode,
}

/// Como o cliente se autentica no endpoint de token.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OAuth2ClientAuth {
    /// `Authorization: Basic` com client_id e client_secret (RFC 6749, 2.3.1).
    #[default]
    BasicHeader,
    /// client_id e client_secret no corpo do formulário.
    RequestBody,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OAuth2Config {
    pub grant: OAuth2Grant,
    pub token_url: String,
    /// Endpoint de autorização (Authorization Code).
    pub authorization_url: String,
    pub client_id: String,
    pub client_secret: Secret,
    pub scope: String,
    pub client_auth: OAuth2ClientAuth,
    /// PKCE (S256). Recomendado e ligado por padrão.
    pub use_pkce: bool,
    /// Porta do retorno em 127.0.0.1. `None` = porta livre aleatória (o provedor
    /// precisa aceitar qualquer porta em loopback, como recomenda a RFC 8252).
    pub redirect_port: Option<u16>,
    /// Parâmetros extras enviados ao endpoint de token e de autorização (ex.: `audience`).
    pub extra_params: Vec<crate::FormField>,
    pub access_token: Secret,
    pub refresh_token: Secret,
    /// Expiração do token (ms desde a época), quando informada pelo servidor.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub expires_at: Option<i64>,
    /// Prefixo do header (`Bearer` se vazio; o `token_type` recebido é ignorado
    /// quando não for bearer, com aviso).
    pub token_prefix: Option<String>,
}

impl Default for OAuth2Config {
    fn default() -> Self {
        Self {
            grant: OAuth2Grant::default(),
            token_url: String::new(),
            authorization_url: String::new(),
            client_id: String::new(),
            client_secret: Secret::default(),
            scope: String::new(),
            client_auth: OAuth2ClientAuth::default(),
            use_pkce: true,
            redirect_port: None,
            extra_params: Vec::new(),
            access_token: Secret::default(),
            refresh_token: Secret::default(),
            expires_at: None,
            token_prefix: None,
        }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiKeyLocation {
    Header,
    Query,
}

/// Headers e parâmetros produzidos por uma configuração de autenticação.
#[derive(Debug, Default)]
pub(crate) struct AuthMaterial {
    pub headers: Vec<Header>,
    pub query: Vec<QueryParam>,
}

impl Auth {
    pub(crate) fn material(&self) -> AuthMaterial {
        let mut m = AuthMaterial::default();
        match self {
            Auth::None => {}
            Auth::Basic { username, password } => {
                let raw = format!("{username}:{}", password.expose());
                let encoded = base64::engine::general_purpose::STANDARD.encode(raw);
                m.headers.push(Header::new("Authorization", format!("Basic {encoded}")));
            }
            Auth::Bearer { token, prefix } => {
                let prefix = prefix.as_deref().unwrap_or("Bearer");
                m.headers.push(Header::new("Authorization", format!("{prefix} {}", token.expose())));
            }
            Auth::ApiKey { name, value, location } => match location {
                ApiKeyLocation::Header => m.headers.push(Header::new(name, value.expose())),
                ApiKeyLocation::Query => {
                    m.query.push(QueryParam::from_decoded(name, value.expose()))
                }
            },
            Auth::OAuth2(cfg) => {
                if !cfg.access_token.is_empty() {
                    let prefix = cfg.token_prefix.as_deref().filter(|p| !p.trim().is_empty()).unwrap_or("Bearer");
                    m.headers.push(Header::new("Authorization", format!("{prefix} {}", cfg.access_token.expose())));
                }
            }
            // Calculado pelo executor a partir do desafio do servidor.
            Auth::Digest { .. } => {}
            Auth::Custom { headers, query } => {
                m.headers.extend(headers.iter().filter(|h| h.enabled).cloned());
                m.query.extend(query.iter().filter(|q| q.enabled).cloned());
            }
        }
        m
    }

    /// Nomes de parâmetros de URL que carregam credenciais (para mascaramento).
    pub fn sensitive_query_names(&self) -> Vec<String> {
        self.material().query.into_iter().map(|q| q.name).collect()
    }
}
