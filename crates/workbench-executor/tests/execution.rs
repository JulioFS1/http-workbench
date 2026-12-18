//! Testes de integração do motor contra servidores HTTP locais.
//! Os identificadores CTxx referem-se aos critérios de aceite da especificação.

mod common;

use common::*;
use std::io::Write;
use std::time::{Duration, Instant};
use workbench_core::*;
use workbench_executor::{CancellationToken, Executor, ExecutorConfig};

fn exec() -> Executor {
    Executor::new(ExecutorConfig { default_proxy: ProxyMode::Direct })
}

async fn run(req: &HttpRequest) -> Result<HttpResponse, ExecutionError> {
    exec().execute(req, &CancellationToken::new()).await
}

#[tokio::test]
async fn ct01_get_with_repeated_query_params() {
    let (base, _) = spawn_app().await;
    let req = request(Method::Get, &format!("{base}/clientes?id=1&id=2&flag&nome=Jo%C3%A3o"));
    let resp = run(&req).await.unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(resp.reason_phrase.as_deref(), Some("OK"));
    assert_eq!(resp.http_version, "HTTP/1.1");
    let v = json(&resp);
    assert_eq!(v["method"], "GET");
    assert_eq!(v["query"], "id=1&id=2&flag&nome=Jo%C3%A3o");
    assert!(resp.content_type.as_deref().unwrap().starts_with("application/json"));
    assert_eq!(resp.body.size as usize, resp.body.head.len());
    assert!(resp.timeline.events.iter().any(|e| e.label == "Status e headers recebidos"));
    assert!(resp.timeline.total_ms > 0.0);
    assert_eq!(req, request(Method::Get, &format!("{base}/clientes?id=1&id=2&flag&nome=Jo%C3%A3o")), "a requisição original não muda");
}

#[tokio::test]
async fn ct02_post_json() {
    let (base, _) = spawn_app().await;
    let body = r#"{"nome":"João","ativo":true}"#;
    let req = request(Method::Post, &format!("{base}/clientes")).with_body(Body::Json { content: body.into() });
    let v = json(&run(&req).await.unwrap());
    assert_eq!(v["body"], body);
    assert_eq!(echoed(&v, "content-type"), vec!["application/json"]);
    assert_eq!(echoed(&v, "content-length"), vec![body.len().to_string()]);
}

#[tokio::test]
async fn ct03_custom_and_repeated_headers_in_order() {
    let (base, _) = spawn_app().await;
    let mut req = request(Method::Get, &format!("{base}/h"))
        .with_header("X-Trace", "um")
        .with_header("X-Outro", "x")
        .with_header("X-Trace", "dois")
        .with_header("User-Agent", "Workbench-Test/1.0");
    req.headers.push(Header::new("X-Desligado", "nao").disabled());
    let resp = run(&req).await.unwrap();
    let v = json(&resp);
    assert_eq!(echoed(&v, "x-trace"), vec!["um", "dois"]);
    assert_eq!(echoed(&v, "x-outro"), vec!["x"]);
    assert_eq!(echoed(&v, "user-agent"), vec!["Workbench-Test/1.0"]);
    assert!(echoed(&v, "x-desligado").is_empty());
    let sent: Vec<_> = resp.sent.headers.iter().filter(|h| h.name == "x-trace").map(|h| h.value.as_str()).collect();
    assert_eq!(sent, vec!["um", "dois"]);
}

