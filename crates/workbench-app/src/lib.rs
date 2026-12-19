//! Aplicativo desktop do HTTP Workbench.
//!
//! Os comandos Tauri abaixo apenas desserializam a entrada e delegam a
//! [`api`], que por sua vez usa `workbench-core` e `workbench-executor`. Nenhuma
//! regra de negócio fica aqui ou no frontend.

pub mod api;
pub mod preview;
pub mod storage_cmds;
pub mod transfer;
pub mod workspace;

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
fn import_kind(text: String) -> api::ImportKind {
    api::import_kind(&text)
}

/// Entradas de um HAR, para o usuário escolher (URLs com credenciais mascaradas).
#[tauri::command]
fn har_summary(text: String) -> Result<workbench_importer::har::HarSummary, workbench_importer::ImportError> {
    workbench_importer::har::har_summary(&text)
}

#[tauri::command]
fn import_har_entry(text: String, index: usize) -> Result<workbench_importer::ImportOutcome, workbench_importer::ImportError> {
    workbench_importer::har::import_har_entry(&text, index)
}

/// Requisição do construtor → cURL (Bash/PowerShell) ou HAR, com as credenciais
/// tratadas conforme `mode`.
#[tauri::command]
fn export_request(
    request: HttpRequest,
    format: workbench_importer::export::ExportFormat,
    mode: workbench_importer::export::CredentialMode,
) -> workbench_importer::export::ExportOutcome {
    workbench_importer::export::export_request(&request, format, mode, workspace::now_ms())
}

/// Grava uma exportação no caminho escolhido no diálogo de salvar.
#[tauri::command(async)]
fn save_text_file(path: String, text: String) -> Result<(), String> {
    api::save_text_file(&path, &text)
}

/// Lê o arquivo escolhido no diálogo de abrir, para importar.
#[tauri::command(async)]
fn read_import_file(path: String) -> Result<String, String> {
    api::read_import_file(&path)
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
    persistence: tauri::State<'_, workspace::Persistence>,
    execution_id: String,
    request: HttpRequest,
    context: Option<workspace::ExecContext>,
) -> Result<ResponseView, ErrorView> {
    let ctx = context.unwrap_or_default();
    workspace::execute(&executor, &executions, &store, persistence.as_ref().ok(), &execution_id, &request, &ctx).await
}

/// Obtém ou renova o token OAuth 2.0 (ação explícita do usuário). No Authorization
/// Code, abre o navegador do sistema e aguarda o retorno em 127.0.0.1; pode ser
/// cancelado com `cancel_request(executionId)`.
#[tauri::command]
async fn oauth_token(
    app: tauri::AppHandle,
    executor: tauri::State<'_, Executor>,
    executions: tauri::State<'_, Executions>,
    persistence: tauri::State<'_, workspace::Persistence>,
    request: HttpRequest,
    call: workspace::TokenCall,
) -> Result<workspace::OAuthTokens, ErrorView> {
    use tauri_plugin_opener::OpenerExt;
    let open = |url: &str| app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string());
    workspace::oauth_token(&executor, &executions, persistence.as_ref().ok(), &request, &call, open).await
}

/// Diagnóstico de conexão (DNS, TCP, TLS e cadeia de certificados), sem enviar
/// requisição HTTP. Cancelável com `cancel_request(executionId)`.
#[tauri::command]
async fn diagnose_connection(
    executions: tauri::State<'_, Executions>,
    persistence: tauri::State<'_, workspace::Persistence>,
    execution_id: String,
    request: HttpRequest,
    environment_id: Option<String>,
) -> Result<workbench_core::diagnostics::ConnectionDiagnosis, ErrorView> {
    workspace::diagnose(&executions, persistence.as_ref().ok(), &execution_id, &request, environment_id.as_deref()).await
}

/// Validação e prévia com as variáveis do ambiente escolhido resolvidas.
#[tauri::command(async)]
fn analyze_request(
    persistence: tauri::State<'_, workspace::Persistence>,
    request: HttpRequest,
    environment_id: Option<String>,
) -> workspace::Analysis {
    workspace::analyze(persistence.as_ref().ok(), &request, environment_id.as_deref())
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

/// Abre (ou cria) o banco em `<dados do app>/workbench.db`, com a chave do cofre
/// no armazenamento seguro do sistema. Se falhar, o app segue sem persistência.
fn open_storage(app: &tauri::AppHandle) -> workspace::Persistence {
    use tauri::Manager;
    let dir = app.path().app_data_dir().map_err(|e| format!("Pasta de dados indisponível: {e}"))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Não foi possível criar {}: {e}", dir.display()))?;
    let store = workbench_storage::Store::open(&dir.join("workbench.db"), &workbench_storage::vault::OsKeyring)
        .map_err(|e| e.to_string())?;
    store.seed_default_environments().map_err(|e| e.to_string())?;
    // Cookies de sessão não sobrevivem ao fechamento do app (como num navegador).
    store.jar_clear_session().map_err(|e| e.to_string())?;
    Ok(store)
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
        .plugin(tauri_plugin_opener::init())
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
            use tauri::Manager;
            let persistence = open_storage(app.handle());
            if let Err(e) = &persistence {
                eprintln!("Persistência indisponível: {e}");
            }
            app.manage(persistence);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_defaults,
            import_curl,
            looks_like_curl,
            import_kind,
            diagnose_connection,
            har_summary,
            import_har_entry,
            export_request,
            save_text_file,
            read_import_file,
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
            analyze_request,
            oauth_token,
            storage_cmds::storage_status,
            storage_cmds::collection_tree,
            storage_cmds::create_collection,
            storage_cmds::rename_collection,
            storage_cmds::delete_collection,
            storage_cmds::create_folder,
            storage_cmds::rename_folder,
            storage_cmds::delete_folder,
            storage_cmds::create_model,
            storage_cmds::update_model,
            storage_cmds::rename_model,
            storage_cmds::move_model,
            storage_cmds::get_model,
            storage_cmds::duplicate_model,
            storage_cmds::delete_model,
            storage_cmds::search_models,
            storage_cmds::variable_set,
            storage_cmds::create_environment,
            storage_cmds::rename_environment,
            storage_cmds::delete_environment,
            storage_cmds::set_active_environment,
            storage_cmds::save_variables,
            storage_cmds::list_history,
            storage_cmds::get_history,
            storage_cmds::delete_history,
            storage_cmds::clear_history,
            storage_cmds::history_settings,
            storage_cmds::set_history_settings,
            storage_cmds::global_proxy,
            storage_cmds::set_global_proxy,
            storage_cmds::cookie_jar_enabled,
            storage_cmds::set_cookie_jar_enabled,
            storage_cmds::jar_list,
            storage_cmds::jar_value,
            storage_cmds::jar_set_value,
            storage_cmds::jar_delete,
            storage_cmds::jar_clear,
            storage_cmds::export_collection,
            storage_cmds::import_collection_file,
            storage_cmds::import_har_collection,
        ])
        .run(tauri::generate_context!())
        .expect("falha ao iniciar o HTTP Workbench");
}
