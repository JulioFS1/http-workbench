//! Valores sensíveis (senhas, tokens, chaves).
//!
//! [`Secret`] nunca expõe seu conteúdo em `Debug`/`Display`, o que evita que tokens
//! acabem em logs por acidente (RNF04). O acesso ao valor real exige uma chamada
//! explícita a [`Secret::expose`].
//!
//! **Persistência:** a serialização Serde emite o valor real, porque o modelo também
//! trafega entre o motor e a interface. A camada de armazenamento (Etapa 6) é
//! responsável por substituir segredos por referências ao cofre antes de gravar em
//! disco; nenhum código deve gravar um `HttpRequest` serializado diretamente.

use serde::{Deserialize, Serialize};
use std::fmt;

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export, type = "string"))]
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Retorna o valor real. Use apenas no ponto em que o valor é efetivamente enviado.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Acesso mutável ao valor, para a camada de armazenamento trocá-lo por uma
    /// referência ao cofre (e restaurá-lo) e para a resolução de variáveis.
    pub fn expose_mut(&mut self) -> &mut String {
        &mut self.0
    }

    /// Versão mascarada para exibição: preserva no máximo os 4 últimos caracteres
    /// quando o segredo é longo o bastante para que isso não o revele.
    pub fn masked(&self) -> String {
        mask(&self.0)
    }
}

/// Mascara um valor sensível qualquer (ex.: valor de header `Authorization`).
pub fn mask(value: &str) -> String {
    let count = value.chars().count();
    if count == 0 {
        return String::new();
    }
    if count < 12 {
        return "•".repeat(8);
    }
    let tail: String = value.chars().skip(count - 4).collect();
    format!("••••••••{tail}")
}

/// Mascara o valor de um header sensível. Para `Authorization`/`Proxy-Authorization`
/// no formato `<esquema> <credencial>`, mantém o esquema visível (`Bearer ••••`).
pub fn mask_header_value(name: &str, value: &str) -> String {
    let n = name.trim();
    if (n.eq_ignore_ascii_case("authorization") || n.eq_ignore_ascii_case("proxy-authorization"))
        && let Some((scheme, cred)) = value.split_once(' ')
            && !scheme.is_empty() && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                return format!("{scheme} {}", mask(cred.trim()));
            }
    mask(value)
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.masked())
    }
}

impl From<&str> for Secret {
    fn from(v: &str) -> Self {
        Self::new(v)
    }
}

impl From<String> for Secret {
    fn from(v: String) -> Self {
        Self(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_and_display_never_leak() {
        let s = Secret::new("super-secret-token-1234");
        assert_eq!(format!("{s:?}"), "Secret(***)");
        assert_eq!(format!("{s}"), "••••••••1234");
        assert_eq!(Secret::new("short").masked(), "••••••••");
        assert_eq!(s.expose(), "super-secret-token-1234");
        assert_eq!(mask_header_value("Authorization", "Bearer TOKEN"), "Bearer ••••••••");
        assert_eq!(mask_header_value("x-api-key", "abc"), "••••••••");
    }
}
