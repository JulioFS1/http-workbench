//! Importador de HAR 1.2 (HTTP Archive, exportado pelas ferramentas de
//! desenvolvedor dos navegadores e por proxies de depuração).
//!
//! Um HAR tem várias entradas: [`har_summary`] lista as entradas (com valores
//! sensíveis da URL mascarados) para o usuário escolher, [`import_har_entry`]
//! converte uma e [`import_har_all`] converte todas as suportadas. A URL é usada
//! como gravada (preserva a codificação original); `queryString` e `cookies` do HAR
//! são cópias derivadas e não são lidas. O corpo vem de `postData.text`, byte a
//! byte. Arquivos enviados em multipart não fazem parte do HAR: o campo é criado e o
//! usuário precisa escolher o arquivo.

use crate::{ImportError, ImportIssue, ImportOutcome, ImportSeverity, normalize};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use workbench_core::request::url::split_url;
use workbench_core::sensitive::is_sensitive_param;
use workbench_core::{Body, HttpRequest, Method, MultipartField, MultipartValue};

#[derive(Deserialize)]
struct Har {
    log: Log,
}

#[derive(Deserialize)]
struct Log {
    #[serde(default)]
    creator: Option<Creator>,
    #[serde(default)]
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
struct Creator {
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "startedDateTime", default)]
    started: String,
    request: Req,
    #[serde(default)]
    response: Option<Resp>,
}

#[derive(Deserialize)]
struct Req {
    method: String,
    url: String,
    #[serde(rename = "httpVersion", default)]
    http_version: String,
    #[serde(default)]
    headers: Vec<NameValue>,
    #[serde(rename = "postData", default)]
    post_data: Option<PostData>,
}

#[derive(Deserialize)]
struct NameValue {
    name: String,
    #[serde(default)]
    value: String,
}

#[derive(Deserialize)]
struct PostData {
    #[serde(rename = "mimeType", default)]
    mime: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    params: Vec<Param>,
    #[serde(default)]
    encoding: Option<String>,
}

#[derive(Deserialize)]
struct Param {
    name: String,
    #[serde(default)]
    value: Option<String>,
    #[serde(rename = "fileName", default)]
    file_name: Option<String>,
    #[serde(rename = "contentType", default)]
    content_type: Option<String>,
}

#[derive(Deserialize)]
struct Resp {
    #[serde(default)]
    status: i64,
}

/// Uma entrada do HAR, para a lista de escolha.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct HarEntrySummary {
    pub index: usize,
    pub method: String,
    /// URL com valores de parâmetros sensíveis mascarados.
    pub url: String,
    /// Status da resposta gravada (`None` se não houve resposta).
    pub status: Option<u16>,
    pub started: String,
    /// Nome sugerido ao salvar como modelo.
    pub name: String,
    /// Motivo de não poder ser importada (ex.: URL `data:`).
    pub unsupported: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct HarSummary {
    /// Programa que gerou o arquivo (ex.: "WebInspector 537.36").
    pub creator: Option<String>,
    pub entries: Vec<HarEntrySummary>,
}

/// Importador de uma entrada escolhida de um HAR.
#[derive(Debug, Clone, Copy, Default)]
pub struct HarImporter {
    pub index: usize,
}

impl crate::Importer for HarImporter {
    fn name(&self) -> &'static str {
        "HAR"
    }
    fn import(&self, input: &str) -> Result<ImportOutcome, ImportError> {
        import_har_entry(input, self.index)
    }
}

/// Parece um HAR? (JSON com `log.entries`; a confirmação vem do parser).
pub fn looks_like_har(text: &str) -> bool {
    let t = text.trim_start();
    t.starts_with('{') && t.contains("\"log\"") && t.contains("\"entries\"")
}

fn parse(input: &str) -> Result<Har, ImportError> {
    serde_json::from_str(input.trim_start_matches('\u{feff}'))
        .map_err(|e| ImportError::new(format!("O arquivo não é um HAR válido: {e}.")))
}

fn unsupported(req: &Req) -> Option<String> {
    let scheme = req.url.split_once(':').map(|(s, _)| s.to_ascii_lowercase()).unwrap_or_default();
    if scheme != "http" && scheme != "https" {
        return Some(format!("URL {scheme}: não é uma requisição HTTP."));
    }
    if req.method.eq_ignore_ascii_case("CONNECT") {
        return Some("CONNECT abre um túnel de proxy e não é reproduzível como requisição.".into());
    }
    None
}

