//! Operações expostas à interface, sem dependência do Tauri (testáveis
//! diretamente). Os comandos em `lib.rs` são apenas adaptadores finos.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use workbench_core::request::url as core_url;
use workbench_core::validation::{self, ValidationReport};
use workbench_core::{
    ExecutionError, Header, HttpRequest, HttpResponse, Method, QueryParam, RedirectHop,
    ResponseCookie, ResponseHeader, SentRequest, Timeline,
};
use workbench_executor::{CancellationToken, Executor};

/// Quantidade máxima de corpo enviada à interface como texto nesta etapa.
/// O restante continua disponível no motor (Etapa 4 trará download/visualização).
pub const BODY_PREVIEW_LIMIT: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct UrlParts {
    pub base: String,
    pub query: Vec<QueryParam>,
    pub fragment: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct PreparedView {
    pub method: String,
    /// URL final, com credenciais de query mascaradas.
    pub url: String,
    /// Headers que serão entregues ao motor, com valores sensíveis mascarados.
    pub headers: Vec<Header>,
    /// Nomes (minúsculos) dos headers do editor considerados sensíveis, para que a
    /// interface mascare seus valores com a mesma regra do core.
    pub sensitive_header_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct AppDefaults {
    pub request: HttpRequest,
    pub methods: Vec<String>,
    pub common_headers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct FileInfo {
    pub name: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub size: u64,
}

/// Resposta no formato consumido pela interface.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ResponseView {
    pub status: u16,
    pub reason_phrase: Option<String>,
    pub http_version: String,
    pub headers: Vec<ResponseHeader>,
    pub cookies: Vec<ResponseCookie>,
    pub content_type: Option<String>,
    pub final_url: String,
    pub remote_addr: Option<String>,
    pub redirects: Vec<RedirectHop>,
    pub timeline: Timeline,
    pub sent: SentRequest,
    pub attempts: u32,
    /// Tamanho total do corpo, em bytes.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub size: u64,
    /// Corpo como texto (vazio se binário).
    pub body_text: String,
    pub body_is_binary: bool,
    /// `true` se `body_text` mostra só o início do corpo.
    pub body_truncated: bool,
}

impl ResponseView {
    pub fn from_response(r: &HttpResponse) -> Self {
        let head = &r.body.head;
        let is_binary = looks_binary(r.content_type.as_deref(), head);
        let shown = &head[..head.len().min(BODY_PREVIEW_LIMIT)];
        Self {
            status: r.status,
            reason_phrase: r.reason_phrase.clone(),
            http_version: r.http_version.clone(),
            headers: r.headers.clone(),
            cookies: r.cookies.clone(),
            content_type: r.content_type.clone(),
            final_url: r.final_url.clone(),
            remote_addr: r.remote_addr.clone(),
            redirects: r.redirects.clone(),
            timeline: r.timeline.clone(),
            sent: r.sent.clone(),
            attempts: r.attempts,
            size: r.body.size,
            body_text: if is_binary { String::new() } else { String::from_utf8_lossy(shown).into_owned() },
            body_is_binary: is_binary,
            body_truncated: !is_binary && (shown.len() as u64) < r.body.size,
        }
    }
}

/// Heurística: o `Content-Type` decide quando é claramente textual; senão, bytes
/// nulos ou UTF-8 inválido no início indicam binário.
fn looks_binary(content_type: Option<&str>, head: &[u8]) -> bool {
    if let Some(ct) = content_type.map(str::to_ascii_lowercase) {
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

/// Erro de execução com os textos de exibição definidos no core (sem duplicá-los
/// no frontend).
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ErrorView {
    #[serde(flatten)]
    pub error: ExecutionError,
    pub title: String,
    pub phase_label: String,
}

impl From<ExecutionError> for ErrorView {
    fn from(error: ExecutionError) -> Self {
        Self { title: error.kind.title().to_string(), phase_label: error.phase.label().to_string(), error }
    }
}

/// Execuções em andamento, indexadas pelo id gerado na interface.
#[derive(Default)]
pub struct Executions {
    running: Mutex<HashMap<String, CancellationToken>>,
}

impl Executions {
    fn start(&self, id: &str) -> CancellationToken {
        let token = CancellationToken::new();
        if let Ok(mut map) = self.running.lock() {
            if let Some(previous) = map.insert(id.to_string(), token.clone()) {
                previous.cancel();
            }
        }
        token
    }

    fn finish(&self, id: &str) {
        if let Ok(mut map) = self.running.lock() {
            map.remove(id);
        }
    }

    /// Cancela a execução `id`. Retorna `false` se ela não estiver em andamento.
    pub fn cancel(&self, id: &str) -> bool {
        match self.running.lock() {
            Ok(map) => map.get(id).map(|t| t.cancel()).is_some(),
            Err(_) => false,
        }
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.running.lock().map(|m| m.contains_key(id)).unwrap_or(false)
    }
}

pub fn defaults() -> AppDefaults {
    AppDefaults {
        request: HttpRequest::default(),
        methods: Method::STANDARD.iter().map(|m| m.as_str().to_string()).collect(),
        common_headers: workbench_core::http::headers::COMMON_HEADERS.iter().map(|s| s.to_string()).collect(),
    }
}

/// Converte um comando cURL. Nada é executado; o resultado vai para revisão no
/// construtor.
pub fn import_curl(
    text: &str,
    dialect: workbench_importer::curl::Dialect,
) -> Result<workbench_importer::ImportOutcome, workbench_importer::ImportError> {
    workbench_importer::curl::import_curl(text, dialect)
}

pub fn looks_like_curl(text: &str) -> bool {
    workbench_importer::curl::looks_like_curl(text)
}

pub fn split_url(full: &str) -> UrlParts {
    let s = core_url::split_url(full);
    UrlParts { base: s.base, query: s.query, fragment: s.fragment }
}

pub fn join_url(base: &str, query: &[QueryParam]) -> String {
    core_url::join_url(base, query)
}

pub fn validate(req: &HttpRequest) -> ValidationReport {
    validation::validate(req)
}

pub fn prepare(req: &HttpRequest) -> PreparedView {
    let p = req.prepare();
    let mut sensitive: Vec<String> = req
        .headers
        .iter()
        .map(|h| h.name.trim().to_ascii_lowercase())
        .filter(|n| workbench_core::is_sensitive_header(n))
        .collect();
    sensitive.sort();
    sensitive.dedup();
    PreparedView {
        method: p.method.to_string(),
        url: p.masked_url(),
        headers: p.masked_headers(),
        sensitive_header_names: sensitive,
    }
}

pub fn format_body(kind: &str, content: &str) -> Result<String, String> {
    match kind {
        "json" => workbench_core::format::format_json(content),
        "xml" => workbench_core::format::format_xml(content),
        other => Err(format!("Formatação não disponível para '{other}'.")),
    }
}

pub fn file_info(path: &str) -> Result<FileInfo, String> {
    let p = Path::new(path);
    let meta = std::fs::metadata(p).map_err(|e| format!("Não foi possível ler '{path}': {e}"))?;
    if !meta.is_file() {
        return Err(format!("'{path}' não é um arquivo."));
    }
    Ok(FileInfo {
        name: p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        size: meta.len(),
    })
}

pub async fn execute(
    executor: &Executor,
    executions: &Executions,
    id: &str,
    req: &HttpRequest,
) -> Result<ResponseView, ErrorView> {
    let token = executions.start(id);
    let result = executor.execute(req, &token).await;
    executions.finish(id);
    result.map(|r| ResponseView::from_response(&r)).map_err(ErrorView::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use workbench_core::{Body, ErrorKind, ProxyMode};

    async fn server() -> String {
        use axum::routing::get;
        let app = axum::Router::new()
            .route("/slow", get(|| async {
                tokio::time::sleep(Duration::from_secs(5)).await;
                "tarde"
            }))
            .route("/bin", get(|| async { ([("content-type", "application/octet-stream")], vec![0u8, 159, 146, 150]) }))
            .fallback(|| async { ([("content-type", "application/json")], r#"{"ok":true}"#) });
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        format!("http://{addr}")
    }

    fn req(url: &str) -> HttpRequest {
        let mut r = HttpRequest::new(Method::Get, url);
        r.settings.proxy = ProxyMode::Direct;
        r
    }

    #[test]
    fn import_through_api() {
        let o = import_curl("curl -X DELETE https://h/x/1", workbench_importer::curl::Dialect::Auto).unwrap();
        assert_eq!(o.request.method, Method::Delete);
        assert!(looks_like_curl("curl https://h"));
        assert!(import_curl("ls", workbench_importer::curl::Dialect::Auto).is_err());
    }

    #[test]
    fn url_roundtrip_through_api() {
        let parts = split_url("https://h/p?a=1&a=2&b#x");
        assert_eq!(parts.query.len(), 3);
        assert_eq!(parts.fragment.as_deref(), Some("x"));
        assert_eq!(join_url(&parts.base, &parts.query), "https://h/p?a=1&a=2&b");
    }

    #[test]
    fn prepare_masks_secrets() {
        let r = req("http://h/").with_header("Authorization", "Bearer abcdefghijklmnopqrstuvwxyz");
        let p = prepare(&r);
        assert_eq!(p.headers[0].value, "Bearer ••••••••wxyz");
        assert_eq!(p.sensitive_header_names, vec!["authorization"]);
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
    fn file_info_and_format() {
        let dir = std::env::temp_dir().join("hwb-file-info.txt");
        std::fs::write(&dir, b"12345").unwrap();
        let info = file_info(dir.to_str().unwrap()).unwrap();
        assert_eq!((info.name.as_str(), info.size), ("hwb-file-info.txt", 5));
        assert!(file_info("/nao/existe").is_err());
        assert_eq!(format_body("json", "{\"a\":1}").unwrap(), "{\n  \"a\": 1\n}");
        assert!(format_body("text", "x").is_err());
    }

    #[tokio::test]
    async fn execute_and_view() {
        let base = server().await;
        let ex = Executor::default();
        let runs = Executions::default();
        let v = execute(&ex, &runs, "1", &req(&format!("{base}/x")).with_body(Body::None)).await.unwrap();
        assert_eq!(v.status, 200);
        assert_eq!(v.body_text, r#"{"ok":true}"#);
        assert!(!v.body_is_binary && !v.body_truncated);
        assert!(!runs.is_running("1"));

        let v = execute(&ex, &runs, "2", &req(&format!("{base}/bin"))).await.unwrap();
        assert!(v.body_is_binary);
        assert_eq!(v.size, 4);
        assert!(v.body_text.is_empty());
    }

    #[tokio::test]
    async fn cancel_running_execution() {
        let base = server().await;
        let ex = Executor::default();
        let runs = std::sync::Arc::new(Executions::default());
        let r2 = runs.clone();
        let canceller = tokio::spawn(async move {
            for _ in 0..50 {
                if r2.cancel("abc") {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            false
        });
        let err = execute(&ex, &runs, "abc", &req(&format!("{base}/slow"))).await.unwrap_err();
        assert!(canceller.await.unwrap());
        assert_eq!(err.error.kind, ErrorKind::Cancelled);
        assert_eq!(err.title, "Requisição cancelada");
        let json = serde_json::to_value(&err).unwrap();
        assert_eq!(json["kind"], "cancelled", "campos do erro achatados");
        assert!(!runs.cancel("abc"), "nada mais em andamento");
    }
}
