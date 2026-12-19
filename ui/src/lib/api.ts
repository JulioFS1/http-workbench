// Adaptadores tipados para os comandos Tauri. Toda regra de negócio está no Rust;
// este módulo apenas chama os comandos com os tipos gerados por ts-rs.
import { invoke } from "@tauri-apps/api/core";
import type { AppDefaults } from "./bindings/AppDefaults";
import type { ErrorView } from "./bindings/ErrorView";
import type { FileInfo } from "./bindings/FileInfo";
import type { Dialect } from "./bindings/Dialect";
import type { HttpRequest } from "./bindings/HttpRequest";
import type { ImportOutcome } from "./bindings/ImportOutcome";
import type { PreparedView } from "./bindings/PreparedView";
import type { PreviewOptions } from "./bindings/PreviewOptions";
import type { PreviewTicket } from "./bindings/PreviewTicket";
import type { QueryParam } from "./bindings/QueryParam";
import type { ResponseView } from "./bindings/ResponseView";
import type { UrlParts } from "./bindings/UrlParts";
import type { ValidationReport } from "./bindings/ValidationReport";
import type { Analysis } from "./bindings/Analysis";
import type { Collection } from "./bindings/Collection";
import type { CollectionTree } from "./bindings/CollectionTree";
import type { Environment } from "./bindings/Environment";
import type { ExecContext } from "./bindings/ExecContext";
import type { Folder } from "./bindings/Folder";
import type { OAuthTokens } from "./bindings/OAuthTokens";
import type { TokenAction } from "./bindings/TokenAction";
import type { GlobalProxy } from "./bindings/GlobalProxy";
import type { StoredCookie } from "./bindings/StoredCookie";
import type { ImportKind } from "./bindings/ImportKind";
import type { ConnectionDiagnosis } from "./bindings/ConnectionDiagnosis";
import type { HarSummary } from "./bindings/HarSummary";
import type { ExportFormat } from "./bindings/ExportFormat";
import type { CredentialMode } from "./bindings/CredentialMode";
import type { ExportOutcome } from "./bindings/ExportOutcome";
import type { CollectionExport } from "./bindings/CollectionExport";
import type { CollectionImport } from "./bindings/CollectionImport";
import type { ProxyMode } from "./bindings/ProxyMode";
import type { HistoryDetail } from "./bindings/HistoryDetail";
import type { HistoryEntry } from "./bindings/HistoryEntry";
import type { HistorySettings } from "./bindings/HistorySettings";
import type { ModelSummary } from "./bindings/ModelSummary";
import type { NewModel } from "./bindings/NewModel";
import type { SaveResult } from "./bindings/SaveResult";
import type { SavedModel } from "./bindings/SavedModel";
import type { StorageStatus } from "./bindings/StorageStatus";
import type { VariableInput } from "./bindings/VariableInput";
import type { VariableSet } from "./bindings/VariableSet";

export const appDefaults = () => invoke<AppDefaults>("app_defaults");
export const splitUrl = (full: string) => invoke<UrlParts>("split_url", { full });
export const joinUrl = (base: string, query: QueryParam[]) => invoke<string>("join_url", { base, query });
export const validateRequest = (request: HttpRequest) => invoke<ValidationReport>("validate_request", { request });
export const prepareRequest = (request: HttpRequest) => invoke<PreparedView>("prepare_request", { request });
export const formatBody = (kind: "json" | "xml", content: string) => invoke<string>("format_body", { kind, content });
export const fileInfo = (path: string) => invoke<FileInfo>("file_info", { path });
export const importCurl = (text: string, dialect: Dialect) => invoke<ImportOutcome>("import_curl", { text, dialect });
export const looksLikeCurl = (text: string) => invoke<boolean>("looks_like_curl", { text });
export const cancelRequest = (executionId: string) => invoke<boolean>("cancel_request", { executionId });

export type ExecutionResult = { ok: true; response: ResponseView } | { ok: false; error: ErrorView };