fn masked_url(url: &str) -> String {
    let s = split_url(url);
    let names: Vec<String> = s.query.iter().filter(|q| is_sensitive_param(&q.name)).map(|q| q.name.clone()).collect();
    workbench_core::request::mask_query(url, &names)
}

fn suggested_name(method: &str, url: &str) -> String {
    let base = split_url(url).base;
    let path = base.splitn(4, '/').nth(3).unwrap_or("");
    let last = path.trim_end_matches('/').rsplit('/').next().filter(|s| !s.is_empty());
    let host = base.split('/').nth(2).unwrap_or("");
    format!("{method} {}", last.unwrap_or(host))
}

/// Lista as entradas do HAR.
pub fn har_summary(input: &str) -> Result<HarSummary, ImportError> {
    let har = parse(input)?;
    let creator = har.log.creator.map(|c| format!("{} {}", c.name, c.version).trim().to_string()).filter(|s| !s.is_empty());
    let entries = har
        .log
        .entries
        .iter()
        .enumerate()
        .map(|(index, e)| HarEntrySummary {
            index,
            method: e.request.method.clone(),
            url: masked_url(&e.request.url),
            status: e.response.as_ref().and_then(|r| u16::try_from(r.status).ok()).filter(|s| *s > 0),
            started: e.started.clone(),
            name: suggested_name(&e.request.method, &e.request.url),
            unsupported: unsupported(&e.request),
        })
        .collect();
    Ok(HarSummary { creator, entries })
}

/// Converte a entrada `index`.
pub fn import_har_entry(input: &str, index: usize) -> Result<ImportOutcome, ImportError> {
    let har = parse(input)?;
    let total = har.log.entries.len();
    let entry = har
        .log
        .entries
        .into_iter()
        .nth(index)
        .ok_or_else(|| ImportError::new(format!("O HAR não tem a entrada {} (há {total}).", index + 1)))?;
    convert(entry.request)
}

/// Converte todas as entradas suportadas, na ordem do arquivo. Devolve também
/// quantas foram ignoradas por não serem requisições HTTP reproduzíveis.
pub fn import_har_all(input: &str) -> Result<(Vec<(String, ImportOutcome)>, usize), ImportError> {
    let har = parse(input)?;
    let mut out = Vec::new();
    let mut skipped = 0;
    for e in har.log.entries {
        let name = suggested_name(&e.request.method, &e.request.url);
        match convert(e.request) {
            Ok(o) => out.push((name, o)),
            Err(_) => skipped += 1,
        }
    }
    Ok((out, skipped))
}

struct Notes(Vec<ImportIssue>);

impl Notes {
    fn info(&mut self, m: impl Into<String>) {
        self.0.push(ImportIssue { severity: ImportSeverity::Info, option: None, message: m.into() });
    }
    fn warn(&mut self, m: impl Into<String>) {
        self.0.push(ImportIssue { severity: ImportSeverity::Warning, option: None, message: m.into() });
    }
}

fn convert(r: Req) -> Result<ImportOutcome, ImportError> {
    if let Some(why) = unsupported(&r) {
        return Err(ImportError::new(why));
    }
    let mut notes = Notes(Vec::new());
    let mut req = HttpRequest::new(Method::parse(&r.method), &r.url);
    let authority = req.url.split('/').nth(2).unwrap_or("").to_ascii_lowercase();

    let mut pseudo = Vec::new();
    let mut generated = Vec::new();
    for h in r.headers {
        let lower = h.name.to_ascii_lowercase();
        if h.name.starts_with(':') {
            pseudo.push(h.name);
        } else if lower == "content-length" || (lower == "host" && h.value.eq_ignore_ascii_case(&authority)) {
            generated.push(h.name);
        } else {
            req.headers.push(workbench_core::Header::new(h.name, h.value));
        }
    }
    if !pseudo.is_empty() {
        notes.info(format!("Pseudo-headers do HTTP/2 ignorados ({}): o motor os gera a partir da URL e do método.", pseudo.join(", ")));
    }
    if !generated.is_empty() {
        notes.info(format!("Headers gerados pelo motor foram retirados: {}.", generated.join(", ")));
    }
    if let Some((auth, msg)) = normalize::auth_from_headers(&mut req.headers) {
        req.auth = auth;
        notes.info(msg);
    }
    if let Some((cookies, msg)) = normalize::cookies_from_headers(&mut req.headers) {
        req.cookies = cookies;
        notes.info(msg);
    }
    if let Some(pd) = r.post_data {
        req.body = body(pd, &mut req.headers, &mut notes);
    }
    let v = r.http_version.to_ascii_lowercase();
    if v.contains('3') && (v.starts_with("h3") || v.starts_with("http/3")) {
        notes.warn("A requisição original usou HTTP/3, que o motor ainda não suporta; o protocolo fica em Automático (HTTP/2 ou HTTP/1.1).");
    }
    notes.info("Os headers foram importados como o navegador os enviou (inclusive sec-*, User-Agent e Accept-Encoding).");
    Ok(ImportOutcome { request: req, issues: notes.0, dialect: "har".into() })
}

