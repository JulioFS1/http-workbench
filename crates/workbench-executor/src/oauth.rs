//! OAuth 2.0: obtenção e renovação de tokens (RFC 6749), PKCE (RFC 7636) e
//! retorno do Authorization Code em loopback (RFC 8252).
//!
//! A chamada ao endpoint de token é um `HttpRequest` comum executado pelo mesmo
//! motor, herdando TLS, proxy e timeouts da requisição original. Nada aqui roda
//! sem uma ação explícita do usuário ("Obter token" / "Renovar token").

use crate::{CancellationToken, Executor, random_hex};
use base64::Engine as _;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use workbench_core::{
    Auth, Body, ErrorKind, ExecutionError, FormField, Header, HttpRequest, HttpResponse, Method, OAuth2ClientAuth,
    OAuth2Config, Phase, RetryPolicy,
};

/// Como obter o token.
#[derive(Debug, Clone)]
pub enum TokenGrant {
    ClientCredentials,
    AuthorizationCode { code: String, verifier: Option<String>, redirect_uri: String },
    Refresh,
}

/// Resposta de sucesso do endpoint de token.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(Deserialize)]
struct TokenError {
    error: String,
    #[serde(default)]
    error_description: Option<String>,
}

fn invalid(message: impl Into<String>) -> ExecutionError {
    ExecutionError::new(ErrorKind::Validation, Phase::Prepare, message)
}

fn form_encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Monta a requisição ao endpoint de token. `base` fornece TLS, proxy e timeouts.
pub fn token_request(base: &HttpRequest, cfg: &OAuth2Config, grant: &TokenGrant) -> Result<HttpRequest, ExecutionError> {
    if cfg.token_url.trim().is_empty() {
        return Err(invalid("Informe a URL do endpoint de token."));
    }
    if cfg.client_id.trim().is_empty() {
        return Err(invalid("Informe o client_id."));
    }
    let mut fields = Vec::new();
    match grant {
        TokenGrant::ClientCredentials => fields.push(FormField::new("grant_type", "client_credentials")),
        TokenGrant::AuthorizationCode { code, verifier, redirect_uri } => {
            fields.push(FormField::new("grant_type", "authorization_code"));
            fields.push(FormField::new("code", code));
            fields.push(FormField::new("redirect_uri", redirect_uri));
            if let Some(v) = verifier {
                fields.push(FormField::new("code_verifier", v));
            }
        }
        TokenGrant::Refresh => {
            if cfg.refresh_token.is_empty() {
                return Err(invalid("Não há refresh token para renovar; obtenha um novo token."));
            }
            fields.push(FormField::new("grant_type", "refresh_token"));
            fields.push(FormField::new("refresh_token", cfg.refresh_token.expose()));
        }
    }
    if !cfg.scope.trim().is_empty() && !matches!(grant, TokenGrant::AuthorizationCode { .. }) {
        fields.push(FormField::new("scope", cfg.scope.trim()));
    }
    fields.extend(cfg.extra_params.iter().filter(|f| f.enabled && !f.name.trim().is_empty()).cloned());

    let mut req = HttpRequest::new(Method::Post, cfg.token_url.trim());
    req.settings = base.settings.clone();
    // Uma obtenção de token nunca é repetida automaticamente.
    req.settings.retry = RetryPolicy::default();
    req.headers.push(Header::new("Accept", "application/json"));
    match cfg.client_auth {
        OAuth2ClientAuth::BasicHeader => {
            req.auth = Auth::Basic {
                username: form_encode(&cfg.client_id),
                password: workbench_core::Secret::new(form_encode(cfg.client_secret.expose())),
            };
        }
        OAuth2ClientAuth::RequestBody => {
            fields.push(FormField::new("client_id", &cfg.client_id));
            if !cfg.client_secret.is_empty() {
                fields.push(FormField::new("client_secret", cfg.client_secret.expose()));
            }
        }
    }
    // Clientes públicos (sem secret) com Basic: envia o client_id no corpo.
    if cfg.client_auth == OAuth2ClientAuth::BasicHeader && cfg.client_secret.is_empty() {
        req.auth = Auth::None;
        fields.push(FormField::new("client_id", &cfg.client_id));
    }
    req.body = Body::FormUrlEncoded { fields };
    Ok(req)
}

