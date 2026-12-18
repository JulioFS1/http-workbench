//! Pré-visualização isolada de HTML e entrega de PDF, sem dependência do Tauri.
//!
//! O documento é servido pelo protocolo `preview://` (ver `lib.rs`) a partir de um
//! token aleatório, de uso exclusivo de uma pré-visualização. Cada resposta leva
//! o CSP de [`workbench_core::preview::csp`].

use crate::api::ResponseStore;
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::Mutex;
use workbench_core::inspect::{self, BodyKind};
use workbench_core::preview::{self as rules, PreviewOptions, MAX_HTML_PREVIEW, MAX_PDF_PREVIEW};

/// Pré-visualizações abertas mantidas ao mesmo tempo.
pub const MAX_TICKETS: usize = 50;

/// Esquema do protocolo próprio de pré-visualização.
pub const SCHEME: &str = "preview";

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PreviewTicket {
    pub token: String,
    /// URL a carregar (o formato muda por plataforma: `preview://localhost/…` ou
    /// `http://preview.localhost/…` no Windows).
    pub url: String,
    /// Valor do atributo `sandbox` do `<iframe>`.
    pub sandbox: String,
    pub options: PreviewOptions,
}

/// Documento pronto para ser entregue pelo protocolo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewDocument {
    pub content_type: String,
    pub csp: String,
    pub body: Vec<u8>,
}

#[derive(Default)]
pub struct PreviewRegistry {
    tickets: Mutex<VecDeque<(String, String, PreviewOptions)>>,
}

/// URL de um token no protocolo de pré-visualização desta plataforma.
pub fn preview_url(token: &str) -> String {
    if cfg!(windows) || cfg!(target_os = "android") {
        format!("http://{SCHEME}.localhost/{token}")
    } else {
        format!("{SCHEME}://localhost/{token}")
    }
}

/// `true` se `url` pertence ao protocolo de pré-visualização (usado para barrar
/// qualquer outra navegação na janela de preview).
pub fn is_preview_url(url: &str) -> bool {
    url.starts_with(&format!("{SCHEME}://localhost/")) || url.starts_with(&format!("http://{SCHEME}.localhost/"))
}

/// Extrai o token do caminho de uma requisição ao protocolo (`/token`).
pub fn token_from_path(path: &str) -> &str {
    path.trim_start_matches('/').split(['/', '?', '#']).next().unwrap_or("")
}

impl PreviewRegistry {
    /// Cria uma pré-visualização da resposta `execution_id`.
    pub fn create(&self, store: &ResponseStore, execution_id: &str, options: PreviewOptions) -> Result<PreviewTicket, String> {
        let (kind, size) = store
            .with(execution_id, |r| (inspect::detect_kind(r.content_type.as_deref(), &r.body.head, r.body.size), r.body.size))
            .ok_or_else(gone)?;
        if kind != BodyKind::Html {
            return Err("A pré-visualização só está disponível para respostas HTML.".into());
        }
        if size > MAX_HTML_PREVIEW {
            return Err(format!(
                "O HTML tem {size} bytes, acima do limite de pré-visualização ({} MiB). Use Baixar para abri-lo.",
                MAX_HTML_PREVIEW / 1024 / 1024
            ));
        }
        let token = uuid::Uuid::new_v4().simple().to_string();
        if let Ok(mut t) = self.tickets.lock() {
            t.push_back((token.clone(), execution_id.to_string(), options));
            while t.len() > MAX_TICKETS {
                t.pop_front();
            }
        }
        Ok(PreviewTicket {
            url: preview_url(&token),
            token,
            sandbox: rules::iframe_sandbox(options).to_string(),
            options,
        })
    }

    /// Monta o documento de um token, com o CSP correspondente às opções.
    pub fn document(&self, store: &ResponseStore, token: &str) -> Result<PreviewDocument, String> {
        let (execution_id, options) = self
            .tickets
            .lock()
            .ok()
            .and_then(|t| t.iter().find(|(k, _, _)| k == token).map(|(_, id, o)| (id.clone(), *o)))
            .ok_or_else(|| "Pré-visualização desconhecida ou expirada.".to_string())?;
        let (body, content_type, final_url) = store
            .with(&execution_id, |r| (r.body.clone(), r.content_type.clone(), r.final_url.clone()))
            .ok_or_else(gone)?;
        let bytes = body.read_all().map_err(|e| format!("Não foi possível ler o corpo: {e}"))?;
        let bytes = if options.allow_external { rules::inject_base(&bytes, &final_url) } else { bytes };
        Ok(PreviewDocument {
            content_type: rules::html_content_type(content_type.as_deref()),
            csp: rules::csp(options),
            body: bytes,
        })
    }
}

/// Bytes de uma resposta PDF, para o visualizador.
pub fn pdf_bytes(store: &ResponseStore, execution_id: &str) -> Result<Vec<u8>, String> {
    let (kind, body) = store
        .with(execution_id, |r| (inspect::detect_kind(r.content_type.as_deref(), &r.body.head, r.body.size), r.body.clone()))
        .ok_or_else(gone)?;
    if kind != BodyKind::Pdf {
        return Err("A resposta não é um PDF.".into());
    }
    if body.size > MAX_PDF_PREVIEW {
        return Err(format!(
            "O PDF tem {} bytes, acima do limite de pré-visualização ({} MiB). Use Baixar para abri-lo.",
            body.size,
            MAX_PDF_PREVIEW / 1024 / 1024
        ));
    }
    body.read_all().map_err(|e| format!("Não foi possível ler o corpo: {e}"))
}

