//! Aplicativo desktop do HTTP Workbench.
//!
//! Os comandos Tauri abaixo apenas desserializam a entrada e delegam a
//! [`api`], que por sua vez usa `workbench-core` e `workbench-executor`. Nenhuma
//! regra de negócio fica aqui ou no frontend.

pub mod api;
pub mod preview;

use api::{AppDefaults, ErrorView, Executions, FileInfo, PreparedView, ResponseStore, ResponseView, UrlParts};
use preview::{PreviewRegistry, PreviewTicket};
use workbench_core::preview::PreviewOptions;
use workbench_core::status_codes::StatusInfo;
use workbench_core::validation::ValidationReport;
use workbench_core::{HttpRequest, QueryParam};
use workbench_executor::Executor;

#[tauri::command]
fn app_defaults() -> AppDefaults {
    api::defaults()
}

#[tauri::command]
fn import_curl(
    text: String,
    dialect: workbench_importer::curl::Dialect,
) -> Result<workbench_importer::ImportOutcome, workbench_importer::ImportError> {
    api::import_curl(&text, dialect)
}

#[tauri::command]
fn looks_like_curl(text: String) -> bool {
    api::looks_like_curl(&text)
}

#[tauri::command]
fn split_url(full: String) -> UrlParts {
    api::split_url(&full)
}

#[tauri::command]
fn join_url(base: String, query: Vec<QueryParam>) -> String {
    api::join_url(&base, &query)
}

#[tauri::command]
fn validate_request(request: HttpRequest) -> ValidationReport {
    api::validate(&request)
}

#[tauri::command]
fn prepare_request(request: HttpRequest) -> PreparedView {
    api::prepare(&request)
}

#[tauri::command]
fn format_body(kind: String, content: String) -> Result<String, String> {
    api::format_body(&kind, &content)
}

#[tauri::command]
fn file_info(path: String) -> Result<FileInfo, String> {
    api::file_info(&path)
}

#[tauri::command]
async fn execute_request(
    executor: tauri::State<'_, Executor>,
    executions: tauri::State<'_, Executions>,
    store: tauri::State<'_, ResponseStore>,
    execution_id: String,
    request: HttpRequest,
) -> Result<ResponseView, ErrorView> {
    api::execute(&executor, &executions, &store, &execution_id, &request).await
}

/// Grava o corpo completo de uma resposta recente no caminho escolhido pelo
/// usuário no diálogo de salvar.
#[tauri::command]
fn save_response_body(store: tauri::State<'_, ResponseStore>, execution_id: String, path: String) -> Result<u64, String> {
    store.save_body(&execution_id, &path)
}

#[tauri::command]
fn status_codes() -> Vec<StatusInfo> {
    api::status_codes()
}

#[tauri::command]
fn cancel_request(executions: tauri::State<'_, Executions>, execution_id: String) -> bool {
    executions.cancel(&execution_id)
}

/// Cria uma pré-visualização isolada de uma resposta HTML (exibida num `<iframe>`
/// com `sandbox` no painel).
#[tauri::command]
fn create_preview(
    store: tauri::State<'_, ResponseStore>,
    previews: tauri::State<'_, PreviewRegistry>,
    execution_id: String,
    options: PreviewOptions,
) -> Result<PreviewTicket, String> {
    previews.create(&store, &execution_id, options)
}