/// Interpreta a resposta do endpoint de token. Erros OAuth (`error`,
/// `error_description`) viram mensagens claras; o corpo nunca é ecoado (pode
/// conter tokens).
pub fn parse_token_response(resp: &HttpResponse) -> Result<TokenResponse, ExecutionError> {
    let body = &resp.body.head;
    if !resp.body.complete_in_memory {
        return Err(ExecutionError::new(ErrorKind::Authentication, Phase::Process, "Resposta do endpoint de token grande demais."));
    }
    if (200..300).contains(&resp.status) {
        return serde_json::from_slice::<TokenResponse>(body).map_err(|e| {
            ExecutionError::new(
                ErrorKind::Authentication,
                Phase::Process,
                "O endpoint de token respondeu com sucesso, mas sem um JSON com access_token.",
            )
            .with_details(vec![e.to_string(), format!("Content-Type: {}", resp.content_type.as_deref().unwrap_or("(ausente)"))])
        });
    }
    let mut msg = format!("O endpoint de token recusou a solicitação (HTTP {}).", resp.status);
    if let Ok(err) = serde_json::from_slice::<TokenError>(body) {
        msg = format!("O endpoint de token recusou a solicitação (HTTP {}): {}", resp.status, err.error);
        if let Some(d) = err.error_description {
            msg.push_str(&format!(" — {d}"));
        }
        let hint = match err.error.as_str() {
            "invalid_client" => Some("Confira client_id, client_secret e o modo de autenticação do cliente (Basic ou corpo)."),
            "invalid_grant" => Some("O código, o refresh token ou as credenciais expiraram ou são inválidos."),
            "invalid_scope" => Some("Algum escopo pedido não é permitido para este cliente."),
            "unauthorized_client" => Some("Este cliente não pode usar este fluxo; verifique a configuração no provedor."),
            _ => None,
        };
        if let Some(h) = hint {
            msg.push_str(&format!(" {h}"));
        }
    }
    Err(ExecutionError::new(ErrorKind::Authentication, Phase::Process, msg))
}

/// Executa a obtenção/renovação do token.
pub async fn fetch_token(
    executor: &Executor,
    base: &HttpRequest,
    cfg: &OAuth2Config,
    grant: &TokenGrant,
    cancel: &CancellationToken,
) -> Result<TokenResponse, ExecutionError> {
    let req = token_request(base, cfg, grant)?;
    let resp = executor.execute(&req, cancel).await?;
    parse_token_response(&resp)
}

/// Par PKCE (verifier, challenge S256).
pub fn pkce() -> (String, String) {
    let verifier = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_hex(32));
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

/// URL de autorização para abrir no navegador do sistema.
pub fn authorization_url(
    cfg: &OAuth2Config,
    redirect_uri: &str,
    state: &str,
    code_challenge: Option<&str>,
) -> Result<String, ExecutionError> {
    let mut url = url::Url::parse(cfg.authorization_url.trim())
        .map_err(|e| invalid(format!("URL de autorização inválida: {e}.")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid("A URL de autorização deve ser http(s)."));
    }
    if cfg.client_id.trim().is_empty() {
        return Err(invalid("Informe o client_id."));
    }
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", "code");
        q.append_pair("client_id", cfg.client_id.trim());
        q.append_pair("redirect_uri", redirect_uri);
        q.append_pair("state", state);
        if !cfg.scope.trim().is_empty() {
            q.append_pair("scope", cfg.scope.trim());
        }
        if let Some(c) = code_challenge {
            q.append_pair("code_challenge", c);
            q.append_pair("code_challenge_method", "S256");
        }
        for f in cfg.extra_params.iter().filter(|f| f.enabled && !f.name.trim().is_empty()) {
            q.append_pair(&f.name, &f.value);
        }
    }
    Ok(url.into())
}