/** Executa a requisição. Erros de transporte voltam como `ErrorView`, nunca como status HTTP. */
export async function executeRequest(
  executionId: string,
  request: HttpRequest,
  context: ExecContext,
): Promise<ExecutionResult> {
  try {
    const response = await invoke<ResponseView>("execute_request", { executionId, request, context });
    return { ok: true, response };
  } catch (e) {
    return { ok: false, error: asExecutionError(e) };
  }
}

/** Normaliza rejeições do IPC (ex.: falha de desserialização vem como texto). */
export function asExecutionError(e: unknown): ErrorView {
  if (e && typeof e === "object" && "kind" in e && "title" in e) return e as ErrorView;
  return {
    title: "Erro interno da aplicação",
    phase_label: "preparação",
    kind: "internal",
    phase: "prepare",
    message: "Falha na comunicação entre a interface e o motor.",
    details: [String(e)],
    attempts: 0,
  };
}

/** Grava o corpo completo de uma resposta recente; retorna os bytes gravados. */
export const saveResponseBody = (executionId: string, path: string) =>
  invoke<number>("save_response_body", { executionId, path });

/** Cria uma pré-visualização isolada (iframe com sandbox) de uma resposta HTML. */
export const createPreview = (executionId: string, options: PreviewOptions) =>
  invoke<PreviewTicket>("create_preview", { executionId, options });

/** Abre a pré-visualização numa janela própria, sem acesso aos comandos do app. */
export const openPreviewWindow = (executionId: string, options: PreviewOptions) =>
  invoke<void>("open_preview_window", { executionId, options });

/** Bytes de uma resposta PDF (binário, sem base64). */
export const pdfBytes = (executionId: string) => invoke<ArrayBuffer>("pdf_bytes", { executionId });

/** Validação + prévia com as variáveis do ambiente resolvidas (segredos mascarados). */
export const analyzeRequest = (request: HttpRequest, environmentId: string | null) =>
  invoke<Analysis>("analyze_request", { request, environmentId });

// ---- Persistência -------------------------------------------------------------
// Os erros chegam como `StorageErrorView` ({ kind, message }).

/** Texto de um erro de persistência (ou de qualquer rejeição do IPC). */
export function errorText(e: unknown): string {
  if (e && typeof e === "object" && "message" in e) return String((e as { message: unknown }).message);
  return String(e);
}

export const storageStatus = () => invoke<StorageStatus>("storage_status");
export const collectionTree = () => invoke<CollectionTree[]>("collection_tree");
export const createCollection = (name: string, description = "") =>
  invoke<Collection>("create_collection", { name, description });
export const renameCollection = (id: string, name: string, description: string) =>
  invoke<void>("rename_collection", { id, name, description });
export const deleteCollection = (id: string) => invoke<void>("delete_collection", { id });
export const createFolder = (collectionId: string, parentId: string | null, name: string) =>
  invoke<Folder>("create_folder", { collectionId, parentId, name });
export const renameFolder = (id: string, name: string) => invoke<void>("rename_folder", { id, name });
export const deleteFolder = (id: string) => invoke<void>("delete_folder", { id });

export const createModel = (model: NewModel) => invoke<SaveResult>("create_model", { model });
export const updateModel = (id: string, request: HttpRequest) => invoke<SaveResult>("update_model", { id, request });
export const renameModel = (id: string, name: string, description: string) =>
  invoke<void>("rename_model", { id, name, description });
export const moveModel = (id: string, collectionId: string, folderId: string | null) =>
  invoke<void>("move_model", { id, collectionId, folderId });
export const getModel = (id: string) => invoke<SavedModel>("get_model", { id });
export const duplicateModel = (id: string) => invoke<SaveResult>("duplicate_model", { id });
export const deleteModel = (id: string) => invoke<void>("delete_model", { id });
export const searchModels = (query: string) => invoke<ModelSummary[]>("search_models", { query });