#[tokio::test]
async fn raw_wire_order_case_and_engine_headers() {
    let (addr, mut rx) = spawn_raw(|_| b"HTTP/1.1 299 Resposta Personalizada\r\nContent-Length: 2\r\n\r\nok".to_vec()).await;
    let mut req = request(Method::Get, &format!("http://{addr}/x"))
        .with_header("X-B", "2")
        .with_header("X-A", "1")
        .with_header("X-B", "3");
    req.settings.http1_title_case_headers = true;
    let resp = run(&req).await.unwrap();
    let head = rx.recv().await.unwrap();
    let pos = |s: &str| head.find(s).unwrap_or_else(|| panic!("{s} ausente em:\n{head}"));
    // Limitação do motor (http::HeaderMap): valores repetidos mantêm a ordem relativa,
    // mas ficam agrupados na posição da primeira ocorrência do nome.
    assert!(pos("X-B: 2") < pos("X-B: 3") && pos("X-B: 3") < pos("X-A: 1"), "ordem:\n{head}");
    assert!(resp.sent.notes.iter().any(|n| n.contains("agrupados")), "limitação informada");
    assert!(head.contains("Accept: */*"), "Accept do motor:\n{head}");
    assert_eq!(resp.status, 299);
    assert_eq!(resp.reason_phrase.as_deref(), Some("Resposta Personalizada"), "frase do servidor preservada");
}

#[tokio::test]
async fn ct06_custom_methods_are_sent_verbatim() {
    let (base, _) = spawn_app().await;
    for m in ["PURGE", "PROPFIND", "get", "X-CUSTOM"] {
        let req = request(Method::parse(m), &format!("{base}/m")).with_body(Body::Text { content: "corpo".into() });
        let v = json(&run(&req).await.unwrap());
        assert_eq!(v["method"], m);
        assert_eq!(v["body"], "corpo");
    }
}

#[tokio::test]
async fn standard_methods_including_body_on_get_and_delete() {
    let (base, _) = spawn_app().await;
    for m in [Method::Get, Method::Put, Method::Patch, Method::Delete, Method::Options] {
        let req = request(m.clone(), &format!("{base}/m")).with_body(Body::Text { content: "x".into() });
        let v = json(&run(&req).await.unwrap());
        assert_eq!(v["method"], m.as_str());
        assert_eq!(v["body"], "x", "corpo não é descartado em {m}");
    }
    let resp = run(&request(Method::Head, &format!("{base}/m"))).await.unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body.size, 0);
}

#[tokio::test]
async fn ct07_multipart_with_text_and_file() {
    let (base, _) = spawn_app().await;
    let mut file = tempfile::Builder::new().suffix(".txt").tempfile().unwrap();
    write!(file, "conteúdo do arquivo").unwrap();
    let req = request(Method::Post, &format!("{base}/upload")).with_body(Body::Multipart {
        fields: vec![
            MultipartField::text("descricao", "relatório"),
            MultipartField {
                name: "anexo".into(),
                value: MultipartValue::File { path: file.path().into(), file_name: Some("dados.txt".into()), content_type: None },
                enabled: true,
            },
            MultipartField { enabled: false, ..MultipartField::text("ignorado", "x") },
        ],
    });
    let resp = run(&req).await.unwrap();
    let v = json(&resp);
    let ct = &echoed(&v, "content-type")[0];
    assert!(ct.starts_with("multipart/form-data; boundary="), "{ct}");
    let body = v["body"].as_str().unwrap();
    assert!(body.contains("name=\"descricao\"") && body.contains("relatório"));
    assert!(body.contains("filename=\"dados.txt\"") && body.contains("conteúdo do arquivo"));
    assert!(body.contains("Content-Type: text/plain"));
    assert!(!body.contains("ignorado"));
}

#[tokio::test]
async fn form_urlencoded_and_binary_file_body() {
    let (base, _) = spawn_app().await;
    let req = request(Method::Post, &format!("{base}/f")).with_body(Body::FormUrlEncoded {
        fields: vec![FormField::new("a", "1 2"), FormField::new("a", "ç")],
    });
    let v = json(&run(&req).await.unwrap());
    assert_eq!(v["body"], "a=1+2&a=%C3%A7");
    assert_eq!(echoed(&v, "content-type"), vec!["application/x-www-form-urlencoded"]);

    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(&[0u8, 1, 2, 3, 255]).unwrap();
    let req = request(Method::Put, &format!("{base}/b"))
        .with_body(Body::Binary { path: file.path().into(), content_type: Some("image/x-teste".into()) });
    let v = json(&run(&req).await.unwrap());
    assert_eq!(v["body_len"], 5);
    assert_eq!(echoed(&v, "content-length"), vec!["5"]);
    assert_eq!(echoed(&v, "content-type"), vec!["image/x-teste"]);
}