/// Servidor de retorno em `127.0.0.1` para o Authorization Code.
pub struct Loopback {
    listener: TcpListener,
    port: u16,
}

const CALLBACK_PATH: &str = "/callback";

impl Loopback {
    pub async fn bind(port: Option<u16>) -> Result<Self, ExecutionError> {
        let listener = TcpListener::bind(("127.0.0.1", port.unwrap_or(0))).await.map_err(|e| {
            ExecutionError::new(
                ErrorKind::Connection,
                Phase::Prepare,
                format!("Não foi possível abrir a porta local {} para o retorno do OAuth.", port.unwrap_or(0)),
            )
            .with_details(vec![e.to_string()])
        })?;
        let port = listener.local_addr().map(|a| a.port()).unwrap_or_default();
        Ok(Self { listener, port })
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}{CALLBACK_PATH}", self.port)
    }

    /// Aguarda o retorno do navegador e devolve o `code`. Confere o `state`.
    pub async fn wait(self, state: &str, cancel: &CancellationToken, timeout: Duration) -> Result<String, ExecutionError> {
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline);
        loop {
            let (mut sock, _) = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(crate::cancelled(Phase::AwaitResponse)),
                _ = &mut deadline => {
                    return Err(ExecutionError::new(
                        ErrorKind::Timeout,
                        Phase::AwaitResponse,
                        "O navegador não retornou a autorização a tempo.",
                    ));
                }
                a = self.listener.accept() => match a {
                    Ok(a) => a,
                    Err(_) => continue,
                },
            };
            let mut buf = Vec::with_capacity(2048);
            let mut chunk = [0u8; 1024];
            while buf.len() < 16 * 1024 && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                match tokio::time::timeout(Duration::from_secs(5), sock.read(&mut chunk)).await {
                    Ok(Ok(n)) if n > 0 => buf.extend_from_slice(&chunk[..n]),
                    _ => break,
                }
            }
            let text = String::from_utf8_lossy(&buf);
            let target = text.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("");
            let Ok(url) = url::Url::parse(&format!("http://127.0.0.1{target}")) else { continue };
            if url.path() != CALLBACK_PATH {
                let _ = respond(&mut sock, 404, "Não encontrado.").await;
                continue;
            }
            let get = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
            let result = if let Some(err) = get("error") {
                let desc = get("error_description").map(|d| format!(" — {d}")).unwrap_or_default();
                Err(ExecutionError::new(
                    ErrorKind::Authentication,
                    Phase::AwaitResponse,
                    format!("O provedor negou a autorização: {err}{desc}"),
                ))
            } else if get("state").as_deref() != Some(state) {
                Err(ExecutionError::new(
                    ErrorKind::Authentication,
                    Phase::AwaitResponse,
                    "O retorno do navegador não corresponde a esta autorização (state diferente); foi ignorado por segurança.",
                ))
            } else if let Some(code) = get("code") {
                Ok(code)
            } else {
                Err(ExecutionError::new(ErrorKind::Authentication, Phase::AwaitResponse, "O retorno do navegador não trouxe o código de autorização."))
            };
            let page = match &result {
                Ok(_) => "Autorização recebida pelo HTTP Workbench. Você já pode fechar esta aba.",
                Err(_) => "A autorização não foi concluída. Veja a mensagem no HTTP Workbench.",
            };
            let _ = respond(&mut sock, if result.is_ok() { 200 } else { 400 }, page).await;
            return result;
        }
    }
}