export const variableSet = () => invoke<VariableSet>("variable_set");
export const createEnvironment = (name: string) => invoke<Environment>("create_environment", { name });
export const renameEnvironment = (id: string, name: string) => invoke<void>("rename_environment", { id, name });
export const deleteEnvironment = (id: string) => invoke<void>("delete_environment", { id });
export const setActiveEnvironment = (id: string | null) => invoke<void>("set_active_environment", { id });
/** Retorna os nomes dos segredos que não puderam ir para o cofre. */
export const saveVariables = (environmentId: string | null, variables: VariableInput[]) =>
  invoke<string[]>("save_variables", { environmentId, variables });

export const listHistory = (query: string, limit: number, offset: number) =>
  invoke<HistoryEntry[]>("list_history", { query, limit, offset });
export const getHistory = (id: string) => invoke<HistoryDetail>("get_history", { id });
export const deleteHistory = (id: string) => invoke<void>("delete_history", { id });
export const clearHistory = () => invoke<void>("clear_history");
export const historySettings = () => invoke<HistorySettings>("history_settings");
export const setHistorySettings = (settings: HistorySettings) => invoke<void>("set_history_settings", { settings });

export const globalProxy = () => invoke<GlobalProxy>("global_proxy");
/** Retorna as credenciais que não puderam ir para o cofre. */
export const setGlobalProxy = (proxy: ProxyMode) => invoke<string[]>("set_global_proxy", { proxy });

// Pote de cookies persistente (por ambiente; `null` = sem ambiente).
export const cookieJarEnabled = () => invoke<boolean>("cookie_jar_enabled");
export const setCookieJarEnabled = (enabled: boolean) => invoke<void>("set_cookie_jar_enabled", { enabled });
export const jarList = (environmentId: string | null) => invoke<StoredCookie[]>("jar_list", { environmentId });
/** Lê o valor do cofre: chame só quando o usuário pedir para ver. */
export const jarValue = (id: string) => invoke<string>("jar_value", { id });
export const jarSetValue = (id: string, value: string) => invoke<void>("jar_set_value", { id, value });
export const jarDelete = (id: string) => invoke<void>("jar_delete", { id });
export const jarClear = (environmentId: string | null) => invoke<number>("jar_clear", { environmentId });

/** Obtém/renova o token OAuth 2.0. No Authorization Code abre o navegador do sistema;
 *  cancela com `cancelRequest(executionId)`. Erros chegam como `ErrorView`. */
export const oauthToken = (executionId: string, request: HttpRequest, environmentId: string | null, action: TokenAction) =>
  invoke<OAuthTokens>("oauth_token", { request, call: { execution_id: executionId, environment_id: environmentId, action } });

// Importar e exportar (HAR, coleções, cURL).
export const importKind = (text: string) => invoke<ImportKind>("import_kind", { text });
export const harSummary = (text: string) => invoke<HarSummary>("har_summary", { text });
export const importHarEntry = (text: string, index: number) => invoke<ImportOutcome>("import_har_entry", { text, index });
export const importHarCollection = (text: string, name: string) => invoke<CollectionImport>("import_har_collection", { text, name });
export const importCollectionFile = (text: string) => invoke<CollectionImport>("import_collection_file", { text });
export const exportRequest = (request: HttpRequest, format: ExportFormat, mode: CredentialMode) =>
  invoke<ExportOutcome>("export_request", { request, format, mode });
export const exportCollection = (id: string, mode: CredentialMode) => invoke<CollectionExport>("export_collection", { id, mode });
/** Grava no caminho escolhido no diálogo de salvar (só extensões de exportação). */
export const saveTextFile = (path: string, text: string) => invoke<void>("save_text_file", { path, text });
/** Lê o arquivo escolhido no diálogo de abrir. */
export const readImportFile = (path: string) => invoke<string>("read_import_file", { path });

/** Diagnóstico de conexão (DNS, TCP, TLS); cancela com `cancelRequest(executionId)`. */
export const diagnoseConnection = (executionId: string, request: HttpRequest, environmentId: string | null) =>
  invoke<ConnectionDiagnosis>("diagnose_connection", { executionId, request, environmentId });
