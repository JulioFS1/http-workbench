//! Classificação e visualizações do corpo de uma resposta (Pretty, imagem, hex).
//!
//! Nada aqui altera o corpo: as visualizações são derivadas dos bytes recebidos e
//! o corpo bruto continua disponível para cópia e download.

use crate::json_tree::{self, JsonNode};
use serde::Serialize;

/// Tipo de conteúdo detectado, usado para escolher a visualização.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyKind {
    Empty,
    Json,
    Xml,
    Html,
    Text,
    Image,
    Pdf,
    Binary,
}

/// Visualização Pretty do corpo.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PrettyView {
    /// Árvore JSON navegável.
    JsonTree { root: JsonNode },
    /// Texto reindentado (XML, ou JSON grande demais para a árvore).
    Formatted { text: String },
    /// O conteúdo declara um formato, mas não é válido nele. O Raw continua
    /// mostrando os bytes recebidos.
    Invalid { message: String },
    /// Não há visualização Pretty para este tipo, ou o corpo exibido está
    /// truncado (formatar só o começo produziria um documento inválido).
    Unavailable { reason: String },
}

/// Limite de nós da árvore JSON; acima disso a Pretty mostra o texto reindentado.
pub const MAX_TREE_NODES: usize = 200_000;

/// Mídia de imagem suportada pela pré-visualização, pelo `Content-Type` ou pela
/// assinatura dos primeiros bytes.
pub fn image_mime(content_type: Option<&str>, head: &[u8]) -> Option<&'static str> {
    const SIGS: &[(&[u8], &str)] = &[
        (b"\x89PNG\r\n\x1a\n", "image/png"),
        (b"\xff\xd8\xff", "image/jpeg"),
        (b"GIF87a", "image/gif"),
        (b"GIF89a", "image/gif"),
        (b"BM", "image/bmp"),
    ];
    if let Some((_, m)) = SIGS.iter().find(|(s, _)| head.starts_with(s)) {
        return Some(m);
    }
    if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    let ct = essence(content_type?);
    match ct.as_str() {
        // SVG é exibido só como <img>, contexto em que o navegador não executa scripts.
        "image/svg+xml" => Some("image/svg+xml"),
        "image/x-icon" | "image/vnd.microsoft.icon" => Some("image/x-icon"),
        "image/avif" => Some("image/avif"),
        _ => None,
    }
}

/// Parte `tipo/subtipo` do Content-Type, em minúsculas.
fn essence(ct: &str) -> String {
    ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase()
}

/// Heurística de binário: o `Content-Type` decide quando é claramente textual;
/// senão, bytes nulos ou UTF-8 inválido no início indicam binário.
pub fn looks_binary(content_type: Option<&str>, head: &[u8]) -> bool {
    if let Some(ct) = content_type.map(essence) {
        let textual = ct.starts_with("text/")
            || ["json", "xml", "javascript", "x-www-form-urlencoded", "yaml", "csv", "graphql"].iter().any(|t| ct.contains(t));
        if textual {
            return false;
        }
    }
    let sample = &head[..head.len().min(8192)];
    if sample.contains(&0) {
        return true;
    }
    match std::str::from_utf8(sample) {
        Ok(_) => false,
        // Um caractere multibyte cortado no fim da amostra não indica binário.
        Err(e) => e.error_len().is_some(),
    }
}

/// Detecta o tipo do corpo. `head` são os primeiros bytes (ou todos).
pub fn detect_kind(content_type: Option<&str>, head: &[u8], size: u64) -> BodyKind {
    if size == 0 {
        return BodyKind::Empty;
    }
    if image_mime(content_type, head).is_some() {
        return BodyKind::Image;
    }
    let ct = content_type.map(essence).unwrap_or_default();
    if ct == "application/pdf" || head.starts_with(b"%PDF-") {
        return BodyKind::Pdf;
    }
    if looks_binary(content_type, head) {
        return BodyKind::Binary;
    }
    if ct.ends_with("/json") || ct.ends_with("+json") {
        return BodyKind::Json;
    }
    if ct == "text/html" || ct == "application/xhtml+xml" {
        return BodyKind::Html;
    }
    if ct.ends_with("/xml") || ct.ends_with("+xml") {
        return BodyKind::Xml;
    }
    // Sem Content-Type útil: olha o primeiro caractere não branco.
    if ct.is_empty() || ct == "text/plain" || ct == "application/octet-stream" {
        let start = String::from_utf8_lossy(&head[..head.len().min(512)]).trim_start().to_ascii_lowercase();
        if start.starts_with('{') || start.starts_with('[') {
            return BodyKind::Json;
        }
        if start.starts_with("<!doctype html") || start.starts_with("<html") {
            return BodyKind::Html;
        }
        if start.starts_with("<?xml") {
            return BodyKind::Xml;
        }
    }
    BodyKind::Text
}

