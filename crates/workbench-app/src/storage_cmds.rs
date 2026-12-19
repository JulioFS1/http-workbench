//! Comandos Tauri de persistência (coleções, modelos, ambientes, histórico).
//!
//! Cada comando só desempacota os argumentos e delega a `workbench-storage`.
//! Todos rodam fora da thread principal (`async`), pois acessam o disco.

use crate::transfer;
use crate::workspace::{self, Persistence, StorageStatus};
use tauri::State;
use workbench_core::{HttpRequest, ProxyMode};
use workbench_storage::{
    Collection, CollectionTree, Environment, Folder, GlobalProxy, HistoryDetail, HistoryEntry, HistorySettings, ModelSummary,
    NewModel, SaveResult, StoredCookie, SavedModel, Store, StorageErrorView, VariableInput, VariableSet,
};

type R<T> = Result<T, StorageErrorView>;

fn db<'a>(p: &'a State<'_, Persistence>) -> R<&'a Store> {
    p.inner()
        .as_ref()
        .map_err(|e| StorageErrorView { kind: "unavailable".into(), message: e.clone() })
}

#[tauri::command(async)]
pub fn storage_status(p: State<'_, Persistence>) -> StorageStatus {
    workspace::storage_status(&p)
}

// ---- Coleções e pastas -------------------------------------------------------

#[tauri::command(async)]
pub fn collection_tree(p: State<'_, Persistence>) -> R<Vec<CollectionTree>> {
    Ok(db(&p)?.tree()?)
}

#[tauri::command(async)]
pub fn create_collection(p: State<'_, Persistence>, name: String, description: String) -> R<Collection> {
    Ok(db(&p)?.create_collection(&name, &description)?)
}

#[tauri::command(async)]
pub fn rename_collection(p: State<'_, Persistence>, id: String, name: String, description: String) -> R<()> {
    Ok(db(&p)?.rename_collection(&id, &name, &description)?)
}

#[tauri::command(async)]
pub fn delete_collection(p: State<'_, Persistence>, id: String) -> R<()> {
    Ok(db(&p)?.delete_collection(&id)?)
}

#[tauri::command(async)]
pub fn create_folder(
    p: State<'_, Persistence>,
    collection_id: String,
    parent_id: Option<String>,
    name: String,
) -> R<Folder> {
    Ok(db(&p)?.create_folder(&collection_id, parent_id.as_deref(), &name)?)
}

#[tauri::command(async)]
pub fn rename_folder(p: State<'_, Persistence>, id: String, name: String) -> R<()> {
    Ok(db(&p)?.rename_folder(&id, &name)?)
}

#[tauri::command(async)]
pub fn delete_folder(p: State<'_, Persistence>, id: String) -> R<()> {
    Ok(db(&p)?.delete_folder(&id)?)
}

// ---- Modelos -----------------------------------------------------------------

#[tauri::command(async)]
pub fn create_model(p: State<'_, Persistence>, model: NewModel) -> R<SaveResult> {
    Ok(db(&p)?.create_model(&model)?)
}

/// Sobrescreve a requisição de um modelo. Só é chamado pelo "Salvar" explícito.
#[tauri::command(async)]
pub fn update_model(p: State<'_, Persistence>, id: String, request: HttpRequest) -> R<SaveResult> {
    Ok(db(&p)?.update_model_request(&id, &request)?)
}

#[tauri::command(async)]
pub fn rename_model(p: State<'_, Persistence>, id: String, name: String, description: String) -> R<()> {
    Ok(db(&p)?.rename_model(&id, &name, &description)?)
}

#[tauri::command(async)]
pub fn move_model(p: State<'_, Persistence>, id: String, collection_id: String, folder_id: Option<String>) -> R<()> {
    Ok(db(&p)?.move_model(&id, &collection_id, folder_id.as_deref())?)
}

#[tauri::command(async)]
pub fn get_model(p: State<'_, Persistence>, id: String) -> R<SavedModel> {
    Ok(db(&p)?.get_model(&id)?)
}

#[tauri::command(async)]
pub fn duplicate_model(p: State<'_, Persistence>, id: String) -> R<SaveResult> {
    Ok(db(&p)?.duplicate_model(&id)?)
}

#[tauri::command(async)]
pub fn delete_model(p: State<'_, Persistence>, id: String) -> R<()> {
    Ok(db(&p)?.delete_model(&id)?)
}

#[tauri::command(async)]
pub fn search_models(p: State<'_, Persistence>, query: String) -> R<Vec<ModelSummary>> {
    Ok(db(&p)?.search_models(&query)?)
}

// ---- Ambientes e variáveis ---------------------------------------------------

#[tauri::command(async)]
pub fn variable_set(p: State<'_, Persistence>) -> R<VariableSet> {
    Ok(db(&p)?.variable_set()?)
}

#[tauri::command(async)]
pub fn create_environment(p: State<'_, Persistence>, name: String) -> R<Environment> {
    Ok(db(&p)?.create_environment(&name)?)
}

#[tauri::command(async)]
pub fn rename_environment(p: State<'_, Persistence>, id: String, name: String) -> R<()> {
    Ok(db(&p)?.rename_environment(&id, &name)?)
}

