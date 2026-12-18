//! Servidores HTTP locais para os testes de integração.
#![allow(dead_code)]

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Path, Request};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use workbench_core::{HttpRequest, Method, ProxyMode};

/// Servidor axum com rotas de teste. Retorna o endereço base (`http://127.0.0.1:N`).
pub async fn spawn_app() -> (String, Arc<AtomicU32>) {
    let hits = Arc::new(AtomicU32::new(0));
    let h = hits.clone();
    let app = Router::new()
        .route("/status/{code}", get(status).post(status))
        .route("/slow/{ms}", get(slow))
        .route("/slow-body", get(slow_body))
        .route("/redirect/{n}", get(redirect))
        .route("/html", get(|| async { ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], "<html><body><h1>Olá</h1></body></html>") }))
        .route("/cookies", get(cookies))
        .route("/large/{n}", get(large))
        .route("/binary", get(binary))
        .route(
            "/flaky",
            get(move || {
                let h = h.clone();
                async move {
                    if h.fetch_add(1, Ordering::SeqCst) < 2 { StatusCode::SERVICE_UNAVAILABLE } else { StatusCode::OK }
                }
            })
            .post({
                let h = hits.clone();
                move || {
                    let h = h.clone();
                    async move {
                        h.fetch_add(1, Ordering::SeqCst);
                        StatusCode::SERVICE_UNAVAILABLE
                    }
                }
            }),
        )
        .fallback(echo);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), hits)
}

/// Ecoa a requisição recebida em JSON.
async fn echo(req: Request) -> impl IntoResponse {
    let method = req.method().to_string();
    let uri = req.uri().to_string();
    let path = req.uri().path().to_string();
    let query = req.uri().query().map(str::to_string);
    let version = format!("{:?}", req.version());
    let headers: Vec<(String, String)> = req
        .headers()
        .iter()
        .map(|(n, v)| (n.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect();
    let body = axum::body::to_bytes(req.into_body(), usize::MAX).await.unwrap();
    axum::Json(serde_json::json!({
        "method": method,
        "uri": uri,
        "path": path,
        "query": query,
        "version": version,
        "headers": headers,
        "body_len": body.len(),
        "body": String::from_utf8_lossy(&body),
    }))
}

async fn status(Path(code): Path<u16>) -> impl IntoResponse {
    (StatusCode::from_u16(code).unwrap(), format!("status {code}"))
}

async fn slow(Path(ms): Path<u64>) -> impl IntoResponse {
    tokio::time::sleep(Duration::from_millis(ms)).await;
    "ok"
}

async fn slow_body() -> Response {
    let stream = async_stream(10, Duration::from_millis(300));
    Response::builder().header(header::CONTENT_TYPE, "text/plain").body(Body::from_stream(stream)).unwrap()
}

fn async_stream(n: usize, every: Duration) -> impl futures_util::Stream<Item = Result<Bytes, std::io::Error>> {
    futures_util::stream::unfold(0usize, move |i| async move {
        if i >= n {
            return None;
        }
        tokio::time::sleep(every).await;
        Some((Ok(Bytes::from_static(b"chunk\n")), i + 1))
    })
}

async fn redirect(Path(n): Path<u32>) -> Response {
    if n == 0 {
        return "destino".into_response();
    }
    (StatusCode::FOUND, [(header::LOCATION, format!("/redirect/{}", n - 1))]).into_response()
}

async fn cookies() -> impl IntoResponse {
    let mut h = HeaderMap::new();
    h.append(header::SET_COOKIE, "sid=abc123; Path=/; HttpOnly".parse().unwrap());
    h.append(header::SET_COOKIE, "tema=escuro; Max-Age=3600; SameSite=Lax".parse().unwrap());
    (h, "cookies")
}

async fn large(Path(n): Path<usize>) -> impl IntoResponse {
    let body: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
    ([(header::CONTENT_TYPE, "application/octet-stream")], body)
}

async fn binary() -> impl IntoResponse {
    let body: Vec<u8> = (0..=255u8).collect();
    ([(header::CONTENT_TYPE, "application/octet-stream"), (header::CONTENT_DISPOSITION, "attachment; filename=\"dados.bin\"")], body)
}

/// Servidor TCP cru: lê o cabeçalho da requisição e responde com `respond(head)`.
/// Retorna o endereço e um canal com o texto bruto recebido.
pub async fn spawn_raw<F>(respond: F) -> (SocketAddr, tokio::sync::mpsc::UnboundedReceiver<String>)
where
    F: Fn(&str) -> Vec<u8> + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let respond = Arc::new(respond);
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let tx = tx.clone();
            let respond = respond.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut tmp).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&tmp[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&buf).into_owned();
                let _ = tx.send(head.clone());
                let _ = sock.write_all(&respond(&head)).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (addr, rx)
}

/// Requisição com proxy desativado (o ambiente de CI pode ter HTTP(S)_PROXY).
pub fn request(method: Method, url: &str) -> HttpRequest {
    let mut r = HttpRequest::new(method, url);
    r.settings.proxy = ProxyMode::Direct;
    r
}

pub fn json(resp: &workbench_core::HttpResponse) -> serde_json::Value {
    serde_json::from_slice(&resp.body.head).expect("corpo JSON")
}

/// Headers ecoados com um nome.
pub fn echoed(v: &serde_json::Value, name: &str) -> Vec<String> {
    v["headers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p[0].as_str().unwrap() == name)
        .map(|p| p[1].as_str().unwrap().to_string())
        .collect()
}