#[tokio::test]
async fn auth_and_cookies_are_applied_and_masked() {
    let (base, _) = spawn_app().await;
    let mut req = request(Method::Get, &format!("{base}/a")).with_auth(Auth::Bearer {
        token: Secret::new("token-muito-secreto-123456"),
        prefix: None,
    });
    req.cookies.push(RequestCookie::new("sessao", "xyz"));
    let resp = run(&req).await.unwrap();
    let v = json(&resp);
    assert_eq!(echoed(&v, "authorization"), vec!["Bearer token-muito-secreto-123456"]);
    assert_eq!(echoed(&v, "cookie"), vec!["sessao=xyz"]);
    let shown = resp.sent.headers.iter().find(|h| h.name == "authorization").unwrap();
    assert!(!shown.value.contains("secreto"), "valor mascarado em `sent`: {}", shown.value);

    let req = request(Method::Get, &format!("{base}/a?x=1")).with_auth(Auth::ApiKey {
        name: "api_key".into(),
        value: Secret::new("chave-123456789"),
        location: ApiKeyLocation::Query,
    });
    let resp = run(&req).await.unwrap();
    assert_eq!(json(&resp)["query"], "x=1&api_key=chave-123456789");
    assert!(!resp.sent.url.contains("chave-123456789"));
}

#[tokio::test]
async fn ct08_ct09_http_errors_are_responses_not_transport_errors() {
    let (base, _) = spawn_app().await;
    for code in [404u16, 500, 418] {
        let resp = run(&request(Method::Get, &format!("{base}/status/{code}"))).await.unwrap();
        assert_eq!(resp.status, code);
        assert_eq!(resp.body.text_lossy(), format!("status {code}"));
    }
}

#[tokio::test]
async fn ct10_connection_refused_is_transport_error() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let err = run(&request(Method::Get, &format!("http://127.0.0.1:{port}/"))).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connection, "{err:?}");
    assert_eq!(err.phase, Phase::Connect);
    assert!(err.message.contains("recusada"), "{}", err.message);
    assert!(!err.details.is_empty());
}

#[tokio::test]
async fn dns_failure_is_classified() {
    let err = run(&request(Method::Get, "http://host-inexistente.invalid/")).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Dns, "{err:?}");
}

#[tokio::test]
async fn tls_against_plain_http_is_tls_error() {
    let (base, _) = spawn_app().await;
    let url = base.replace("http://", "https://");
    let err = run(&request(Method::Get, &url)).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Tls, "{err:?}");
    assert_eq!(err.phase, Phase::TlsHandshake);
}

#[tokio::test]
async fn malformed_response_is_protocol_error() {
    let (addr, _rx) = spawn_raw(|_| b"ISTO NAO E HTTP\r\n\r\n".to_vec()).await;
    let err = run(&request(Method::Get, &format!("http://{addr}/"))).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Protocol, "{err:?}");
}

#[tokio::test]
async fn truncated_body_is_receive_error() {
    let (addr, _rx) = spawn_raw(|_| b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nparcial".to_vec()).await;
    let err = run(&request(Method::Get, &format!("http://{addr}/"))).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Receive, "{err:?}");
    assert_eq!(err.phase, Phase::ReceiveBody, "{err:?}");
}

#[tokio::test]
async fn ct16_total_timeout_is_respected() {
    let (base, _) = spawn_app().await;
    let mut req = request(Method::Get, &format!("{base}/slow/3000"));
    req.settings.timeouts.total_ms = Some(300);
    let t = Instant::now();
    let err = run(&req).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Timeout, "{err:?}");
    assert!(t.elapsed() < Duration::from_millis(1500), "{:?}", t.elapsed());
}

