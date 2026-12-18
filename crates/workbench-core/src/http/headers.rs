//! Headers de requisição.
//!
//! Headers são mantidos como uma **lista ordenada** (não um mapa), o que preserva
//! repetições, a ordem e a grafia digitada. Cada header pode ser desativado sem ser
//! excluído.

use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub name: String,
    pub value: String,
    #[serde(default = "crate::request::default_true")]
    pub enabled: bool,
}

impl Header {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self { name: name.into(), value: value.into(), enabled: true }
    }

    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }

    pub fn is(&self, name: &str) -> bool {
        self.name.trim().eq_ignore_ascii_case(name)
    }

    /// Nome válido segundo a RFC 9110 (token).
    pub fn has_valid_name(&self) -> bool {
        crate::Method::is_valid_token(self.name.trim())
    }

    /// Valor válido: sem CR, LF ou NUL (o que permitiria injeção de headers).
    pub fn has_valid_value(&self) -> bool {
        !self.value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0)
    }
}

/// Headers cujo valor deve ser mascarado na interface e nunca registrado em log.
pub fn is_sensitive_header(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    matches!(
        n.as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "set-cookie"
            | "x-api-key"
            | "api-key"
            | "x-auth-token"
            | "x-access-token"
            | "x-csrf-token"
    ) || n.contains("token")
        || n.contains("secret")
        || n.contains("password")
        || n.ends_with("-key")
}

/// Sugestões de headers comuns para a interface. Não restringem a entrada.
pub const COMMON_HEADERS: &[&str] = &[
    "Accept",
    "Accept-Encoding",
    "Accept-Language",
    "Authorization",
    "Cache-Control",
    "Content-Type",
    "Cookie",
    "If-None-Match",
    "If-Modified-Since",
    "Origin",
    "Referer",
    "User-Agent",
    "X-Requested-With",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation() {
        assert!(Header::new("X-Test", "ok").has_valid_name());
        assert!(!Header::new("X Test", "ok").has_valid_name());
        assert!(!Header::new("X-Test", "a\r\nInjected: 1").has_valid_value());
    }

    #[test]
    fn sensitive() {
        assert!(is_sensitive_header("Authorization"));
        assert!(is_sensitive_header("X-Refresh-Token"));
        assert!(is_sensitive_header("x-api-key"));
        assert!(!is_sensitive_header("Content-Type"));
    }
}
