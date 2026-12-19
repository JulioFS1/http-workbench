// Estado da interface. A requisição é exatamente um `HttpRequest` do core, sem
// modelo paralelo no frontend.
import type { HttpRequest } from "./bindings/HttpRequest";
import type { ImportIssue } from "./bindings/ImportIssue";
import type { PreparedView } from "./bindings/PreparedView";
import type { ValidationReport } from "./bindings/ValidationReport";
import type { CollectionTree } from "./bindings/CollectionTree";
import type { ModelSummary } from "./bindings/ModelSummary";
import type { StorageStatus } from "./bindings/StorageStatus";
import type { VariableSet } from "./bindings/VariableSet";
import * as api from "./api";
import { newExecutionId } from "./format";
import { locations, locationValue, parseLocation, stableKey } from "./workspace";

export interface DialogField {
  key: string;
  label: string;
  kind: "text" | "textarea" | "select";
  value: string;
  options?: { value: string; label: string }[];
  placeholder?: string;
  /** Exibe o campo só quando a condição vale para os valores atuais. */
  showIf?: (values: Record<string, string>) => boolean;
}

/** Diálogo genérico de formulário/confirmação. `run` falhando mantém o diálogo aberto com o erro. */
export interface DialogSpec {
  title: string;
  message?: string;
  fields: DialogField[];
  confirm: string;
  danger?: boolean;
  run: (values: Record<string, string>) => Promise<void>;
}

export type SidebarTab = "collections" | "history" | "environments";