/// Monta a visualização Pretty. `complete` indica se `text` é o corpo inteiro.
pub fn pretty(kind: BodyKind, text: &str, complete: bool) -> PrettyView {
    if !matches!(kind, BodyKind::Json | BodyKind::Xml) {
        return PrettyView::Unavailable { reason: "Sem formatação para este tipo de conteúdo; veja a aba Raw.".into() };
    }
    if !complete {
        return PrettyView::Unavailable {
            reason: "O corpo é maior que o limite de visualização; formatar só o começo geraria um documento incompleto. Baixe o corpo completo.".into(),
        };
    }
    match kind {
        BodyKind::Json => match json_tree::parse(text) {
            Ok(root) if json_tree::count_nodes(&root) <= MAX_TREE_NODES => PrettyView::JsonTree { root },
            Ok(_) => match crate::format::format_json(text) {
                Ok(text) => PrettyView::Formatted { text },
                Err(message) => PrettyView::Invalid { message },
            },
            Err(e) => PrettyView::Invalid { message: e.to_string() },
        },
        _ => match crate::format::format_xml(text) {
            Ok(text) => PrettyView::Formatted { text },
            Err(message) => PrettyView::Invalid { message: format!("XML inválido: {message}") },
        },
    }
}

/// Nome de arquivo sugerido para salvar o corpo: o último segmento do caminho da
/// URL (se tiver extensão) ou `resposta` com a extensão do tipo detectado.
/// Caracteres inválidos em nomes de arquivo (Windows incluído) viram `_`.
pub fn suggested_file_name(final_url: &str, content_type: Option<&str>, kind: BodyKind) -> String {
    let last = url::Url::parse(final_url)
        .ok()
        .and_then(|u| u.path_segments().and_then(|mut s| s.next_back().map(str::to_string)))
        .map(|seg| percent_encoding::percent_decode_str(&seg).decode_utf8_lossy().into_owned())
        .unwrap_or_default();
    let clean: String = last
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
        .collect();
    let clean = clean.trim_matches(|c| c == '.' || c == ' ').to_string();
    let has_ext = clean.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && (1..=5).contains(&ext.len()));
    if has_ext && clean.len() <= 120 {
        return clean;
    }
    let ct = content_type.map(essence);
    let ext = match (kind, ct.as_deref()) {
        (BodyKind::Json, _) => "json",
        (BodyKind::Xml, _) => "xml",
        (BodyKind::Html, _) => "html",
        (BodyKind::Pdf, _) => "pdf",
        (BodyKind::Image, Some("image/svg+xml")) => "svg",
        (BodyKind::Image, Some("image/jpeg")) => "jpg",
        (BodyKind::Image, Some(ct)) if ct.starts_with("image/") => ct.trim_start_matches("image/").trim_start_matches("x-"),
        (BodyKind::Image, _) => "img",
        (BodyKind::Text, Some("text/csv")) => "csv",
        (BodyKind::Text, _) => "txt",
        _ => "bin",
    };
    format!("resposta.{ext}")
}

