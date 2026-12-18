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
export async function executeRequest(executionId: string, request: HttpRequest): Promise<ExecutionResult> {
  try {
    const response = await invoke<ResponseView>("execute_request", { executionId, request });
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