const NEW_COLLECTION = "__new";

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

  // ---- Persistência (Etapa 6) ----
  storage = $state<StorageStatus | null>(null);
  tree = $state<CollectionTree[]>([]);
  vars = $state<VariableSet | null>(null);
  activeEnv = $state<string | null>(null);
  /** Modelo carregado no construtor e a chave da versão salva (para indicar alterações). */
  loaded = $state<{ summary: ModelSummary; key: string } | null>(null);
  /** Variáveis `{{nome}}` usadas pela requisição atual. */
  usedVariables = $state<string[]>([]);
  /** Avisos de persistência (credenciais não gravadas, corpo ausente no histórico...). */
  notices = $state<string[]>([]);
  /** Incrementado a cada execução, para o histórico e o pote de cookies recarregarem. */
  historyVersion = $state(0);
  dialog = $state<DialogSpec | null>(null);
  sidebar = $state<SidebarTab>("collections");
  preferencesOpen = $state(false);
  /** Diálogo de diagnóstico de conexão aberto. */
  diagnosing = $state(false);
  /** Diálogo de exportação aberto: a requisição do construtor ou uma coleção. */
  exporting = $state<{ kind: "request" } | { kind: "collection"; id: string; name: string } | null>(null);
  /** Obtenção de token OAuth em andamento (id para cancelar) e último erro. */
  oauthRunning = $state<string | null>(null);
  oauthError = $state<import("./bindings/ErrorView").ErrorView | null>(null);
  private blank: HttpRequest | null = null;

  /** Há edições no construtor que não estão no modelo salvo. */
  dirty = $derived(!!this.loaded && !!this.request && stableKey(this.request) !== this.loaded.key);

  get persistent() {
    return this.storage?.available === true;
  }

  async init() {
    const d = await api.appDefaults();
    this.methods = d.methods;
    this.commonHeaders = d.common_headers;
    this.blank = d.request;
    this.request = structuredClone(d.request);
    this.urlText = "";
    this.storage = await api.storageStatus();
    if (this.persistent) await this.refreshWorkspace();
  }

  async refreshWorkspace() {
    if (!this.persistent) return;
    const [tree, vars] = await Promise.all([api.collectionTree(), api.variableSet()]);
    this.tree = tree;
    this.vars = vars;
    this.activeEnv = vars.active_environment;
  }

  /** Coloca uma requisição no construtor (nova, importada, de um modelo ou do histórico). */
  private async apply(request: HttpRequest, loaded: Workbench["loaded"], notices: string[] = []) {
    this.request = request;
    this.loaded = loaded;
    this.urlFragment = null;
    this.result = null;
    this.importIssues = [];
    this.notices = notices;
    this.urlText = await api.joinUrl(request.url, request.query);
  }

  /** Pede confirmação antes de descartar alterações não salvas. */
  private guard(action: () => Promise<void>) {
    if (!this.dirty) return action();
    this.dialog = {
      title: "Descartar alterações?",
      message: `As alterações em "${this.loaded?.summary.name}" ainda não foram salvas e serão perdidas.`,
      fields: [],
      confirm: "Descartar",
      danger: true,
      run: action,
    };
    return Promise.resolve();
  }

  newRequest() {
    return this.guard(async () => {
      if (this.blank) await this.apply(structuredClone(this.blank), null);
    });
  }

  /** Carrega uma requisição importada no construtor. Nunca executa. */
  async loadImported(request: HttpRequest, issues: ImportIssue[]) {
    this.importText = null;
    await this.guard(async () => {
      await this.apply(request, null);
      this.importIssues = issues;
    });
  }

  /** Abre um modelo salvo. Editar depois disso não altera o modelo até "Salvar". */
  openModel(id: string) {
    return this.guard(async () => {
      const m = await api.getModel(id);
      const notices = m.unreadable_secrets.length
        ? [`Credenciais que não puderam ser lidas do cofre e ficaram vazias: ${m.unreadable_secrets.join(", ")}.`]
        : [];
      await this.apply(m.request, { summary: m.summary, key: stableKey(m.request) }, notices);
    });
  }

  /** Reabre uma execução do histórico como requisição nova (não salva). */
  openHistory(id: string) {
    return this.guard(async () => {
      const h = await api.getHistory(id);
      const notices: string[] = [];
      if (!h.request_body_stored) notices.push("O corpo desta requisição não foi guardado no histórico (configuração de privacidade).");
      if (h.unreadable_secrets.length)
        notices.push(`Credenciais que não puderam ser lidas do cofre e ficaram vazias: ${h.unreadable_secrets.join(", ")}.`);
      await this.apply(h.request, null, notices);
    });
  }

  /** Atualiza o modelo carregado ou, se não houver, abre "Salvar como". */
  async save() {
    if (!this.request || !this.persistent) return;
    if (!this.loaded) return this.saveAs();
    const res = await api.updateModel(this.loaded.summary.id, $state.snapshot(this.request) as HttpRequest);
    await this.afterSave(res.id, res.dropped_secrets);
  }

  saveAs() {
    if (!this.request || !this.persistent) return;
    const locs = locations(this.tree);
    const current = this.loaded?.summary;
    const options = [...locs.map((l) => ({ value: locationValue(l), label: l.label })), { value: NEW_COLLECTION, label: "+ Nova coleção…" }];
    const initial = current ? locationValue(current) : (options[0]?.value ?? NEW_COLLECTION);
    const request = $state.snapshot(this.request) as HttpRequest;
    this.dialog = {
      title: "Salvar como modelo",
      message: "Credenciais são gravadas no cofre cifrado; o modelo guarda só uma referência a elas.",
      fields: [
        { key: "name", label: "Nome", kind: "text", value: current ? `${current.name} (cópia)` : "", placeholder: "Listar pedidos" },
        { key: "description", label: "Descrição", kind: "textarea", value: current?.description ?? "" },
        { key: "location", label: "Coleção / pasta", kind: "select", value: initial, options },
        { key: "collection", label: "Nome da nova coleção", kind: "text", value: "", showIf: (v) => v.location === NEW_COLLECTION },
      ],
      confirm: "Salvar",
      run: async (v) => {
        let loc = parseLocation(v.location ?? "");
        if (v.location === NEW_COLLECTION) {
          const c = await api.createCollection(v.collection ?? "");
          loc = { collection_id: c.id, folder_id: null };
        }
        const res = await api.createModel({
          collection_id: loc.collection_id,
          folder_id: loc.folder_id,
          name: v.name ?? "",
          description: v.description ?? "",
          request,
        });
        await this.afterSave(res.id, res.dropped_secrets);
      },
    };
  }

  private async afterSave(id: string, dropped: string[]) {
    const m = await api.getModel(id);
    // A chave vem do que foi de fato gravado: credenciais não gravadas mantêm o indicador de alteração.
    this.loaded = { summary: m.summary, key: stableKey(m.request) };
    this.notices = dropped.length
      ? [`O cofre está indisponível; estas credenciais não foram salvas no modelo: ${dropped.join(", ")}.`]
      : [];
    await this.refreshWorkspace();
  }

  /** Após renomear/mover/excluir no painel: mantém o modelo carregado coerente. */
  async afterTreeChange() {
    await this.refreshWorkspace();
    if (!this.loaded) return;
    const id = this.loaded.summary.id;
    const summary = this.tree.flatMap((t) => t.models).find((m) => m.id === id);
    if (summary) this.loaded = { ...this.loaded, summary };
    else this.loaded = null; // excluído: a requisição continua no construtor, sem modelo
  }

  async setEnvironment(id: string | null) {
    this.activeEnv = id;
    if (this.persistent) await api.setActiveEnvironment(id);
    await this.refreshAnalysis();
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
    const a = await api.analyzeRequest(snapshot, this.activeEnv);
    this.report = a.report;
    this.prepared = a.prepared;
    this.usedVariables = a.variables;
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
    const context = { model_id: this.loaded?.summary.id ?? null, environment_id: this.activeEnv };
    const result = await api.executeRequest(id, snapshot, context);
    this.historyVersion++;
    if (this.executionId === id) {
      this.result = result;
      this.running = false;
      this.executionId = null;
    }
  }

  /** "Obter token" / "Renovar token" da aba Auth. Grava o resultado na requisição
   *  (o modelo salvo só muda ao salvar). */
  async oauthToken(action: "obtain" | "refresh") {
    if (!this.request || this.oauthRunning) return;
    const id = newExecutionId();
    this.oauthRunning = id;
    this.oauthError = null;
    try {
      const t = await api.oauthToken(id, $state.snapshot(this.request) as HttpRequest, this.activeEnv, action);
      const auth = this.request.auth;
      if (auth.type === "oauth2") {
        auth.access_token = t.access_token;
        if (t.refresh_token) auth.refresh_token = t.refresh_token;
        auth.expires_at = t.expires_at;
      }
      if (t.notes.length) this.notices = [...this.notices, ...t.notes];
    } catch (e) {
      this.oauthError = api.asExecutionError(e);
    } finally {
      this.oauthRunning = null;
    }
  }

  async cancelOAuth() {
    if (this.oauthRunning) await api.cancelRequest(this.oauthRunning);
  }

  async cancel() {
    if (this.executionId) await api.cancelRequest(this.executionId);
  }
}

export const wb = new Workbench();
