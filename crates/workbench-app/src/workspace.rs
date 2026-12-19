//! Integração entre a execução e a persistência: variáveis do ambiente ativo,
//! mascaramento dos valores secretos e registro no histórico. Sem dependência do
//! Tauri (testável diretamente).

use crate::api::{self, ErrorView, Executions, PreparedView, ResponseStore, ResponseView};
use serde::{Deserialize, Serialize};
use workbench_core::secret::mask;
use workbench_core::validation::ValidationReport;
use workbench_core::variables::resolve_and_validate;
use workbench_core::{ErrorKind, ExecutionError, HttpRequest, Phase};
use workbench_executor::{CancellationToken, Executor};
use workbench_storage::history::HistoryRecord;
use workbench_storage::{ResolvedVariables, Store, StorageError};

/// Valores secretos mais curtos que isso não são mascarados no texto exibido
/// (mascarar, por exemplo, todo "1" tornaria a exibição ilegível).
pub const MIN_MASKED_SECRET: usize = 4;

/// De onde veio a execução e com qual ambiente.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ExecContext {
    pub model_id: Option<String>,
    pub environment_id: Option<String>,
}

/// Validação + prévia do que será enviado, com as variáveis resolvidas.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize)]
pub struct Analysis {
    pub report: ValidationReport,
    /// `None` quando as variáveis não puderam ser resolvidas.
    pub prepared: Option<PreparedView>,
    pub variables: Vec<String>,
}

/// Persistência aberta, ou o motivo de não estar disponível.
pub type Persistence = Result<Store, String>;

/// Situação da persistência e do cofre, para a interface avisar o usuário.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize)]
pub struct StorageStatus {
    /// `false` se o banco não pôde ser aberto (nada é salvo nesta sessão).
    pub available: bool,
    /// Motivo da indisponibilidade do banco.
    pub error: Option<String>,
    pub vault: Option<workbench_storage::vault::VaultStatus>,
    /// Texto explicativo sobre onde e como os segredos são guardados.
    pub vault_description: Option<String>,
}

pub fn storage_status(p: &Persistence) -> StorageStatus {
    match p {
        Ok(s) => StorageStatus {
            available: true,
            error: None,
            vault: Some(s.vault_status()),
            vault_description: Some(s.vault_description()),
        },
        Err(e) => StorageStatus { available: false, error: Some(e.clone()), vault: None, vault_description: None },
    }
}

fn variables(store: Option<&Store>, env: Option<&str>) -> Result<ResolvedVariables, String> {
    match store {
        Some(s) => s.resolve_variables(env).map_err(|e| e.to_string()),
        None => Ok(ResolvedVariables::default()),
    }
}

/// Aplica o proxy global às requisições que "herdam" o proxy. A requisição do
/// construtor (e o modelo) não muda: isso vale só para a cópia que será executada.
fn with_global_proxy(store: Option<&Store>, req: &HttpRequest) -> HttpRequest {
    let mut out = req.clone();
    if matches!(out.settings.proxy, workbench_core::ProxyMode::Inherit)
        && let Some(global) = store.and_then(|s| s.global_proxy().ok()) {
            out.settings.proxy = global.proxy;
        }
    out
}

/// Substitui ocorrências dos valores secretos por uma máscara.
pub fn mask_secrets(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_string();
    let mut sorted: Vec<&String> = secrets.iter().filter(|s| s.chars().count() >= MIN_MASKED_SECRET).collect();
    sorted.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for s in sorted {
        if out.contains(s.as_str()) {
            out = out.replace(s.as_str(), &mask(s));
        }
    }
    out
}

pub fn analyze(store: Option<&Store>, req: &HttpRequest, env: Option<&str>) -> Analysis {
    let used = workbench_core::variables::used_variables(req);
    let vars = match variables(store, env) {
        Ok(v) => v,
        Err(msg) => {
            let mut report = api::validate(req);
            report.issues.insert(
                0,
                workbench_core::Issue {
                    severity: workbench_core::Severity::Error,
                    code: workbench_core::IssueCode::UnresolvedVariable,
                    field: "variables".into(),
                    message: msg,
                },
            );
            return Analysis { report, prepared: None, variables: used };
        }
    };
    let effective = with_global_proxy(store, req);
    let (resolved, report) = resolve_and_validate(&effective, &|n: &str| vars.values.get(n).cloned());
    let prepared = resolved.ok().map(|r| {
        let mut p = api::prepare(&r);
        p.url = mask_secrets(&p.url, &vars.secret_values);
        for h in &mut p.headers {
            h.value = mask_secrets(&h.value, &vars.secret_values);
        }
        p
    });
    Analysis { report, prepared, variables: used }
}

