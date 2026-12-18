//! Autenticação.
//!
//! Cada variante descreve credenciais; a conversão em headers/parâmetros acontece em
//! [`super::HttpRequest::prepare`], de modo que a interface e o motor exibem e enviam
//! exatamente a mesma coisa.
//!
//! Digest e OAuth 2.0 serão adicionados na Etapa 7 (exigem troca de mensagens com o
//! servidor e, portanto, suporte no executor).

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
    /// Autenticação personalizada: headers e/ou parâmetros de URL arbitrários,
    /// tratados como sensíveis.
    Custom {
        #[serde(default)]
        headers: Vec<Header>,
        #[serde(default)]
        query: Vec<QueryParam>,
    },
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
