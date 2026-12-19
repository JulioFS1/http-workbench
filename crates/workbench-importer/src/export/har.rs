//! Requisição → HAR 1.2 com uma entrada. Só a requisição é exportada: a resposta
//! fica com `status: 0` (convenção para requisição não enviada), porque a
//! exportação parte do construtor, não de uma execução.

use super::MASK;
use serde_json::{Value, json};
use workbench_core::sensitive::is_template_only;
use workbench_core::{Auth, Body, Header, HttpRequest, HttpVersionPref, MultipartValue};

/// Data ISO 8601 em UTC a partir de milissegundos desde a época.
pub fn iso8601(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Algoritmo civil_from_days (H. Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3600, rem % 3600 / 60, rem % 60, ms.rem_euclid(1000))
}

fn nv(name: &str, value: &str) -> Value {
    json!({ "name": name, "value": value })
}

pub fn to_har(req: &HttpRequest, started_ms: i64) -> (String, Vec<String>) {
    let mut notes = Vec::new();
    // Basic com a senha já tratada (variável, máscara ou vazia) não pode ser
    // codificado em base64 sem esconder isso: vai em texto, com nota.
    let mut effective = req.clone();
    let mut extra: Vec<Header> = Vec::new();
    if let Auth::Basic { username, password } = &req.auth {
        let pw = password.expose();
        if pw.is_empty() || pw == MASK || is_template_only(pw) {
            effective.auth = Auth::None;
            extra.push(Header::new("Authorization", format!("Basic {username}:{pw}")));
            notes.push("Basic: usuário e senha tratada ficaram em texto no header (sem base64) para a troca ficar visível.".into());
        }
    }
    if let Auth::Digest { .. } = req.auth {
        notes.push("Digest: o HAR não guarda a configuração; o header é calculado só depois do desafio do servidor.".into());
    }
    let prepared = effective.prepare();
    let headers: Vec<Value> = prepared.headers.iter().chain(extra.iter()).map(|h| nv(&h.name, &h.value)).collect();
    let cookies: Vec<Value> = req.cookies.iter().filter(|c| c.enabled).map(|c| nv(&c.name, &c.value)).collect();
    let split = workbench_core::request::url::split_url(&prepared.url);
    let query: Vec<Value> = split.query.iter().map(|q| nv(&q.name, q.value.as_deref().unwrap_or(""))).collect();

    let post: Option<Value> = match &req.body {
        Body::None => None,
        Body::Multipart { fields } => {
            let params: Vec<Value> = fields
                .iter()
                .filter(|f| f.enabled)
                .map(|f| match &f.value {
                    MultipartValue::Text { value, content_type } => {
                        let mut p = nv(&f.name, value);
                        if let Some(ct) = content_type {
                            p["contentType"] = json!(ct);
                        }
                        p
                    }
                    MultipartValue::File { path, file_name, content_type } => {
                        let name = file_name.clone().unwrap_or_else(|| {
                            path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                        });
                        let mut p = json!({ "name": f.name, "fileName": name });
                        if let Some(ct) = content_type {
                            p["contentType"] = json!(ct);
                        }
                        p
                    }
                })
                .collect();
            if fields.iter().any(|f| matches!(f.value, MultipartValue::File { .. })) {
                notes.push("O conteúdo dos arquivos do multipart não vai para o HAR (só o nome).".into());
            }
            Some(json!({ "mimeType": "multipart/form-data", "params": params }))
        }
        Body::Binary { path, content_type } => {
            notes.push(format!("O corpo é o arquivo {}; o HAR leva só o nome, não o conteúdo.", path.display()));
            Some(json!({
                "mimeType": content_type.clone().unwrap_or_else(|| "application/octet-stream".into()),
                "text": "",
                "comment": format!("Corpo enviado do arquivo {}", path.display()),
            }))
        }
        other => {
            let text = String::from_utf8_lossy(&other.inline_bytes().unwrap_or_default()).into_owned();
            let mime = prepared
                .headers
                .iter()
                .rev()
                .find(|h| h.is("content-type"))
                .map(|h| h.value.clone())
                .unwrap_or_default();
            let mut p = json!({ "mimeType": mime, "text": text });
            if let Body::FormUrlEncoded { fields } = other {
                p["params"] = Value::Array(fields.iter().filter(|f| f.enabled).map(|f| nv(&f.name, &f.value)).collect());
            }
            Some(p)
        }
    };
    let body_size = req.body.inline_bytes().map(|b| b.len() as i64).unwrap_or(-1);
    let http_version = match req.settings.http_version {
        HttpVersionPref::Http2Only => "HTTP/2",
        HttpVersionPref::Http3 => "HTTP/3",
        _ => "HTTP/1.1",
    };
    let mut request = json!({
        "method": req.method.as_str(),
        "url": prepared.url,
        "httpVersion": http_version,
        "cookies": cookies,
        "headers": headers,
        "queryString": query,
        "headersSize": -1,
        "bodySize": body_size,
    });
    if let Some(p) = post {
        request["postData"] = p;
    }
    let har = json!({
        "log": {
            "version": "1.2",
            "creator": { "name": "HTTP Workbench", "version": env!("CARGO_PKG_VERSION") },
            "entries": [{
                "startedDateTime": iso8601(started_ms),
                "time": 0,
                "request": request,
                "response": {
                    "status": 0, "statusText": "", "httpVersion": "", "cookies": [], "headers": [],
                    "content": { "size": 0, "mimeType": "x-unknown" }, "redirectURL": "",
                    "headersSize": -1, "bodySize": -1,
                    "comment": "Requisição exportada do construtor, sem execução."
                },
                "cache": {},
                "timings": { "send": 0, "wait": 0, "receive": 0 }
            }]
        }
    });
    let text = serde_json::to_string_pretty(&har).unwrap_or_default();
    (text, notes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::har::import_har_entry;
    use workbench_core::{FormField, Method, MultipartField, RequestCookie, Secret};

    #[test]
    fn date_format() {
        assert_eq!(iso8601(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso8601(1_797_640_000_123), "2026-12-19T00:26:40.123Z");
        assert_eq!(iso8601(951_782_400_000), "2000-02-29T00:00:00.000Z");
    }

    #[test]
    fn roundtrip_through_har_importer() {
        let mut r = HttpRequest::new(Method::Post, "https://api.test/v1/x?q=1&a=%2F");
        r.headers.push(Header::new("X-Trace", "abc"));
        r.cookies.push(RequestCookie::new("sid", "s1"));
        r.auth = Auth::Bearer { token: Secret::new("tok"), prefix: None };
        r.body = Body::FormUrlEncoded { fields: vec![FormField::new("a", "1 2")] };
        let (text, _) = to_har(&r, 0);
        let back = import_har_entry(&text, 0).unwrap().request;
        assert_eq!(back.full_url(), r.full_url());
        assert!(matches!(&back.auth, Auth::Bearer { token, .. } if token.expose() == "tok"));
        assert_eq!(back.cookies, r.cookies);
        assert_eq!(back.body.inline_bytes(), r.body.inline_bytes());
        assert!(back.headers.iter().any(|h| h.name == "X-Trace"));
    }

    #[test]
    fn treated_basic_and_files() {
        let mut r = HttpRequest::new(Method::Post, "http://h.test/");
        r.auth = Auth::Basic { username: "ana".into(), password: Secret::new("{{password}}") };
        r.body = Body::Multipart {
            fields: vec![MultipartField {
                name: "f".into(),
                value: MultipartValue::File { path: "/x/foto.png".into(), file_name: None, content_type: None },
                enabled: true,
            }],
        };
        let (text, notes) = to_har(&r, 0);
        let v: Value = serde_json::from_str(&text).unwrap();
        let req = &v["log"]["entries"][0]["request"];
        assert!(req["headers"].as_array().unwrap().iter().any(|h| h["value"] == "Basic ana:{{password}}"));
        assert_eq!(req["postData"]["params"][0]["fileName"], "foto.png");
        assert_eq!(notes.len(), 2);
    }
}