#[tokio::test]
async fn read_timeout_during_body() {
    let (base, _) = spawn_app().await;
    let mut req = request(Method::Get, &format!("{base}/slow-body"));
    req.settings.timeouts.read_ms = Some(100);
    let err = run(&req).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Timeout, "{err:?}");
}

#[tokio::test]
async fn ct18_cancel_while_waiting_and_while_downloading() {
    let (base, _) = spawn_app().await;
    for path in ["/slow/5000", "/slow-body"] {
        let req = request(Method::Get, &format!("{base}{path}"));
        let cancel = CancellationToken::new();
        let c = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            c.cancel();
        });
        let t = Instant::now();
        let err = exec().execute(&req, &cancel).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::Cancelled);
        assert!(t.elapsed() < Duration::from_millis(1500), "{path}: {:?}", t.elapsed());
    }
}

#[tokio::test]
async fn ct19_binary_response_and_large_body_spill_to_file() {
    let (base, _) = spawn_app().await;
    let resp = run(&request(Method::Get, &format!("{base}/binary"))).await.unwrap();
    assert_eq!(resp.body.head, (0..=255u8).collect::<Vec<_>>());
    assert_eq!(resp.content_type.as_deref(), Some("application/octet-stream"));

    let mut req = request(Method::Get, &format!("{base}/large/300000"));
    req.settings.max_body_in_memory = 64 * 1024;
    let resp = run(&req).await.unwrap();
    assert_eq!(resp.body.size, 300_000);
    assert!(!resp.body.complete_in_memory);
    assert_eq!(resp.body.head.len(), 64 * 1024);
    let path = resp.body.file.clone().unwrap();
    let all = resp.body.read_all().unwrap();
    assert_eq!(all.len(), 300_000);
    assert!(all.iter().enumerate().all(|(i, b)| *b == (i % 251) as u8));
    drop(resp);
    assert!(!path.exists(), "arquivo temporário removido ao descartar a resposta");
}

#[tokio::test]
async fn redirects_are_recorded_limited_or_disabled() {
    let (base, _) = spawn_app().await;
    let resp = run(&request(Method::Get, &format!("{base}/redirect/3"))).await.unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(resp.redirects.len(), 3);
    assert!(resp.final_url.ends_with("/redirect/0"));
    assert!(resp.redirects.iter().all(|h| h.status == 302));
    assert!(resp.redirects[0].from.ends_with("/redirect/3") && resp.redirects[0].to.ends_with("/redirect/2"));

    let mut req = request(Method::Get, &format!("{base}/redirect/5"));
    req.settings.redirects.max = 2;
    assert_eq!(run(&req).await.unwrap_err().kind, ErrorKind::Redirect);

    req.settings.redirects.follow = false;
    let resp = run(&req).await.unwrap();
    assert_eq!(resp.status, 302);
    assert!(resp.headers.iter().any(|h| h.name == "location" && h.value == "/redirect/4"));
}

#[tokio::test]
async fn response_cookies_are_parsed() {
    let (base, _) = spawn_app().await;
    let resp = run(&request(Method::Get, &format!("{base}/cookies"))).await.unwrap();
    assert_eq!(resp.cookies.len(), 2);
    assert_eq!(resp.cookies[0].name, "sid");
    assert!(resp.cookies[0].http_only);
    assert_eq!(resp.cookies[1].max_age_secs, Some(3600));
}

#[tokio::test]
async fn ct12_html_is_identified() {
    let (base, _) = spawn_app().await;
    let resp = run(&request(Method::Get, &format!("{base}/html"))).await.unwrap();
    assert!(resp.content_type.unwrap().starts_with("text/html"));
    assert!(resp.body.text_lossy().contains("<h1>Olá</h1>"));
}

#[tokio::test]
async fn http2_prior_knowledge() {
    let (base, _) = spawn_app().await;
    let mut req = request(Method::Get, &format!("{base}/v"));
    req.settings.http_version = HttpVersionPref::Http2Only;
    let resp = run(&req).await.unwrap();
    assert_eq!(resp.http_version, "HTTP/2.0");
    assert_eq!(resp.reason_phrase, None, "HTTP/2 não tem frase de status");
    assert_eq!(json(&resp)["version"], "HTTP/2.0");
}

