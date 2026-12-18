// Estado da interface. A requisição é exatamente um `HttpRequest` do core, sem
// modelo paralelo no frontend.
import type { HttpRequest } from "./bindings/HttpRequest";
import type { ImportIssue } from "./bindings/ImportIssue";
import type { PreparedView } from "./bindings/PreparedView";
import type { ValidationReport } from "./bindings/ValidationReport";
import * as api from "./api";
import { newExecutionId } from "./format";

class Workbench {
  request = $state<HttpRequest | null>(null);
  /** Texto da barra de URL (URL + query), mantido em sincronia com `request.query`. */
  urlText = $state("");
  urlFragment = $state<string | null>(null);
  methods = $state<string[]>([]);
  commonHeaders = $state<string[]>([]);
  report = $state<ValidationReport>({ issues: [] });
  prepared = $state<PreparedView | null>(null);
  running = $state(false);
  executionId = $state<string | null>(null);
  result = $state<api.ExecutionResult | null>(null);
  startedAt = $state<number | null>(null);
  /** Diálogo de importação aberto, com o texto inicial. */
  importText = $state<string | null>(null);
  /** Avisos da última importação, exibidos no construtor até serem dispensados. */
  importIssues = $state<ImportIssue[]>([]);

  async init() {
    const d = await api.appDefaults();
    this.methods = d.methods;
    this.commonHeaders = d.common_headers;
    this.request = d.request;
    this.urlText = "";
  }

  /** Carrega uma requisição importada no construtor. Nunca executa. */
  async loadImported(request: HttpRequest, issues: ImportIssue[]) {
    this.request = request;
    this.urlFragment = null;
    this.result = null;
    this.importIssues = issues;
    this.importText = null;
    this.urlText = await api.joinUrl(request.url, request.query);
  }

  /** O usuário digitou na barra de URL: separa base e parâmetros (no Rust). */
  async setUrlText(text: string) {
    this.urlText = text;
    if (!this.request) return;
    const parts = await api.splitUrl(text);
    if (this.urlText !== text || !this.request) return; // digitação mais recente venceu
    this.request.url = parts.base;
    this.request.query = parts.query;
    this.urlFragment = parts.fragment;
  }

  /** Parâmetros editados na aba Params: remonta a barra de URL (no Rust). */
  async syncUrlFromParams() {
    if (!this.request) return;
    const text = await api.joinUrl(this.request.url, this.request.query);
    this.urlText = this.urlFragment != null ? `${text}#${this.urlFragment}` : text;
  }

  async refreshAnalysis() {
    if (!this.request) return;
    const snapshot = $state.snapshot(this.request) as HttpRequest;
    const [report, prepared] = await Promise.all([api.validateRequest(snapshot), api.prepareRequest(snapshot)]);
    this.report = report;
    this.prepared = prepared;
  }

  get hasErrors() {
    return this.report.issues.some((i) => i.severity === "error");
  }

  async send() {
    if (!this.request || this.running) return;
    const id = newExecutionId();
    this.executionId = id;
    this.running = true;
    this.startedAt = performance.now();
    // A execução usa uma cópia: editar a requisição durante o envio não a afeta.
    const snapshot = $state.snapshot(this.request) as HttpRequest;
    const result = await api.executeRequest(id, snapshot);
    if (this.executionId === id) {
      this.result = result;
      this.running = false;
      this.executionId = null;
    }
  }

  async cancel() {
    if (this.executionId) await api.cancelRequest(this.executionId);
  }
}

export const wb = new Workbench();