/// Dump hexadecimal clássico (offset, 16 bytes, ASCII) dos primeiros `max` bytes.
pub fn hex_dump(bytes: &[u8], max: usize) -> String {
    use std::fmt::Write as _;
    let shown = &bytes[..bytes.len().min(max)];
    let mut out = String::with_capacity(shown.len() * 5);
    for (i, row) in shown.chunks(16).enumerate() {
        let _ = write!(out, "{:08x}  ", i * 16);
        for j in 0..16 {
            match row.get(j) {
                Some(b) => {
                    let _ = write!(out, "{b:02x} ");
                }
                None => out.push_str("   "),
            }
            if j == 7 {
                out.push(' ');
            }
        }
        out.push(' ');
        out.push('|');
        out.extend(row.iter().map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '.' }));
        out.push_str("|\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_kinds() {
        assert_eq!(detect_kind(Some("application/json; charset=utf-8"), b"{}", 2), BodyKind::Json);
        assert_eq!(detect_kind(Some("application/problem+json"), b"{}", 2), BodyKind::Json);
        assert_eq!(detect_kind(Some("application/soap+xml"), b"<a/>", 4), BodyKind::Xml);
        assert_eq!(detect_kind(Some("text/html"), b"<p>", 3), BodyKind::Html);
        assert_eq!(detect_kind(None, b"  [1]", 5), BodyKind::Json);
        assert_eq!(detect_kind(Some("text/plain"), b"<?xml version='1.0'?><a/>", 25), BodyKind::Xml);
        assert_eq!(detect_kind(Some("text/plain"), b"ola", 3), BodyKind::Text);
        assert_eq!(detect_kind(Some("application/octet-stream"), b"\x89PNG\r\n\x1a\nxxxx", 12), BodyKind::Image);
        assert_eq!(detect_kind(None, b"%PDF-1.7", 8), BodyKind::Pdf);
        assert_eq!(detect_kind(None, &[0, 1, 2], 3), BodyKind::Binary);
        assert_eq!(detect_kind(Some("application/json"), b"", 0), BodyKind::Empty);
    }

    #[test]
    fn image_mime_by_signature_or_type() {
        assert_eq!(image_mime(None, b"\xff\xd8\xff\xe0"), Some("image/jpeg"));
        assert_eq!(image_mime(None, b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(image_mime(Some("image/svg+xml"), b"<svg/>"), Some("image/svg+xml"));
        assert_eq!(image_mime(Some("image/png"), b"nao e png"), None, "assinatura ausente não vira imagem");
    }

    #[test]
    fn binary_detection() {
        assert!(!looks_binary(Some("application/json"), &[0]));
        assert!(looks_binary(Some("application/octet-stream"), &[0, 1, 2]));
        assert!(looks_binary(None, &[0xff, 0xfe, 0x00]));
        assert!(!looks_binary(None, "olá".as_bytes()));
        assert!(!looks_binary(None, &"olá".as_bytes()[..3]), "multibyte cortado no fim");
    }

    #[test]
    fn pretty_views() {
        assert!(matches!(pretty(BodyKind::Json, r#"{"a":1}"#, true), PrettyView::JsonTree { .. }));
        assert!(matches!(pretty(BodyKind::Json, r#"{"a":"#, true), PrettyView::Invalid { .. }));
        assert!(matches!(pretty(BodyKind::Json, r#"{"a":1}"#, false), PrettyView::Unavailable { .. }));
        assert_eq!(pretty(BodyKind::Xml, "<a><b/></a>", true), PrettyView::Formatted { text: "<a>\n  <b/>\n</a>".into() });
        assert!(matches!(pretty(BodyKind::Text, "x", true), PrettyView::Unavailable { .. }));
        let big = format!("[{}0]", "0,".repeat(MAX_TREE_NODES));
        assert!(matches!(pretty(BodyKind::Json, &big, true), PrettyView::Formatted { .. }));
    }

    #[test]
    fn file_names() {
        assert_eq!(suggested_file_name("https://h/dl/relat%C3%B3rio.pdf?x=1", None, BodyKind::Pdf), "relatório.pdf");
        assert_eq!(suggested_file_name("https://h/api/users", Some("application/json"), BodyKind::Json), "resposta.json");
        assert_eq!(suggested_file_name("https://h/", Some("image/png"), BodyKind::Image), "resposta.png");
        assert_eq!(suggested_file_name("https://h/a%3Fb%2A.txt", None, BodyKind::Text), "a_b_.txt");
        assert_eq!(suggested_file_name("nao-e-url", None, BodyKind::Binary), "resposta.bin");
    }

    #[test]
    fn hex_dump_format() {
        let d = hex_dump(b"Hello, world!\x00\x01\xffABC", 1024);
        assert_eq!(
            d,
            "00000000  48 65 6c 6c 6f 2c 20 77  6f 72 6c 64 21 00 01 ff  |Hello, world!...|\n\
             00000010  41 42 43                                          |ABC|\n"
        );
        assert_eq!(hex_dump(&[0u8; 100], 16).lines().count(), 1);
    }
}
