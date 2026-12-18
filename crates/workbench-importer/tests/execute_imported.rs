//! CT04/CT05: o cURL importado é executado e o servidor recebe o mesmo conteúdo.

use axum::extract::Request;
use workbench_core::{HttpRequest, ProxyMode};
use workbench_executor::{CancellationToken, Executor};
use workbench_importer::curl::{Dialect, import_curl};

async fn echo_server() -> String {
    async fn echo(req: Request) -> axum::Json<serde_json::Value> {
        let method = req.method().to_string();
        let uri = req.uri().to_string();
        let headers: Vec<(String, String)> =
            req.headers().iter().map(|(n, v)| (n.to_string(), v.to_str().unwrap_or("").to_string())).collect();
        let body = axum::body::to_bytes(req.into_body(), usize::MAX).await.unwrap();
        axum::Json(serde_json::json!({"method": method, "uri": uri, "headers": headers, "body": String::from_utf8_lossy(&body)}))
    }
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, axum::Router::new().fallback(echo)).await.unwrap() });
    format!("http://{addr}")
}

async fn run(req: &HttpRequest) -> serde_json::Value {
    let mut req = req.clone();
    req.settings.proxy = ProxyMode::Direct;
    let resp = Executor::default().execute(&req, &CancellationToken::new()).await.unwrap();
    serde_json::from_slice(&resp.body.head).unwrap()
}

fn header(v: &serde_json::Value, name: &str) -> Vec<String> {
    v["headers"].as_array().unwrap().iter().filter(|p| p[0] == name).map(|p| p[1].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn ct04_ct05_import_and_execute() {
    let base = echo_server().await;
    let cmd = format!(
        "curl -X PUT '{base}/clientes/7?campo=a&campo=b' -H 'X-Trace: 1' -H 'X-Trace: 2' -H 'Authorization: Bearer tok-123' -b 's=1; t=2' -H 'Content-Type: application/json' --data-raw '{{\"ativo\":true}}'"
    );
    let o = import_curl(&cmd, Dialect::Bash).unwrap();
    let v = run(&o.request).await;
    assert_eq!(v["method"], "PUT");
    assert_eq!(v["uri"], "/clientes/7?campo=a&campo=b");
    assert_eq!(header(&v, "x-trace"), vec!["1", "2"]);
    assert_eq!(header(&v, "authorization"), vec!["Bearer tok-123"], "autenticação preservada");
    assert_eq!(header(&v, "cookie"), vec!["s=1; t=2"]);
    assert_eq!(header(&v, "content-type"), vec!["application/json"]);
    assert!(header(&v, "accept-encoding").is_empty(), "sem --compressed");
    assert_eq!(v["body"], "{\"ativo\":true}");

    let o = import_curl(&format!("curl -u ana:pw {base}/basic"), Dialect::Bash).unwrap();
    let v = run(&o.request).await;
    assert_eq!(header(&v, "authorization"), vec!["Basic YW5hOnB3"]);

    let o = import_curl(&format!("curl -d 'a=1' -d 'b=2' {base}/form"), Dialect::Bash).unwrap();
    let v = run(&o.request).await;
    assert_eq!(v["method"], "POST");
    assert_eq!(v["body"], "a=1&b=2");
    assert_eq!(header(&v, "content-type"), vec!["application/x-www-form-urlencoded"]);
}
