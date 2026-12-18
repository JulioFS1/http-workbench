//! Regras de segurança da pré-visualização de HTML.
//!
//! O conteúdo recebido é exibido num contexto isolado: o CSP montado aqui é
//! entregue junto com o documento e, por padrão, não permite scripts, formulários,
//! frames nem acesso à rede. Scripts e recursos externos só são liberados por
//! opção explícita do usuário ([`PreviewOptions`]).

use serde::{Deserialize, Serialize};

/// Tamanho máximo de HTML pré-visualizado.
pub const MAX_HTML_PREVIEW: u64 = 20 * 1024 * 1024;
/// Tamanho máximo de PDF pré-visualizado.
pub const MAX_PDF_PREVIEW: u64 = 50 * 1024 * 1024;

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PreviewOptions {
    /// Executar JavaScript do documento. Desligado por padrão.
    pub allow_scripts: bool,
    /// Carregar imagens, CSS, fontes e (com scripts) conexões da rede. Desligado
    /// por padrão: recursos remotos podem rastrear a abertura do documento.
    pub allow_external: bool,
}

/// Política de segurança de conteúdo do documento pré-visualizado.
///
/// O diretivo `sandbox` sem `allow-same-origin` dá ao documento uma origem opaca;
/// sem `allow-forms`, `allow-popups`, `allow-modals` e `allow-top-navigation`,
/// formulários, janelas, diálogos e navegação da janela principal ficam bloqueados.
pub fn csp(opts: PreviewOptions) -> String {
    let net = if opts.allow_external { " http: https:" } else { "" };
    let mut d = vec![
        "default-src 'none'".to_string(),
        format!("img-src data:{net}"),
        format!("style-src 'unsafe-inline'{net}"),
        format!("font-src data:{net}"),
        format!("media-src data:{net}"),
        "frame-src 'none'".to_string(),
        "object-src 'none'".to_string(),
        "form-action 'none'".to_string(),
        // Só o <base> inserido pelo próprio app (com a URL final) é aceito.
        format!("base-uri {}", if opts.allow_external { "http: https:" } else { "'none'" }),
    ];
    if opts.allow_scripts {
        d.push(format!("script-src 'unsafe-inline'{net}"));
        d.push(format!("connect-src {}", if opts.allow_external { "http: https:" } else { "'none'" }));
        d.push("sandbox allow-scripts".to_string());
    } else {
        d.push("script-src 'none'".to_string());
        d.push("sandbox".to_string());
    }
    d.join("; ")
}

/// Valor do atributo `sandbox` do `<iframe>` (mesma regra do CSP).
pub fn iframe_sandbox(opts: PreviewOptions) -> &'static str {
    if opts.allow_scripts { "allow-scripts" } else { "" }
}

/// Insere `<base href="...">` para que caminhos relativos apontem para a URL final.
/// O elemento vai logo após o `<!DOCTYPE>` (se houver), para não alterar o modo de
/// renderização. Opera sobre bytes: funciona em qualquer codificação compatível
/// com ASCII; documentos UTF-16 (com BOM) são devolvidos sem alteração.
pub fn inject_base(html: &[u8], base_url: &str) -> Vec<u8> {
    if html.starts_with(&[0xff, 0xfe]) || html.starts_with(&[0xfe, 0xff]) {
        return html.to_vec();
    }
    let escaped = base_url.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;");
    let tag = format!("<base href=\"{escaped}\">");
    let mut start = 0;
    if html.starts_with(&[0xef, 0xbb, 0xbf]) {
        start = 3;
    }
    while html.get(start).is_some_and(|b| b.is_ascii_whitespace()) {
        start += 1;
    }
    let rest = &html[start..];
    let at = if rest.len() >= 9 && rest[..9].eq_ignore_ascii_case(b"<!doctype") {
        rest.iter().position(|&b| b == b'>').map(|p| start + p + 1).unwrap_or(0)
    } else {
        start
    };
    let mut out = Vec::with_capacity(html.len() + tag.len());
    out.extend_from_slice(&html[..at]);
    out.extend_from_slice(tag.as_bytes());
    out.extend_from_slice(&html[at..]);
    out
}