/// "Proxy" local que aceita conexões e as fecha em seguida. Janelas de preview sem
/// acesso à rede usam este endereço como proxy, então nem conexões antecipadas do
/// motor do navegador (ex.: ao clicar num link, antes de a navegação ser barrada)
/// saem da máquina.
pub struct NetworkBlackhole {
    addr: std::net::SocketAddr,
}

impl NetworkBlackhole {
    pub fn start() -> std::io::Result<Self> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        let addr = listener.local_addr()?;
        std::thread::Builder::new().name("preview-blackhole".into()).spawn(move || {
            for conn in listener.incoming() {
                drop(conn);
            }
        })?;
        Ok(Self { addr })
    }

    pub fn proxy_url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

fn gone() -> String {
    "Esta resposta não está mais disponível; execute a requisição de novo.".into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use workbench_core::{HttpResponse, ResponseBody, ResponseHeader, SentRequest, Timeline};

    fn response(ct: &str, body: &[u8]) -> HttpResponse {
        HttpResponse {
            status: 200,
            reason_phrase: Some("OK".into()),
            http_version: "HTTP/1.1".into(),
            headers: vec![ResponseHeader { name: "content-type".into(), value: ct.into(), lossy: false }],
            cookies: vec![],
            body: ResponseBody::in_memory(body.to_vec()),
            content_type: Some(ct.into()),
            final_url: "https://site.example/pasta/pagina".into(),
            remote_addr: None,
            redirects: vec![],
            timeline: Timeline::default(),
            sent: SentRequest::default(),
            attempts: 1,
        }
    }

    #[test]
    fn html_preview_lifecycle() {
        let store = ResponseStore::default();
        let reg = PreviewRegistry::default();
        store.put("h", response("text/html; charset=utf-8", b"<!doctype html><img src=a.png><script>x()</script>"));

        let t = reg.create(&store, "h", PreviewOptions::default()).unwrap();
        assert_eq!(t.token.len(), 32);
        assert!(is_preview_url(&t.url) && t.url.ends_with(&t.token));
        assert_eq!(t.sandbox, "");
        let doc = reg.document(&store, &t.token).unwrap();
        assert_eq!(doc.content_type, "text/html; charset=utf-8");
        assert!(doc.csp.contains("script-src 'none'"));
        assert_eq!(doc.body, b"<!doctype html><img src=a.png><script>x()</script>".to_vec(), "sem recursos externos, corpo intacto");

        let ext = reg.create(&store, "h", PreviewOptions { allow_scripts: true, allow_external: true }).unwrap();
        assert_ne!(ext.token, t.token);
        assert_eq!(ext.sandbox, "allow-scripts");
        let doc = reg.document(&store, &ext.token).unwrap();
        assert!(String::from_utf8(doc.body).unwrap().starts_with("<!doctype html><base href=\"https://site.example/pasta/pagina\">"));

        assert!(reg.document(&store, "inexistente").is_err());
    }

    #[test]
    fn only_html_and_pdf_and_limits() {
        let store = ResponseStore::default();
        let reg = PreviewRegistry::default();
        store.put("j", response("application/json", b"{}"));
        store.put("p", response("application/pdf", b"%PDF-1.4 conteudo"));
        assert!(reg.create(&store, "j", PreviewOptions::default()).unwrap_err().contains("HTML"));
        assert!(reg.create(&store, "x", PreviewOptions::default()).unwrap_err().contains("não está mais disponível"));
        assert_eq!(pdf_bytes(&store, "p").unwrap(), b"%PDF-1.4 conteudo".to_vec());
        assert!(pdf_bytes(&store, "j").is_err());

        let mut big = response("text/html", b"<p>");
        big.body.size = MAX_HTML_PREVIEW + 1;
        store.put("big", big);
        assert!(reg.create(&store, "big", PreviewOptions::default()).unwrap_err().contains("limite"));
    }

    #[test]
    fn tickets_expire_fifo() {
        let store = ResponseStore::default();
        let reg = PreviewRegistry::default();
        store.put("h", response("text/html", b"<p>oi"));
        let first = reg.create(&store, "h", PreviewOptions::default()).unwrap();
        for _ in 0..MAX_TICKETS {
            reg.create(&store, "h", PreviewOptions::default()).unwrap();
        }
        assert!(reg.document(&store, &first.token).is_err());
    }

    #[test]
    fn blackhole_closes_connections() {
        use std::io::Read;
        let b = NetworkBlackhole::start().unwrap();
        let addr = b.proxy_url().trim_start_matches("http://").to_string();
        let mut s = std::net::TcpStream::connect(&addr).unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut buf = [0u8; 8];
        assert_eq!(s.read(&mut buf).unwrap_or(0), 0, "conexão fechada sem resposta");
    }

    #[test]
    fn urls_and_paths() {
        assert!(is_preview_url("preview://localhost/abc"));
        assert!(is_preview_url("http://preview.localhost/abc"));
        assert!(!is_preview_url("https://evil.example/preview://localhost/"));
        assert!(!is_preview_url("http://preview.localhost.evil.example/"));
        assert_eq!(token_from_path("/abc123"), "abc123");
        assert_eq!(token_from_path("/abc123/a.png?x"), "abc123");
    }
}