#[tokio::test]
async fn retries_only_when_configured_and_idempotent() {
    // Padrão: sem retry.
    let (base, hits) = spawn_app().await;
    let resp = run(&request(Method::Get, &format!("{base}/flaky"))).await.unwrap();
    assert_eq!((resp.status, resp.attempts), (503, 1));

    // GET com retry em 503: terceira tentativa responde 200.
    let (base, _) = spawn_app().await;
    let mut req = request(Method::Get, &format!("{base}/flaky"));
    req.settings.retry = RetryPolicy { max_retries: 3, delay_ms: 10, on_status: vec![503], ..Default::default() };
    let resp = run(&req).await.unwrap();
    assert_eq!((resp.status, resp.attempts), (200, 3));
    assert!(resp.timeline.events.iter().any(|e| e.label.contains("tentativa 3")));

    // POST não é repetido sem permissão explícita.
    let (base, hits_post) = spawn_app().await;
    let mut req = request(Method::Post, &format!("{base}/flaky"));
    req.settings.retry = RetryPolicy { max_retries: 3, delay_ms: 10, on_status: vec![503], ..Default::default() };
    let resp = run(&req).await.unwrap();
    assert_eq!(resp.attempts, 1);
    assert_eq!(hits_post.load(std::sync::atomic::Ordering::SeqCst), 1);
    req.settings.retry.allow_non_idempotent = true;
    assert_eq!(run(&req).await.unwrap().attempts, 4);
    let _ = hits;
}

#[tokio::test]
async fn custom_proxy_with_auth() {
    let (proxy, _) = spawn_app().await;
    let mut req = request(Method::Get, "http://destino.invalid/via-proxy?x=1");
    req.settings.proxy = ProxyMode::Custom(ProxyConfig {
        http: Some(proxy.clone()),
        auth: Some(ProxyAuth { username: "u".into(), password: Secret::new("p") }),
        ..Default::default()
    });
    let resp = run(&req).await.unwrap();
    let v = json(&resp);
    assert_eq!(v["uri"], "http://destino.invalid/via-proxy?x=1", "forma absoluta enviada ao proxy");
    assert_eq!(echoed(&v, "proxy-authorization"), vec!["Basic dTpw"]);

    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    req.settings.proxy = ProxyMode::Custom(ProxyConfig { http: Some(format!("http://127.0.0.1:{port}")), ..Default::default() });
    let err = run(&req).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Proxy, "{err:?}");
}

#[tokio::test]
async fn validation_errors_prevent_sending() {
    let (addr, mut rx) = spawn_raw(|_| b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_vec()).await;
    let req = request(Method::Custom("METODO INVALIDO".into()), &format!("http://{addr}/"));
    let err = run(&req).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    let req = request(Method::Post, &format!("http://{addr}/"))
        .with_body(Body::Binary { path: "/nao/existe".into(), content_type: None });
    assert_eq!(run(&req).await.unwrap_err().kind, ErrorKind::Validation);
    assert!(rx.try_recv().is_err(), "nada foi enviado");
}

#[tokio::test]
async fn system_proxy_mode_without_applicable_proxy_reports_connection_error() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let mut req = HttpRequest::new(Method::Get, &format!("http://127.0.0.1:{port}/"));
    req.settings.proxy = ProxyMode::System;
    // 127.0.0.1 está no NO_PROXY dos ambientes de teste ou não há proxy definido.
    let err = Executor::default().execute(&req, &CancellationToken::new()).await.unwrap_err();
    if std::env::var("HTTP_PROXY").or_else(|_| std::env::var("http_proxy")).is_err()
        || std::env::var("NO_PROXY").or_else(|_| std::env::var("no_proxy")).is_ok_and(|v| v.contains("127.0.0.1"))
    {
        assert_eq!(err.kind, ErrorKind::Connection, "{err:?}");
    }
}