async fn respond(sock: &mut tokio::net::TcpStream, status: u16, text: &str) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        _ => "Bad Request",
    };
    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>HTTP Workbench</title><p style=\"font-family:sans-serif\">{text}</p>"
    );
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    sock.write_all(head.as_bytes()).await?;
    sock.write_all(body.as_bytes()).await?;
    sock.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> OAuth2Config {
        OAuth2Config {
            token_url: "https://auth.local/token".into(),
            authorization_url: "https://auth.local/authorize?prompt=login".into(),
            client_id: "app 1".into(),
            client_secret: workbench_core::Secret::new("s&cret"),
            scope: "read write".into(),
            extra_params: vec![FormField::new("audience", "api")],
            ..Default::default()
        }
    }

    #[test]
    fn client_credentials_request_uses_basic_with_form_encoding() {
        let r = token_request(&HttpRequest::default(), &cfg(), &TokenGrant::ClientCredentials).unwrap();
        assert_eq!(r.method, Method::Post);
        let p = r.prepare();
        let auth = p.headers.iter().find(|h| h.is("authorization")).unwrap();
        let decoded = base64::engine::general_purpose::STANDARD.decode(auth.value.trim_start_matches("Basic ")).unwrap();
        assert_eq!(String::from_utf8(decoded).unwrap(), "app+1:s%26cret");
        let Body::FormUrlEncoded { fields } = &r.body else { panic!() };
        let names: Vec<_> = fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["grant_type", "scope", "audience"]);
    }

    #[test]
    fn body_auth_and_refresh() {
        let mut c = cfg();
        c.client_auth = OAuth2ClientAuth::RequestBody;
        assert!(token_request(&HttpRequest::default(), &c, &TokenGrant::Refresh).is_err(), "sem refresh token");
        c.refresh_token = workbench_core::Secret::new("rt");
        let r = token_request(&HttpRequest::default(), &c, &TokenGrant::Refresh).unwrap();
        assert!(matches!(r.auth, Auth::None));
        let Body::FormUrlEncoded { fields } = &r.body else { panic!() };
        let get = |n: &str| fields.iter().find(|f| f.name == n).map(|f| f.value.as_str());
        assert_eq!((get("grant_type"), get("refresh_token"), get("client_secret")), (Some("refresh_token"), Some("rt"), Some("s&cret")));
    }

    #[test]
    fn authorization_url_has_pkce_and_keeps_existing_query() {
        let (verifier, challenge) = pkce();
        assert!(verifier.len() >= 43 && !verifier.contains('='));
        let u = authorization_url(&cfg(), "http://127.0.0.1:5000/callback", "st", Some(&challenge)).unwrap();
        let parsed = url::Url::parse(&u).unwrap();
        let q: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
        assert_eq!(q["prompt"], "login");
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["code_challenge"], challenge);
        assert_eq!(q["client_id"], "app 1");
        assert_eq!(q["audience"], "api");
        // challenge = BASE64URL(SHA256(verifier))
        let expected = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        assert_eq!(challenge, expected);
    }

    #[tokio::test]
    async fn loopback_checks_state_and_returns_code() {
        let lb = Loopback::bind(None).await.unwrap();
        let uri = lb.redirect_uri();
        let cancel = CancellationToken::new();
        let waiter = tokio::spawn(async move { lb.wait("abc", &cancel, Duration::from_secs(5)).await });
        let get = |path: String| async move {
            let mut s = tokio::net::TcpStream::connect(path.split('/').nth(2).unwrap().to_string()).await.unwrap();
            let target = &path[path.find("/callback").unwrap_or(path.len() - 1)..];
            s.write_all(format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).await.unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            out
        };
        // Caminho errado é ignorado; retorno válido conclui.
        let favicon = uri.replace("/callback", "/favicon.ico");
        assert!(get(format!("{favicon}x")).await.starts_with("HTTP/1.1 404"));
        let page = get(format!("{uri}?code=C0D3&state=abc")).await;
        assert!(page.starts_with("HTTP/1.1 200") && page.contains("pode fechar"));
        assert_eq!(waiter.await.unwrap().unwrap(), "C0D3");
    }

    #[tokio::test]
    async fn loopback_rejects_wrong_state() {
        let lb = Loopback::bind(None).await.unwrap();
        let uri = lb.redirect_uri();
        let cancel = CancellationToken::new();
        let waiter = tokio::spawn(async move { lb.wait("certo", &cancel, Duration::from_secs(5)).await });
        let addr = uri.split('/').nth(2).unwrap().to_string();
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(b"GET /callback?code=x&state=outro HTTP/1.1\r\n\r\n").await.unwrap();
        let err = waiter.await.unwrap().unwrap_err();
        assert!(err.message.contains("state diferente"));
    }
}
