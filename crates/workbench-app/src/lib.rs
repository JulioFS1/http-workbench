//! Aplicativo desktop do HTTP Workbench.
//!
//! Os comandos Tauri abaixo apenas desserializam a entrada e delegam a
//! [`api`], que por sua vez usa `workbench-core` e `workbench-executor`. Nenhuma
//! regra de negócio fica aqui ou no frontend.

pub mod api;

use api::{AppDefaults, ErrorView, Executions, FileInfo, PreparedView, ResponseView, UrlParts};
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
    execution_id: String,
    request: HttpRequest,
) -> Result<ResponseView, ErrorView> {
    api::execute(&executor, &executions, &execution_id, &request).await
}

#[tauri::command]
fn cancel_request(executions: tauri::State<'_, Executions>, execution_id: String) -> bool {
    executions.cancel(&execution_id)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Executor::default())
        .manage(Executions::default())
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
        ])
        .run(tauri::generate_context!())
        .expect("falha ao iniciar o HTTP Workbench");
}