#[tauri::command(async)]
pub fn delete_environment(p: State<'_, Persistence>, id: String) -> R<()> {
    Ok(db(&p)?.delete_environment(&id)?)
}

#[tauri::command(async)]
pub fn set_active_environment(p: State<'_, Persistence>, id: Option<String>) -> R<()> {
    Ok(db(&p)?.set_active_environment(id.as_deref())?)
}

/// Grava as variáveis globais (`environment_id` nulo) ou de um ambiente. Retorna
/// os nomes dos segredos que não foram gravados (cofre indisponível).
#[tauri::command(async)]
pub fn save_variables(
    p: State<'_, Persistence>,
    environment_id: Option<String>,
    variables: Vec<VariableInput>,
) -> R<Vec<String>> {
    Ok(db(&p)?.save_variables(environment_id.as_deref(), &variables)?)
}

// ---- Histórico ---------------------------------------------------------------

#[tauri::command(async)]
pub fn list_history(p: State<'_, Persistence>, query: String, limit: u32, offset: u32) -> R<Vec<HistoryEntry>> {
    Ok(db(&p)?.list_history(&query, limit, offset)?)
}

#[tauri::command(async)]
pub fn get_history(p: State<'_, Persistence>, id: String) -> R<HistoryDetail> {
    Ok(db(&p)?.get_history(&id)?)
}

#[tauri::command(async)]
pub fn delete_history(p: State<'_, Persistence>, id: String) -> R<()> {
    Ok(db(&p)?.delete_history(&id)?)
}

#[tauri::command(async)]
pub fn clear_history(p: State<'_, Persistence>) -> R<()> {
    Ok(db(&p)?.clear_history()?)
}

#[tauri::command(async)]
pub fn history_settings(p: State<'_, Persistence>) -> R<HistorySettings> {
    Ok(db(&p)?.history_settings()?)
}

#[tauri::command(async)]
pub fn set_history_settings(p: State<'_, Persistence>, settings: HistorySettings) -> R<()> {
    Ok(db(&p)?.set_history_settings(&settings)?)
}

// ---- Preferências ------------------------------------------------------------

#[tauri::command(async)]
pub fn global_proxy(p: State<'_, Persistence>) -> R<GlobalProxy> {
    Ok(db(&p)?.global_proxy()?)
}

/// Retorna as credenciais que não foram gravadas (cofre indisponível).
#[tauri::command(async)]
pub fn set_global_proxy(p: State<'_, Persistence>, proxy: ProxyMode) -> R<Vec<String>> {
    Ok(db(&p)?.set_global_proxy(&proxy)?)
}

// ---- Pote de cookies -----------------------------------------------------------

#[tauri::command(async)]
pub fn cookie_jar_enabled(p: State<'_, Persistence>) -> R<bool> {
    Ok(db(&p)?.cookie_jar_enabled()?)
}

#[tauri::command(async)]
pub fn set_cookie_jar_enabled(p: State<'_, Persistence>, enabled: bool) -> R<()> {
    Ok(db(&p)?.set_cookie_jar_enabled(enabled)?)
}

/// Cookies guardados do ambiente (`None` = sem ambiente), sem os valores.
#[tauri::command(async)]
pub fn jar_list(p: State<'_, Persistence>, environment_id: Option<String>) -> R<Vec<StoredCookie>> {
    Ok(db(&p)?.jar_list(environment_id.as_deref())?)
}

/// Valor de um cookie, lido do cofre só quando o usuário pede para ver.
#[tauri::command(async)]
pub fn jar_value(p: State<'_, Persistence>, id: String) -> R<String> {
    Ok(db(&p)?.jar_value(&id)?)
}

#[tauri::command(async)]
pub fn jar_set_value(p: State<'_, Persistence>, id: String, value: String) -> R<()> {
    Ok(db(&p)?.jar_set_value(&id, &value)?)
}

#[tauri::command(async)]
pub fn jar_delete(p: State<'_, Persistence>, id: String) -> R<()> {
    Ok(db(&p)?.jar_delete(&id)?)
}

#[tauri::command(async)]
pub fn jar_clear(p: State<'_, Persistence>, environment_id: Option<String>) -> R<usize> {
    Ok(db(&p)?.jar_clear(environment_id.as_deref())?)
}

// ---- Exportar e importar coleções ------------------------------------------------

#[tauri::command(async)]
pub fn export_collection(
    p: State<'_, Persistence>,
    id: String,
    mode: workbench_importer::export::CredentialMode,
) -> R<transfer::CollectionExport> {
    Ok(transfer::export_collection(db(&p)?, &id, mode)?)
}

/// Importa um arquivo de coleção do Workbench como uma nova coleção.
#[tauri::command(async)]
pub fn import_collection_file(p: State<'_, Persistence>, text: String) -> R<transfer::CollectionImport> {
    Ok(transfer::import_collection(db(&p)?, &text)?)
}

/// Importa todas as entradas de um HAR como uma nova coleção.
#[tauri::command(async)]
pub fn import_har_collection(p: State<'_, Persistence>, text: String, name: String) -> R<transfer::CollectionImport> {
    Ok(transfer::import_har_collection(db(&p)?, &text, &name)?)
}
