//! OAuth 2.0 contra um provedor local de teste.

use axum::extract::Form;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use std::collections::HashMap;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use workbench_core::*;
use workbench_executor::oauth::{Loopback, TokenGrant, authorization_url, fetch_token, pkce};
use workbench_executor::{CancellationToken, Executor, ExecutorConfig};

/// Provedor: aceita client `app`/`segredo` (Basic), code `C0D3` com o verifier
/// correto e refresh `rt-1`.
async fn provider(expected_verifier: Option<String>) -> String {
    let token = move |headers: HeaderMap, Form(f): Form<HashMap<String, String>>| {
        let expected_verifier = expected_verifier.clone();
        async move {
            let basic = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or("");
            let client_ok = basic == "Basic YXBwOnNlZ3JlZG8=" || f.get("client_id").map(String::as_str) == Some("app");
            if !client_ok {
                return (StatusCode::UNAUTHORIZED, axum::Json(serde_json::json!({"error": "invalid_client", "error_description": "cliente desconhecido"}))).into_response();
            }
            let ok = match f.get("grant_type").map(String::as_str) {
                Some("client_credentials") => f.get("scope").map(String::as_str) == Some("ler"),
                Some("authorization_code") => {
                    f.get("code").map(String::as_str) == Some("C0D3") && f.get("code_verifier") == expected_verifier.as_ref()
                }
                Some("refresh_token") => f.get("refresh_token").map(String::as_str) == Some("rt-1"),
                _ => false,
            };
            if ok {
                axum::Json(serde_json::json!({"access_token": "at-novo", "token_type": "Bearer", "expires_in": 3600, "refresh_token": "rt-2"})).into_response()
            } else {
                (StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"error": "invalid_grant"}))).into_response()
            }
        }
    };
    let app = axum::Router::new().route("/token", axum::routing::post(token));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}")
}

fn cfg(base: &str) -> OAuth2Config {
    OAuth2Config {
        token_url: format!("{base}/token"),
        authorization_url: format!("{base}/authorize"),
        client_id: "app".into(),
        client_secret: Secret::new("segredo"),
        scope: "ler".into(),
        ..Default::default()
    }
}

fn base_req() -> HttpRequest {
    let mut r = HttpRequest::default();
    r.settings.proxy = ProxyMode::Direct;
    r
}

fn exec() -> Executor {
    Executor::new(ExecutorConfig { default_proxy: ProxyMode::Direct })
}

#[tokio::test]
async fn client_credentials_and_refresh() {
    let base = provider(None).await;
    let mut c = cfg(&base);
    let t = fetch_token(&exec(), &base_req(), &c, &TokenGrant::ClientCredentials, &CancellationToken::new()).await.unwrap();
    assert_eq!((t.access_token.as_str(), t.expires_in, t.refresh_token.as_deref()), ("at-novo", Some(3600), Some("rt-2")));

    c.refresh_token = Secret::new("rt-1");
    let t = fetch_token(&exec(), &base_req(), &c, &TokenGrant::Refresh, &CancellationToken::new()).await.unwrap();
    assert_eq!(t.access_token, "at-novo");
}

#[tokio::test]
async fn token_errors_are_explained_without_echoing_secrets() {
    let base = provider(None).await;
    let mut c = cfg(&base);
    c.client_secret = Secret::new("errado");
    let e = fetch_token(&exec(), &base_req(), &c, &TokenGrant::ClientCredentials, &CancellationToken::new()).await.unwrap_err();
    assert_eq!(e.kind, ErrorKind::Authentication);
    assert!(e.message.contains("invalid_client") && e.message.contains("cliente desconhecido") && e.message.contains("client_secret"));
    assert!(!format!("{e:?}").contains("errado"));
}

#[tokio::test]
async fn authorization_code_with_pkce_via_loopback() {
    let (verifier, challenge) = pkce();
    let base = provider(Some(verifier.clone())).await;
    let c = cfg(&base);
    let lb = Loopback::bind(None).await.unwrap();
    let redirect = lb.redirect_uri();
    let auth_url = authorization_url(&c, &redirect, "st-1", Some(&challenge)).unwrap();
    assert!(auth_url.contains("code_challenge="));

    // "Navegador": o provedor redireciona para o loopback com code e state.
    let addr = redirect.trim_start_matches("http://").split('/').next().unwrap().to_string();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(b"GET /callback?code=C0D3&state=st-1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await.unwrap();
    });
    let code = lb.wait("st-1", &CancellationToken::new(), Duration::from_secs(5)).await.unwrap();
    let grant = TokenGrant::AuthorizationCode { code, verifier: Some(verifier), redirect_uri: redirect };
    let t = fetch_token(&exec(), &base_req(), &c, &grant, &CancellationToken::new()).await.unwrap();
    assert_eq!(t.access_token, "at-novo");
}

#[tokio::test]
async fn loopback_can_be_cancelled() {
    let lb = Loopback::bind(None).await.unwrap();
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        c2.cancel();
    });
    let e = lb.wait("x", &cancel, Duration::from_secs(30)).await.unwrap_err();
    assert_eq!(e.kind, ErrorKind::Cancelled);
}

#[test]
fn oauth_token_becomes_bearer_header() {
    let mut c = OAuth2Config::default();
    let r = HttpRequest::new(Method::Get, "https://api/x").with_auth(Auth::OAuth2(Box::new(c.clone())));
    assert!(r.prepare().headers.iter().all(|h| !h.is("authorization")), "sem token, sem header");
    c.access_token = Secret::new("abc");
    let r = HttpRequest::new(Method::Get, "https://api/x").with_auth(Auth::OAuth2(Box::new(c)));
    assert_eq!(r.prepare().headers.iter().find(|h| h.is("authorization")).unwrap().value, "Bearer abc");
}
