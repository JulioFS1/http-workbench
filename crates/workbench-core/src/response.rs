//! Modelo de resposta HTTP.
//!
//! Uma [`HttpResponse`] só existe quando o servidor devolveu uma resposta HTTP.
//! Falhas sem resposta (DNS, conexão, TLS...) são [`crate::ExecutionError`], nunca um
//! código de status inventado (regra 8).

use crate::Header;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpResponse {
    pub status: u16,
    /// Frase de status enviada pelo servidor (HTTP/1.x). HTTP/2 não transporta
    /// frase de status; nesse caso fica `None`.
    pub reason_phrase: Option<String>,
    /// Ex.: `HTTP/1.1`, `HTTP/2.0`.
    pub http_version: String,
    pub headers: Vec<ResponseHeader>,
    pub cookies: Vec<ResponseCookie>,
    pub body: ResponseBody,
    pub content_type: Option<String>,
    /// URL final, após redirecionamentos.
    pub final_url: String,
    pub remote_addr: Option<String>,
    pub redirects: Vec<RedirectHop>,
    pub timeline: Timeline,
    /// O que foi efetivamente entregue ao motor HTTP.
    pub sent: SentRequest,
    /// Número de tentativas realizadas (1 sem retries).
    pub attempts: u32,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResponseHeader {
    pub name: String,
    /// Valor decodificado como UTF-8 (com substituição de bytes inválidos).
    pub value: String,
    /// `true` se o valor original não era UTF-8 válido.
    pub lossy: bool,
}

/// Cookie recebido via `Set-Cookie`.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResponseCookie {
    pub name: String,
    pub value: String,
    pub domain: Option<String>,
    pub path: Option<String>,
    pub expires: Option<String>,
    /// `Expires` em milissegundos desde a época (para o pote de cookies).
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    #[serde(default)]
    pub expires_at_ms: Option<i64>,
    pub max_age_secs: Option<i64>,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: Option<String>,
    /// Header original, intacto.
    pub raw: String,
    /// Preenchido quando o header não pôde ser interpretado.
    pub parse_error: Option<String>,
}

/// Corpo recebido. Até `max_body_in_memory` bytes ficam em memória; acima disso o
/// conteúdo integral vai para um arquivo temporário, apagado quando a última cópia
/// desta estrutura é descartada.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResponseBody {
    /// Tamanho total recebido (após descompressão, se ativa).
    pub size: u64,
    /// Primeiros bytes do corpo (ou o corpo inteiro, se couber em memória).
    #[serde(with = "bytes_as_base64")]
    #[cfg_attr(feature = "ts", ts(type = "string"))]
    pub head: Vec<u8>,
    /// `true` se `head` contém o corpo completo.
    pub complete_in_memory: bool,
    /// Arquivo com o corpo completo, quando excedeu o limite de memória.
    pub file: Option<PathBuf>,
    #[serde(skip)]
    #[cfg_attr(feature = "ts", ts(skip))]
    pub file_guard: Option<Arc<dyn Send + Sync + std::fmt::Debug>>,
}

impl ResponseBody {
    pub fn in_memory(bytes: Vec<u8>) -> Self {
        Self { size: bytes.len() as u64, head: bytes, complete_in_memory: true, file: None, file_guard: None }
    }

    /// Lê o corpo completo (da memória ou do arquivo).
    pub fn read_all(&self) -> std::io::Result<Vec<u8>> {
        match (&self.file, self.complete_in_memory) {
            (_, true) => Ok(self.head.clone()),
            (Some(path), false) => std::fs::read(path),
            (None, false) => Err(std::io::Error::other("corpo indisponível")),
        }
    }

    /// Grava o corpo completo, byte a byte como foi recebido, em `path`.
    /// Retorna o número de bytes gravados.
    pub fn save_to(&self, path: &std::path::Path) -> std::io::Result<u64> {
        match (&self.file, self.complete_in_memory) {
            (_, true) => std::fs::write(path, &self.head).map(|_| self.head.len() as u64),
            (Some(src), false) => std::fs::copy(src, path),
            (None, false) => Err(std::io::Error::other("corpo indisponível")),
        }
    }

    /// Texto do corpo em memória (UTF-8 com substituição).
    pub fn text_lossy(&self) -> String {
        String::from_utf8_lossy(&self.head).into_owned()
    }
}

mod bytes_as_base64 {
    use base64::Engine as _;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        base64::engine::general_purpose::STANDARD.decode(s).map_err(serde::de::Error::custom)
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RedirectHop {
    pub status: u16,
    pub from: String,
    pub to: String,
    /// Milissegundos desde o início da execução.
    pub at_ms: f64,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Timeline {
    pub events: Vec<TimelineEvent>,
    pub total_ms: f64,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimelineEvent {
    pub label: String,
    /// Milissegundos desde o início da execução.
    pub at_ms: f64,
}

/// Registro do que foi entregue ao motor HTTP, com segredos mascarados.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SentRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<Header>,
    /// Observações sobre o que o motor adiciona ou altera (ex.: `Host`,
    /// `Content-Length`, `Accept-Encoding`), para transparência.
    pub notes: Vec<String>,
}