fn validation_error(message: String) -> ErrorView {
    ErrorView::from(ExecutionError::new(ErrorKind::Validation, Phase::Prepare, message))
}

/// Aplica o proxy global, resolve as variáveis e valida. Erros de validação
/// impedem o envio.
fn resolve_for_execution(
    store: Option<&Store>,
    req: &HttpRequest,
    env: Option<&str>,
) -> Result<(HttpRequest, ResolvedVariables), ErrorView> {
    let vars = variables(store, env).map_err(validation_error)?;
    let effective = with_global_proxy(store, req);
    let (resolved, report) = resolve_and_validate(&effective, &|n: &str| vars.values.get(n).cloned());
    let resolved = resolved.map_err(|e| validation_error(e.to_string()))?;
    if report.has_errors() {
        let msgs: Vec<String> = report.errors().map(|i| i.message.clone()).collect();
        return Err(validation_error(msgs.join(" ")));
    }
    Ok((resolved, vars))
}

/// Resolve as variáveis, executa, mascara segredos no que é exibido e registra no
/// histórico. `req` é a requisição como está no construtor (o modelo não muda).
pub async fn execute(
    executor: &Executor,
    executions: &Executions,
    responses: &ResponseStore,
    store: Option<&Store>,
    id: &str,
    req: &HttpRequest,
    ctx: &ExecContext,
) -> Result<ResponseView, ErrorView> {
    let env = ctx.environment_id.as_deref();
    let (mut resolved, vars) = resolve_for_execution(store, req, env)?;
    let display_url = mask_secrets(&resolved.prepare().masked_url(), &vars.secret_values);
    let jar = store.filter(|s| s.cookie_jar_enabled().unwrap_or(false));
    let mut jar_notes = Vec::new();
    let mut secrets = vars.secret_values.clone();
    if let Some(s) = jar {
        let (notes, values) = apply_jar(s, env, &mut resolved, now_ms());
        jar_notes = notes;
        secrets.extend(values);
    }
    let token: CancellationToken = executions.start(id);
    let result = executor.execute(&resolved, &token).await;
    executions.finish(id);

    let secrets = &secrets;
    match result {
        Ok(response) => {
            let mut view = ResponseView::from_response(id, &response);
            if let Some(s) = jar {
                jar_notes.extend(store_jar(s, env, &response, now_ms()));
            }
            view.sent.notes.extend(jar_notes);
            view.sent.url = mask_secrets(&view.sent.url, secrets);
            for h in &mut view.sent.headers {
                h.value = mask_secrets(&h.value, secrets);
            }
            view.final_url = mask_secrets(&view.final_url, secrets);
            if let Some(s) = store {
                record(s, req, ctx, display_url, Some(&response), None);
            }
            responses.put(id, response);
            Ok(view)
        }
        Err(e) => {
            if let Some(s) = store {
                record(s, req, ctx, display_url, None, Some(&e));
            }
            let mut view = ErrorView::from(e);
            view.error.message = mask_secrets(&view.error.message, secrets);
            for d in &mut view.error.details {
                *d = mask_secrets(d, secrets);
            }
            Err(view)
        }
    }
}

/// Acrescenta à cópia que será enviada os cookies do pote que casam com a URL.
/// Cookies da aba Cookies com o mesmo nome têm prioridade; um header `Cookie`
/// escrito à mão desliga o pote nesta requisição (para não enviar dois). Devolve
/// as notas para o usuário e os valores acrescentados (para mascarar na exibição).
fn apply_jar(store: &Store, env: Option<&str>, req: &mut HttpRequest, now: i64) -> (Vec<String>, Vec<String>) {
    let Ok(url) = url::Url::parse(&req.prepare().url) else { return (Vec::new(), Vec::new()) };
    if req.has_enabled_header("cookie") {
        return (vec!["Pote de cookies: não aplicado, porque a requisição já tem um header Cookie escrito à mão.".into()], Vec::new());
    }
    let jar = match store.jar_cookies_for(env, &url, now) {
        Ok(j) => j,
        Err(e) => return (vec![format!("Pote de cookies: não foi possível ler os cookies guardados ({e}).")], Vec::new()),
    };
    let mut added = Vec::new();
    let mut values = Vec::new();
    for c in jar {
        if req.cookies.iter().any(|m| m.enabled && m.name == c.name) || added.contains(&c.name) {
            continue;
        }
        req.cookies.push(workbench_core::RequestCookie::new(c.name.clone(), c.value.clone()));
        values.push(c.value);
        added.push(c.name);
    }
    let notes = if added.is_empty() { Vec::new() } else { vec![format!("Pote de cookies: enviados {}.", added.join(", "))] };
    (notes, values)
}

