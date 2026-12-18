//! Métodos HTTP.
//!
//! Os métodos registrados mais comuns têm variantes próprias; qualquer outro *token*
//! válido segundo a RFC 9110 (§5.6.2) pode ser usado via [`Method::Custom`]. Não há
//! lista fechada de métodos permitidos (regra 7).

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export, type = "string"))]
pub enum Method {
    #[default]
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
    Options,
    Trace,
    Connect,
    /// Método personalizado, preservado exatamente como digitado (métodos HTTP são
    /// sensíveis a maiúsculas/minúsculas).
    Custom(String),
}

impl Method {
    /// Métodos oferecidos no seletor da interface.
    pub const STANDARD: [Method; 9] = [
        Method::Get,
        Method::Post,
        Method::Put,
        Method::Patch,
        Method::Delete,
        Method::Head,
        Method::Options,
        Method::Trace,
        Method::Connect,
    ];

    /// Converte texto em método. Nomes conhecidos só viram variantes padrão quando
    /// escritos exatamente em maiúsculas; `get` minúsculo vira `Custom("get")`, pois
    /// é um método diferente para o protocolo.
    pub fn parse(value: &str) -> Method {
        match value {
            "GET" => Method::Get,
            "POST" => Method::Post,
            "PUT" => Method::Put,
            "PATCH" => Method::Patch,
            "DELETE" => Method::Delete,
            "HEAD" => Method::Head,
            "OPTIONS" => Method::Options,
            "TRACE" => Method::Trace,
            "CONNECT" => Method::Connect,
            other => Method::Custom(other.to_string()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
            Method::Head => "HEAD",
            Method::Options => "OPTIONS",
            Method::Trace => "TRACE",
            Method::Connect => "CONNECT",
            Method::Custom(s) => s,
        }
    }

    /// Idempotência segundo a RFC 9110 §9.2.2. Métodos personalizados são tratados
    /// como **não** idempotentes, por segurança (afeta a política de retry).
    pub fn is_idempotent(&self) -> bool {
        matches!(
            self,
            Method::Get
                | Method::Head
                | Method::Put
                | Method::Delete
                | Method::Options
                | Method::Trace
        )
    }

    /// `true` se o texto é um token HTTP válido (tchar+).
    pub fn is_valid_token(value: &str) -> bool {
        !value.is_empty() && value.bytes().all(is_tchar)
    }
}

pub(crate) fn is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}


// Serializado como texto simples ("GET", "PROPFIND", ...), o formato mais estável
// para armazenamento e para a interface.
impl Serialize for Method {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Method {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(Method::parse(&s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_is_case_sensitive_and_open() {
        assert_eq!(Method::parse("GET"), Method::Get);
        assert_eq!(Method::parse("get"), Method::Custom("get".into()));
        assert_eq!(Method::parse("PROPFIND").as_str(), "PROPFIND");
    }

    #[test]
    fn token_validation() {
        assert!(Method::is_valid_token("PURGE"));
        assert!(Method::is_valid_token("X-CUSTOM_1"));
        assert!(!Method::is_valid_token("BAD METHOD"));
        assert!(!Method::is_valid_token(""));
        assert!(!Method::is_valid_token("MÉTODO"));
    }

    #[test]
    fn serde_roundtrip() {
        let json = serde_json::to_string(&Method::Custom("PURGE".into())).unwrap();
        assert_eq!(json, "\"PURGE\"");
        assert_eq!(serde_json::from_str::<Method>("\"PATCH\"").unwrap(), Method::Patch);
    }
}