fn body(pd: PostData, headers: &mut Vec<workbench_core::Header>, notes: &mut Notes) -> Body {
    let header_ct = headers.iter().rev().find(|h| h.is("content-type")).map(|h| h.value.clone());
    let ct = Some(pd.mime.clone()).filter(|m| !m.is_empty()).or(header_ct);
    let is_multipart = ct.as_deref().is_some_and(|c| c.to_ascii_lowercase().starts_with("multipart/form-data"));

    if is_multipart && !pd.params.is_empty() && (pd.text.is_none() || pd.params.iter().any(|p| p.file_name.is_some())) {
        // O texto não traz o conteúdo dos arquivos: remonta pelos campos.
        let before = headers.len();
        headers.retain(|h| !h.is("content-type"));
        if headers.len() != before {
            notes.info("O Content-Type multipart foi retirado: o motor gera um novo boundary.");
        }
        let mut files = Vec::new();
        let fields = pd
            .params
            .into_iter()
            .map(|p| {
                let value = match p.file_name {
                    Some(f) => {
                        files.push(f.clone());
                        MultipartValue::File { path: f.clone().into(), file_name: Some(f), content_type: p.content_type }
                    }
                    None => MultipartValue::Text { value: p.value.unwrap_or_default(), content_type: p.content_type },
                };
                MultipartField { name: p.name, value, enabled: true }
            })
            .collect();
        if !files.is_empty() {
            notes.warn(format!(
                "O HAR não guarda o conteúdo dos arquivos enviados ({}). Escolha cada arquivo na aba Body antes de enviar.",
                files.join(", ")
            ));
        }
        return Body::Multipart { fields };
    }

    let Some(text) = pd.text else {
        if !pd.params.is_empty() {
            notes.warn("O HAR traz só os parâmetros do corpo, sem o texto original; o corpo foi remontado a partir deles.");
            return Body::FormUrlEncoded {
                fields: pd.params.into_iter().map(|p| workbench_core::FormField::new(p.name, p.value.unwrap_or_default())).collect(),
            };
        }
        return Body::None;
    };
    let text = if pd.encoding.as_deref().is_some_and(|e| e.eq_ignore_ascii_case("base64")) {
        match base64::engine::general_purpose::STANDARD.decode(text.trim()).ok().and_then(|b| String::from_utf8(b).ok()) {
            Some(t) => t,
            None => {
                notes.warn("O corpo está em base64 e é binário; corpos binários não são importados do HAR. Use a opção de arquivo na aba Body.");
                return Body::None;
            }
        }
    } else {
        text
    };
    match ct {
        Some(ct) => normalize::text_body(Some(&ct), text, ""),
        None => Body::Raw { content: text, content_type: None },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use workbench_core::Auth;

    const HAR: &str = r#"{"log":{"version":"1.2","creator":{"name":"WebInspector","version":"537.36"},"entries":[
      {"startedDateTime":"2026-12-18T10:00:00Z","request":{"method":"POST","url":"https://api.loja.com/v1/pedidos?api_key=abc123&x=%2F",
        "httpVersion":"h2","headers":[{"name":":authority","value":"api.loja.com"},{"name":":method","value":"POST"},
        {"name":"content-type","value":"application/json"},{"name":"authorization","value":"Bearer tok-999"},
        {"name":"cookie","value":"sid=s1; tema=escuro"},{"name":"content-length","value":"11"},{"name":"sec-fetch-mode","value":"cors"}],
        "queryString":[],"cookies":[],"postData":{"mimeType":"application/json","text":"{\"qtd\": 1}"}},
        "response":{"status":201}},
      {"startedDateTime":"","request":{"method":"GET","url":"data:image/png;base64,AAAA","headers":[]},"response":{"status":200}},
      {"startedDateTime":"","request":{"method":"POST","url":"https://h.test/upload","headers":[{"name":"Content-Type","value":"multipart/form-data; boundary=----X"}],
        "postData":{"mimeType":"multipart/form-data; boundary=----X","params":[{"name":"desc","value":"foto"},{"name":"arq","fileName":"foto.png","contentType":"image/png"}]}},
        "response":{"status":0}}
    ]}}"#;

    #[test]
    fn summary_masks_and_flags_unsupported() {
        assert!(looks_like_har(HAR));
        let s = har_summary(HAR).unwrap();
        assert_eq!(s.creator.as_deref(), Some("WebInspector 537.36"));
        assert_eq!(s.entries.len(), 3);
        let e = &s.entries[0];
        assert!(!e.url.contains("abc123") && e.url.contains("x=%2F"), "{}", e.url);
        assert_eq!((e.status, e.name.as_str()), (Some(201), "POST pedidos"));
        assert!(s.entries[1].unsupported.is_some());
        assert_eq!(s.entries[2].status, None);
    }

    #[test]
    fn converts_entry_faithfully() {
        let o = import_har_entry(HAR, 0).unwrap();
        let r = &o.request;
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.full_url(), "https://api.loja.com/v1/pedidos?api_key=abc123&x=%2F", "codificação original");
        assert!(matches!(&r.auth, Auth::Bearer { token, .. } if token.expose() == "tok-999"));
        assert_eq!(r.cookies.len(), 2);
        let names: Vec<&str> = r.headers.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, vec!["content-type", "sec-fetch-mode"]);
        assert_eq!(r.body, Body::Json { content: "{\"qtd\": 1}".into() });
        assert!(o.issues.iter().any(|i| i.message.contains(":authority")));
        assert!(o.issues.iter().all(|i| !i.message.contains("tok-999") && !i.message.contains("abc123")));
        assert!(import_har_entry(HAR, 1).unwrap_err().message.contains("data"));
        assert!(import_har_entry(HAR, 9).is_err());
    }

    #[test]
    fn multipart_files_need_selection_and_all_skips_unsupported() {
        let o = import_har_entry(HAR, 2).unwrap();
        let Body::Multipart { fields } = &o.request.body else { panic!("{:?}", o.request.body) };
        assert_eq!(fields.len(), 2);
        assert!(matches!(&fields[1].value, MultipartValue::File { file_name: Some(f), .. } if f == "foto.png"));
        assert!(o.request.headers.iter().all(|h| !h.is("content-type")), "boundary antigo retirado");
        assert!(o.issues.iter().any(|i| i.severity == ImportSeverity::Warning && i.message.contains("foto.png")));

        let (all, skipped) = import_har_all(HAR).unwrap();
        assert_eq!((all.len(), skipped), (2, 1));
        assert!(har_summary("{\"log\": 1}").is_err());
    }

    #[test]
    fn base64_and_params_only_bodies() {
        let mk = |pd: &str| format!(r#"{{"log":{{"entries":[{{"request":{{"method":"POST","url":"http://h.test/","headers":[],"postData":{pd}}}}}]}}}}"#);
        let o = import_har_entry(&mk(r#"{"mimeType":"text/plain","text":"b2zDoQ==","encoding":"base64"}"#), 0).unwrap();
        assert_eq!(o.request.body, Body::Text { content: "olá".into() });
        let o = import_har_entry(&mk(r#"{"mimeType":"application/octet-stream","text":"//79","encoding":"base64"}"#), 0).unwrap();
        assert_eq!(o.request.body, Body::None);
        let o = import_har_entry(&mk(r#"{"mimeType":"application/x-www-form-urlencoded","params":[{"name":"a","value":"1"}]}"#), 0).unwrap();
        assert!(matches!(o.request.body, Body::FormUrlEncoded { ref fields } if fields.len() == 1));
    }
}