/// Guarda no pote os `Set-Cookie` da resposta final e resume o que mudou.
fn store_jar(store: &Store, env: Option<&str>, response: &workbench_core::HttpResponse, now: i64) -> Vec<String> {
    if response.cookies.is_empty() {
        return Vec::new();
    }
    let Ok(url) = url::Url::parse(&response.final_url) else { return Vec::new() };
    match store.jar_store(env, &url, &response.cookies, now) {
        Ok(u) => {
            let mut out = Vec::new();
            if !u.stored.is_empty() {
                out.push(format!("Pote de cookies: guardados {}.", u.stored.join(", ")));
            }
            if !u.deleted.is_empty() {
                out.push(format!("Pote de cookies: removidos {}.", u.deleted.join(", ")));
            }
            out.extend(u.rejected.into_iter().map(|r| format!("Pote de cookies: recusado: {r}")));
            out
        }
        Err(e) => vec![format!("Pote de cookies: não foi possível guardar os cookies recebidos ({e}).")],
    }
}

/// Diagnóstico de conexão (DNS, TCP, TLS) com as variáveis do ambiente resolvidas e
/// o proxy global aplicado (para as notas). Cancelável pelo mesmo id de execução.
/// Não entra no histórico.
pub async fn diagnose(
    executions: &Executions,
    store: Option<&Store>,
    id: &str,
    req: &HttpRequest,
    env: Option<&str>,
) -> Result<workbench_core::diagnostics::ConnectionDiagnosis, ErrorView> {
    let (resolved, vars) = resolve_for_execution(store, req, env)?;
    let token = executions.start(id);
    let result = workbench_executor::diagnose::diagnose(&resolved, &token).await;
    executions.finish(id);
    result.map_err(|e| {
        let mut view = ErrorView::from(e);
        view.error.message = mask_secrets(&view.error.message, &vars.secret_values);
        view
    })
}

/// Tokens obtidos para preencher a aba Auth (a interface grava na requisição).
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize)]
pub struct OAuthTokens {
    pub access_token: String,
    /// `None` quando o servidor não devolveu um novo (o atual continua valendo).
    pub refresh_token: Option<String>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub expires_at: Option<i64>,
    pub scope: Option<String>,
    /// Observações (ex.: tipo de token diferente de bearer).
    pub notes: Vec<String>,
}

/// Como o "Obter token" foi pedido.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TokenAction {
    /// Usa o fluxo configurado (client credentials ou authorization code).
    Obtain,
    Refresh,
}

/// Pedido de "Obter/Renovar token".
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Deserialize)]
pub struct TokenCall {
    /// Id para cancelar com `cancel_request`.
    pub execution_id: String,
    pub environment_id: Option<String>,
    pub action: TokenAction,
}

/// Tempo máximo esperando o retorno do navegador no Authorization Code.
pub const AUTHORIZATION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

