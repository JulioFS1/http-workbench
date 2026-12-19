//! Autenticação Digest contra um servidor local que valida a resposta.

mod common;

use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use common::request;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use workbench_core::digest_auth::{authorization, parse_challenge};
use workbench_core::*;
use workbench_executor::{CancellationToken, Executor, ExecutorConfig};

const CHALLENGE: &str = r#"Digest realm="teste@workbench", qop="auth", algorithm=SHA-256, nonce="abc123", opaque="op""#;

fn param(h: &str, name: &str) -> String {
    let i = h.find(&format!("{name}=")).unwrap() + name.len() + 1;
    let rest = &h[i..];
    if let Some(r) = rest.strip_prefix('"') { r[..r.find('"').unwrap()].to_string() } else { rest[..rest.find(',').unwrap_or(rest.len())].to_string() }
}

async fn spawn() -> (String, Arc<AtomicU32>) {
    let hits = Arc::new(AtomicU32::new(0));
    let h = hits.clone();
    let handler = move |method: axum::http::Method, uri: axum::http::Uri, headers: HeaderMap, body: String| {
        let h = h.clone();
        async move {
            h.fetch_add(1, Ordering::SeqCst);
            let Some(auth) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) else {
                return (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, CHALLENGE)], "desafio").into_response();
            };
            let ch = parse_challenge(CHALLENGE).unwrap().unwrap();
            let target = uri.path_and_query().unwrap().as_str().to_string();
            let expected = authorization(&ch, method.as_str(), &target, &param(auth, "username"), "s3nha", &param(auth, "cnonce"), 1).unwrap();
            if param(auth, "uri") == target && param(&expected, "response") == param(auth, "response") {
                (StatusCode::OK, format!("ok {} {body}", param(auth, "username"))).into_response()
            } else {
                (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, CHALLENGE)], "negado").into_response()
            }
        }
    };
    let app = axum::Router::new().fallback(handler);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://{addr}"), hits)
}

async fn run(r: &HttpRequest) -> Result<HttpResponse, ExecutionError> {
    Executor::new(ExecutorConfig { default_proxy: ProxyMode::Direct }).execute(r, &CancellationToken::new()).await
}

#[tokio::test]
async fn digest_answers_challenge_and_resends_body() {
    let (base, hits) = spawn().await;
    let mut r = request(Method::Post, &format!("{base}/area?x=1"));
    r.body = Body::Text { content: "corpo".into() };
    r.auth = Auth::Digest { username: "julio".into(), password: Secret::new("s3nha") };
    let resp = run(&r).await.unwrap();
    assert_eq!(resp.status, 200, "{}", String::from_utf8_lossy(&resp.body.head));
    assert_eq!(String::from_utf8_lossy(&resp.body.head), "ok julio corpo");
    assert_eq!(hits.load(Ordering::SeqCst), 2, "desafio + resposta");
    assert!(resp.timeline.events.iter().any(|e| e.label == "Desafio Digest recebido (401)"));
    let auth = resp.sent.headers.iter().find(|h| h.name == "authorization").unwrap();
    assert!(auth.value.starts_with("Digest ") && !auth.value.contains("response="), "mascarado na exibição: {}", auth.value);
    assert!(resp.sent.notes.iter().any(|n| n.starts_with("Digest:")));
}

#[tokio::test]
async fn digest_wrong_password_shows_final_401() {
    let (base, hits) = spawn().await;
    let mut r = request(Method::Get, &format!("{base}/area"));
    r.auth = Auth::Digest { username: "julio".into(), password: Secret::new("errada") };
    let resp = run(&r).await.unwrap();
    assert_eq!(resp.status, 401);
    assert_eq!(hits.load(Ordering::SeqCst), 2, "não fica tentando de novo");
}