/// `Content-Type` entregue ao visualizador. Mantém o `charset` do servidor; sem ele,
/// o navegador usa o `<meta charset>` do documento.
pub fn html_content_type(server_content_type: Option<&str>) -> String {
    let charset = server_content_type.and_then(|ct| {
        ct.split(';')
            .skip(1)
            .filter_map(|p| p.split_once('='))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case("charset"))
            .map(|(_, v)| v.trim().trim_matches('"').to_string())
    });
    match charset {
        Some(c) if !c.is_empty() && c.chars().all(|ch| ch.is_ascii_alphanumeric() || "-_.:".contains(ch)) => {
            format!("text/html; charset={c}")
        }
        _ => "text/html".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_policy_blocks_everything_active() {
        let c = csp(PreviewOptions::default());
        for d in ["default-src 'none'", "script-src 'none'", "form-action 'none'", "frame-src 'none'", "base-uri 'none'", "img-src data:;"] {
            assert!(c.contains(d), "falta {d:?} em {c}");
        }
        assert!(c.ends_with("sandbox"), "sandbox sem permissões");
        assert!(!c.contains("http:"));
        assert!(!c.contains("connect-src"));
        assert_eq!(iframe_sandbox(PreviewOptions::default()), "");
    }

    #[test]
    fn options_open_only_what_was_asked() {
        let scripts = csp(PreviewOptions { allow_scripts: true, allow_external: false });
        assert!(scripts.contains("script-src 'unsafe-inline';"));
        assert!(scripts.contains("connect-src 'none'"));
        assert!(scripts.contains("sandbox allow-scripts"));
        assert!(!scripts.contains("allow-same-origin") && !scripts.contains("http:"));

        let external = csp(PreviewOptions { allow_scripts: false, allow_external: true });
        assert!(external.contains("img-src data: http: https:"));
        assert!(external.contains("script-src 'none'"));

        let both = csp(PreviewOptions { allow_scripts: true, allow_external: true });
        assert!(both.contains("script-src 'unsafe-inline' http: https:"));
        assert!(both.contains("connect-src http: https:"));
        assert!(!both.contains("allow-same-origin") && !both.contains("allow-forms") && !both.contains("allow-popups"));
    }

    #[test]
    fn base_goes_after_doctype() {
        let out = inject_base(b"<!DOCTYPE html>\n<html><img src=a.png>", "https://h/p/x?a=1&b=\"2\"");
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "<!DOCTYPE html><base href=\"https://h/p/x?a=1&amp;b=&quot;2&quot;\">\n<html><img src=a.png>"
        );
        assert_eq!(inject_base(b"  <p>oi", "https://h/"), b"  <base href=\"https://h/\"><p>oi".to_vec());
        assert_eq!(inject_base(b"\xef\xbb\xbf<!doctype html><p>", "https://h/"), b"\xef\xbb\xbf<!doctype html><base href=\"https://h/\"><p>".to_vec());
        let utf16 = [0xff, 0xfe, b'<', 0];
        assert_eq!(inject_base(&utf16, "https://h/"), utf16.to_vec());
    }

    #[test]
    fn content_type_keeps_server_charset() {
        assert_eq!(html_content_type(Some("text/html; charset=ISO-8859-1")), "text/html; charset=ISO-8859-1");
        assert_eq!(html_content_type(Some("text/html;charset=\"utf-8\"")), "text/html; charset=utf-8");
        assert_eq!(html_content_type(Some("text/html")), "text/html");
        assert_eq!(html_content_type(Some("text/html; charset=x\r\ninjetado")), "text/html");
        assert_eq!(html_content_type(None), "text/html");
    }
}