/// Abre a pré-visualização numa janela própria. Essa janela não tem nenhuma
/// capability (não chama comandos do app), não navega para fora do protocolo de
/// preview e não abre novas janelas. É o único lugar onde JavaScript do documento
/// pode rodar, e só por opção explícita do usuário.
#[tauri::command]
async fn open_preview_window(
    app: tauri::AppHandle,
    store: tauri::State<'_, ResponseStore>,
    previews: tauri::State<'_, PreviewRegistry>,
    execution_id: String,
    options: PreviewOptions,
) -> Result<(), String> {
    use tauri::Manager;
    let ticket = previews.create(&store, &execution_id, options)?;
    let final_url = store.with(&execution_id, |r| r.final_url.clone()).unwrap_or_default();
    let url: tauri::Url = ticket.url.parse().map_err(|e| format!("URL de preview inválida: {e}"))?;
    let mut flags = Vec::new();
    if options.allow_scripts {
        flags.push("JavaScript ativo");
    }
    if options.allow_external {
        flags.push("recursos externos");
    }
    let title = if flags.is_empty() {
        format!("Preview — {final_url}")
    } else {
        format!("Preview ({}) — {final_url}", flags.join(", "))
    };
    let mut builder =
        tauri::WebviewWindowBuilder::new(&app, format!("preview-{}", &ticket.token[..16]), tauri::WebviewUrl::CustomProtocol(url))
            .title(title)
            .inner_size(1024.0, 768.0)
            .on_navigation(|u| preview::is_preview_url(u.as_str()))
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny);
    if !options.allow_external {
        let proxy = app.state::<preview::NetworkBlackhole>().proxy_url();
        builder = builder.proxy_url(proxy.parse().map_err(|e| format!("Proxy de bloqueio inválido: {e}"))?);
    }
    // Contexto de navegador próprio (cookies, armazenamento e proxy separados da
    // janela principal), um para cada modo de rede. As pastas são apagadas ao iniciar.
    builder = builder.data_directory(preview_data_dir(&app, options.allow_external)?);
    builder
        .build()
        .map(|_| ())
        .map_err(|e| format!("Não foi possível abrir a janela de preview: {e}"))
}

fn preview_data_dir(app: &tauri::AppHandle, allow_external: bool) -> Result<std::path::PathBuf, String> {
    use tauri::Manager;
    let base = app.path().app_cache_dir().map_err(|e| format!("Pasta de cache indisponível: {e}"))?;
    Ok(base.join(if allow_external { "preview-rede" } else { "preview-isolado" }))
}

/// Bytes de uma resposta PDF, entregues como binário (sem base64).
#[tauri::command]
fn pdf_bytes(store: tauri::State<'_, ResponseStore>, execution_id: String) -> Result<tauri::ipc::Response, String> {
    preview::pdf_bytes(&store, &execution_id).map(tauri::ipc::Response::new)
}

/// Protocolo `preview://`: entrega o documento de um token com o CSP das opções.
fn serve_preview<R: tauri::Runtime>(
    ctx: tauri::UriSchemeContext<'_, R>,
    request: tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    use tauri::Manager;
    use tauri::http::{Response, StatusCode, header};
    let text = |status: StatusCode, msg: String| {
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .header(header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox")
            .body(msg.into_bytes())
            .unwrap_or_default()
    };
    if request.method() != tauri::http::Method::GET {
        return text(StatusCode::METHOD_NOT_ALLOWED, "Método não permitido.".into());
    }
    let app = ctx.app_handle();
    let token = preview::token_from_path(request.uri().path());
    // Só o próprio documento é servido; qualquer subrecurso relativo (a.png...) é 404.
    if request.uri().path().trim_start_matches('/') != token {
        return text(StatusCode::NOT_FOUND, "Recurso não disponível na pré-visualização.".into());
    }
    match app.state::<PreviewRegistry>().document(&app.state::<ResponseStore>(), token) {
        Ok(doc) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, doc.content_type)
            .header(header::CONTENT_SECURITY_POLICY, doc.csp)
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .header(header::REFERRER_POLICY, "no-referrer")
            .header(header::CACHE_CONTROL, "no-store")
            .body(doc.body)
            .unwrap_or_default(),
        Err(msg) => text(StatusCode::NOT_FOUND, msg),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(Executor::default())
        .manage(Executions::default())
        .manage(ResponseStore::default())
        .manage(PreviewRegistry::default())
        .manage(preview::NetworkBlackhole::start().expect("falha ao reservar a porta local de bloqueio do preview"))
        .register_uri_scheme_protocol(preview::SCHEME, serve_preview)
        .setup(|app| {
            // Dados de navegação de previews anteriores não sobrevivem a um reinício.
            for external in [false, true] {
                if let Ok(dir) = preview_data_dir(app.handle(), external) {
                    let _ = std::fs::remove_dir_all(dir);
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_defaults,
            import_curl,
            looks_like_curl,
            split_url,
            join_url,
            validate_request,
            prepare_request,
            format_body,
            file_info,
            execute_request,
            cancel_request,
            save_response_body,
            status_codes,
            create_preview,
            open_preview_window,
            pdf_bytes,
        ])
        .run(tauri::generate_context!())
        .expect("falha ao iniciar o HTTP Workbench");
}