/// Obtém ou renova o token OAuth 2.0 da requisição (ação explícita do usuário).
/// `open_browser` abre a URL de autorização no navegador do sistema.
pub async fn oauth_token(
    executor: &Executor,
    executions: &Executions,
    store: Option<&Store>,
    req: &HttpRequest,
    call: &TokenCall,
    open_browser: impl FnOnce(&str) -> Result<(), String>,
) -> Result<OAuthTokens, ErrorView> {
    let (id, env, action) = (call.execution_id.as_str(), call.environment_id.as_deref(), call.action);
    use workbench_executor::oauth::{Loopback, TokenGrant, authorization_url, fetch_token, pkce};
    // Só a autenticação e as configurações (TLS, proxy, timeouts) importam aqui: a
    // URL e o corpo da requisição principal não precisam estar prontos.
    let vars = variables(store, env).map_err(validation_error)?;
    let mut carrier = HttpRequest { auth: req.auth.clone(), settings: req.settings.clone(), ..HttpRequest::default() };
    carrier = with_global_proxy(store, &carrier);
    let resolved = workbench_core::variables::resolve(&carrier, &|n: &str| vars.values.get(n).cloned())
        .map_err(|e| validation_error(e.to_string()))?;
    let workbench_core::Auth::OAuth2(cfg) = &resolved.auth else {
        return Err(validation_error("A autenticação desta requisição não é OAuth 2.0.".into()));
    };
    let cancel = executions.start(id);
    let result = async {
        let grant = match (action, cfg.grant) {
            (TokenAction::Refresh, _) => TokenGrant::Refresh,
            (TokenAction::Obtain, workbench_core::OAuth2Grant::ClientCredentials) => TokenGrant::ClientCredentials,
            (TokenAction::Obtain, workbench_core::OAuth2Grant::AuthorizationCode) => {
                let lb = Loopback::bind(cfg.redirect_port).await?;
                let redirect_uri = lb.redirect_uri();
                let state = workbench_executor::random_hex(16);
                let (verifier, challenge) = if cfg.use_pkce { let (v, c) = pkce(); (Some(v), Some(c)) } else { (None, None) };
                let url = authorization_url(cfg, &redirect_uri, &state, challenge.as_deref())?;
                open_browser(&url).map_err(|e| {
                    ExecutionError::new(ErrorKind::Internal, Phase::Prepare, "Não foi possível abrir o navegador do sistema.")
                        .with_details(vec![e])
                })?;
                let code = lb.wait(&state, &cancel, AUTHORIZATION_TIMEOUT).await?;
                TokenGrant::AuthorizationCode { code, verifier, redirect_uri }
            }
        };
        fetch_token(executor, &resolved, cfg, &grant, &cancel).await
    }
    .await;
    executions.finish(id);
    let t = result.map_err(|e| {
        let mut v = ErrorView::from(e);
        v.error.message = mask_secrets(&v.error.message, &vars.secret_values);
        v
    })?;
    let mut notes = Vec::new();
    if let Some(tt) = t.token_type.as_deref().filter(|t| !t.eq_ignore_ascii_case("bearer")) {
        notes.push(format!("O servidor informou token_type \"{tt}\"; o token será enviado com o prefixo configurado (Bearer por padrão)."));
    }
    let expires_at = t.expires_in.map(|s| crate::workspace::now_ms() + (s as i64) * 1000);
    Ok(OAuthTokens { access_token: t.access_token, refresh_token: t.refresh_token, expires_at, scope: t.scope, notes })
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Falha ao gravar o histórico não deve derrubar a execução: apenas é ignorada
/// (o histórico é auxiliar e a resposta já está na tela).
fn record(
    store: &Store,
    req: &HttpRequest,
    ctx: &ExecContext,
    display_url: String,
    response: Option<&workbench_core::HttpResponse>,
    error: Option<&ExecutionError>,
) {
    let body = response.and_then(|r| r.body.complete_in_memory.then(|| (r.body.head.as_slice(), r.content_type.clone())));
    let rec = HistoryRecord {
        request: req,
        display_url,
        status: response.map(|r| r.status),
        error_kind: error.map(|e| serde_json::to_value(e.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()),
        error_title: error.map(|e| e.kind.title().to_string()),
        duration_ms: response.map(|r| r.timeline.total_ms).unwrap_or(0.0),
        response_size: response.map(|r| r.body.size),
        model_id: ctx.model_id.clone(),
        environment_id: ctx.environment_id.clone(),
        response_body: body,
    };
    let _ = store.add_history(&rec);
}

/// Erro de persistência no formato da interface.
pub fn storage_err(e: StorageError) -> workbench_storage::StorageErrorView {
    e.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::response::IntoResponse;
    use workbench_core::{Header, Method, ProxyMode};
    use workbench_storage::VariableInput;
    use workbench_storage::vault::StaticKey;

    async fn server() -> String {
        use axum::routing::get;
        let app = axum::Router::new().fallback(get(|headers: axum::http::HeaderMap| async move {
            format!("token={}", headers.get("x-token").and_then(|v| v.to_str().ok()).unwrap_or(""))
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        format!("http://{addr}")
    }

    fn setup(base: &str) -> (Store, String) {
        let s = Store::open_in_memory(&StaticKey([4; 32])).unwrap();
        let env = s.create_environment("Dev").unwrap();
        s.save_variables(
            Some(&env.id),
            &[
                VariableInput { id: None, name: "base".into(), value: Some(base.into()), is_secret: false, enabled: true },
                VariableInput { id: None, name: "tok".into(), value: Some("segredo-123".into()), is_secret: true, enabled: true },
            ],
        )
        .unwrap();
        (s, env.id)
    }

    fn req() -> HttpRequest {
        let mut r = HttpRequest::new(Method::Get, "{{base}}/x?t={{tok}}");
        r.headers.push(Header::new("X-Token", "{{tok}}"));
        r.settings.proxy = ProxyMode::Direct;
        r
    }

    #[tokio::test]
    async fn ct15_variables_resolved_masked_and_recorded() {
        let base = server().await;
        let (store, env) = setup(&base);
        let ctx = ExecContext { model_id: Some("m".into()), environment_id: Some(env.clone()) };
        let v = execute(&Executor::default(), &Executions::default(), &ResponseStore::default(), Some(&store), "1", &req(), &ctx)
            .await
            .unwrap();
        assert_eq!(v.body_text, "token=segredo-123", "valor real enviado");
        assert!(!v.sent.url.contains("segredo-123") && !v.final_url.contains("segredo-123"));
        assert!(v.sent.headers.iter().all(|h| !h.value.contains("segredo-123")));

        let h = store.list_history("", 10, 0).unwrap();
        assert_eq!(h.len(), 1);
        assert!(!h[0].url.contains("segredo-123"), "histórico mascarado: {}", h[0].url);
        assert_eq!(h[0].model_id.as_deref(), Some("m"));
        let d = store.get_history(&h[0].id).unwrap();
        assert_eq!(d.request.url, "{{base}}/x", "histórico guarda o modelo sem resolver");

        let a = analyze(Some(&store), &req(), Some(&env));
        assert!(!a.report.has_errors());
        let p = a.prepared.unwrap();
        assert!(p.url.starts_with(&base) && !p.url.contains("segredo-123"));
        assert_eq!(a.variables, vec!["base", "tok"]);
    }

    #[tokio::test]
    async fn cookie_jar_stores_and_resends_when_enabled() {
        use axum::routing::get;
        let app = axum::Router::new()
            .route("/login", get(|| async { ([("set-cookie", "sid=valor-sessao-1; Path=/; Max-Age=600")], "ok").into_response() }))
            .route("/eco", get(|h: axum::http::HeaderMap| async move { h.get("cookie").and_then(|v| v.to_str().ok()).unwrap_or("").to_string() }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let store = Store::open_in_memory(&StaticKey([4; 32])).unwrap();
        let run = |path: &str| {
            let mut r = HttpRequest::new(Method::Get, &format!("{base}{path}"));
            r.settings.proxy = ProxyMode::Direct;
            r
        };
        let ctx = ExecContext::default();
        let go = |r: HttpRequest| {
            let store = &store;
            let ctx = &ctx;
            async move { execute(&Executor::default(), &Executions::default(), &ResponseStore::default(), Some(store), "1", &r, ctx).await.unwrap() }
        };

        // Desligado (padrão): nada é guardado.
        go(run("/login")).await;
        assert!(store.jar_list(None).unwrap().is_empty());

        store.set_cookie_jar_enabled(true).unwrap();
        let v = go(run("/login")).await;
        assert!(v.sent.notes.iter().any(|n| n.contains("guardados sid")), "{:?}", v.sent.notes);
        let v = go(run("/eco")).await;
        assert_eq!(v.body_text, "sid=valor-sessao-1");
        assert!(v.sent.headers.iter().all(|h| !h.value.contains("valor-sessao-1")), "valor mascarado na exibição");
        assert!(v.sent.notes.iter().any(|n| n.contains("enviados sid")));

        // O cookie da aba Cookies com o mesmo nome vence.
        let mut manual = run("/eco");
        manual.cookies.push(workbench_core::RequestCookie::new("sid", "manual"));
        assert_eq!(go(manual).await.body_text, "sid=manual");

        // O histórico guarda a requisição do construtor, sem os cookies do pote.
        for h in store.list_history("", 10, 0).unwrap() {
            assert!(store.get_history(&h.id).unwrap().request.cookies.iter().all(|c| c.value != "valor-sessao-1"));
        }
    }

    #[tokio::test]
    async fn diagnose_resolves_variables_and_skips_history() {
        let base = server().await;
        let (store, env) = setup(&base);
        let d = diagnose(&Executions::default(), Some(&store), "d1", &req(), Some(&env)).await.unwrap();
        assert!(d.ok() && d.tls.is_none());
        assert!(d.connected_to.unwrap().starts_with("127.0.0.1:"));
        assert!(store.list_history("", 10, 0).unwrap().is_empty());
        let err = diagnose(&Executions::default(), Some(&store), "d2", &req(), None).await.unwrap_err();
        assert_eq!(err.error.kind, ErrorKind::Validation);
    }

    #[tokio::test]
    async fn undefined_variable_blocks_execution() {
        let (store, _) = setup("http://127.0.0.1:9");
        let err = execute(&Executor::default(), &Executions::default(), &ResponseStore::default(), Some(&store), "1", &req(), &ExecContext::default())
            .await
            .unwrap_err();
        assert_eq!(err.error.kind, ErrorKind::Validation);
        assert!(err.error.message.contains("{{base}}") && err.error.message.contains("{{tok}}"));
        assert!(store.list_history("", 10, 0).unwrap().is_empty(), "nada enviado, nada registrado");
        let a = analyze(Some(&store), &req(), None);
        assert!(a.report.has_errors() && a.prepared.is_none());
    }

    #[tokio::test]
    async fn inherit_uses_global_proxy() {
        // O "proxy" é o servidor de teste: recebe a requisição em forma absoluta.
        let proxy = server().await;
        let store = Store::open_in_memory(&StaticKey([5; 32])).unwrap();
        store
            .set_global_proxy(&ProxyMode::Custom(workbench_core::ProxyConfig { http: Some(proxy), ..Default::default() }))
            .unwrap();
        let mut r = HttpRequest::new(Method::Get, "http://destino.invalid/x");
        r.headers.push(Header::new("X-Token", "via-proxy"));
        assert_eq!(r.settings.proxy, ProxyMode::Inherit);
        let v = execute(&Executor::default(), &Executions::default(), &ResponseStore::default(), Some(&store), "1", &r, &ExecContext::default())
            .await
            .unwrap();
        assert_eq!(v.body_text, "token=via-proxy", "passou pelo proxy global");

        // Uma requisição com proxy próprio ignora o global.
        r.settings.proxy = ProxyMode::Direct;
        let err = execute(&Executor::default(), &Executions::default(), &ResponseStore::default(), Some(&store), "2", &r, &ExecContext::default())
            .await
            .unwrap_err();
        assert_eq!(err.error.kind, ErrorKind::Dns);
    }

    #[tokio::test]
    async fn oauth_client_credentials_uses_secret_variable() {
        use axum::routing::post;
        let app = axum::Router::new().route(
            "/token",
            post(|headers: axum::http::HeaderMap| async move {
                // "app:segredo-123" em Base64.
                if headers.get("authorization").and_then(|v| v.to_str().ok()) == Some("Basic YXBwOnNlZ3JlZG8tMTIz") {
                    axum::Json(serde_json::json!({"access_token": "at", "token_type": "mac", "expires_in": 60})).into_response()
                } else {
                    (axum::http::StatusCode::UNAUTHORIZED, axum::Json(serde_json::json!({"error": "invalid_client"}))).into_response()
                }
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let (store, env) = setup(&format!("http://{addr}"));
        let cfg = workbench_core::OAuth2Config {
            token_url: "{{base}}/token".into(),
            client_id: "app".into(),
            client_secret: workbench_core::Secret::new("{{tok}}"),
            ..Default::default()
        };
        // URL ainda vazia: obter o token não depende da requisição principal estar pronta.
        let mut r = HttpRequest::new(Method::Get, "");
        r.settings.proxy = ProxyMode::Direct;
        r.auth = workbench_core::Auth::OAuth2(Box::new(cfg));
        let before = now_ms();
        let call = TokenCall { execution_id: "o".into(), environment_id: Some(env), action: TokenAction::Obtain };
        let t = oauth_token(&Executor::default(), &Executions::default(), Some(&store), &r, &call, |_| {
            panic!("client credentials não abre navegador")
        })
        .await
        .unwrap();
        assert_eq!(t.access_token, "at");
        assert!(t.expires_at.unwrap() >= before + 60_000);
        assert!(t.notes[0].contains("mac"));
        assert!(store.list_history("", 10, 0).unwrap().is_empty(), "obter token não vai para o histórico");
    }

    #[test]
    fn masking() {
        let s = vec!["abc".to_string(), "segredo".to_string(), "segredo-longo".to_string()];
        assert_eq!(mask_secrets("x segredo-longo y segredo abc", &s), "x ••••••••ongo y •••••••• abc");
    }
}
