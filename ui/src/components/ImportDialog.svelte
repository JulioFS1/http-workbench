<!-- Importação: cURL, HAR (uma entrada ou todas como coleção) e coleção exportada pelo
     Workbench. O texto é apenas interpretado (no Rust), nunca executado. -->
<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { wb } from "../lib/state.svelte";
  import * as api from "../lib/api";
  import type { Dialect } from "../lib/bindings/Dialect";
  import type { ImportOutcome } from "../lib/bindings/ImportOutcome";
  import type { ImportKind } from "../lib/bindings/ImportKind";
  import type { HarSummary } from "../lib/bindings/HarSummary";

  let text = $state(wb.importText ?? "");
  let dialect = $state<Dialect>("auto");
  let kind = $state<ImportKind | null>(null);
  let outcome = $state<ImportOutcome | null>(null);
  let har = $state<HarSummary | null>(null);
  let selected = $state<number | null>(null);
  let collectionName = $state("HAR importado");
  let error = $state<string | null>(null);
  let busy = $state(false);
  let summary = $state<{ method: string; url: string; headers: number } | null>(null);

  const DIALECTS: Record<string, string> = { bash: "Bash", powershell: "PowerShell", cmd: "Windows CMD", har: "HAR" };

  function reset() {
    error = null;
    outcome = null;
    summary = null;
    har = null;
    selected = null;
  }

  async function show(o: ImportOutcome) {
    outcome = o;
    const p = await api.prepareRequest(o.request);
    summary = { method: p.method, url: p.url, headers: p.headers.length };
  }

  async function convert() {
    reset();
    try {
      kind = await api.importKind(text);
      if (kind === "har") {
        har = await api.harSummary(text);
        if (har.creator) collectionName = `HAR (${har.creator})`;
        const first = har.entries.find((e) => !e.unsupported);
        if (first) await pick(first.index);
      } else if (kind === "collection") {
        // A confirmação cria a coleção; nada é gravado antes.
      } else {
        await show(await api.importCurl(text, dialect));
      }
    } catch (e) {
      error = api.errorText(e);
    }
  }

  async function pick(index: number) {
    selected = index;
    outcome = null;
    summary = null;
    error = null;
    try {
      await show(await api.importHarEntry(text, index));
    } catch (e) {
      error = api.errorText(e);
    }
  }

  async function openFile() {
    const path = await open({
      multiple: false,
      filters: [
        { name: "HAR, coleção ou cURL", extensions: ["har", "json", "txt", "sh", "ps1", "bat", "cmd"] },
      ],
    });
    if (typeof path !== "string") return;
    try {
      text = await api.readImportFile(path);
      await convert();
    } catch (e) {
      error = api.errorText(e);
    }
  }

  async function asCollection(run: () => Promise<import("../lib/bindings/CollectionImport").CollectionImport>) {
    busy = true;
    error = null;
    try {
      const r = await run();
      await wb.refreshWorkspace();
      wb.sidebar = "collections";
      wb.notices = [`Coleção "${r.name}" criada com ${r.models} modelo(s).`, ...r.notes];
      close();
    } catch (e) {
      error = api.errorText(e);
    } finally {
      busy = false;
    }
  }

  // Converte ao abrir com texto já colado.
  $effect(() => {
    if (wb.importText) convert();
  });

  function close() {
    wb.importText = null;
  }
</script>

<div class="modal-backdrop" role="presentation" onclick={close}></div>
<div class="modal" role="dialog" aria-modal="true" aria-label="Importar">
  <header>
    <h3>Importar</h3>
    <button class="icon" type="button" onclick={close} title="Fechar">✕</button>
  </header>
  <p class="hint">
    Cole um comando cURL, um HAR ou uma coleção exportada pelo Workbench, ou abra um arquivo. O conteúdo é apenas
    interpretado, nunca executado; a requisição vai para o construtor para você revisar antes de enviar.
  </p>
  <textarea
    class="editor mono"
    bind:value={text}
    oninput={() => (kind = null)}
    placeholder="curl 'https://api.exemplo.com/v1' -H 'Accept: application/json'"
    spellcheck="false"
  ></textarea>
  <div class="toolbar">
    <button type="button" onclick={openFile}>Abrir arquivo…</button>
    <label class="inline">Sintaxe do cURL
      <select bind:value={dialect}>
        <option value="auto">Detectar automaticamente</option>
        <option value="bash">Bash / macOS / Linux</option>
        <option value="power_shell">PowerShell</option>
        <option value="cmd">Windows CMD</option>
      </select>
    </label>
    <button type="button" onclick={convert} disabled={!text.trim()}>Converter</button>
  </div>

  {#if error}<p class="err">{error}</p>{/if}

  {#if kind === "collection"}
    <div class="import-result">
      <p>Coleção exportada pelo HTTP Workbench. Ela será criada como uma nova coleção; credenciais no arquivo vão para o cofre.</p>
    </div>
    <div class="toolbar end">
      <button type="button" onclick={close}>Cancelar</button>
      <button type="button" class="primary" disabled={busy || !wb.persistent} onclick={() => asCollection(() => api.importCollectionFile(text))}>Importar coleção</button>
    </div>
  {/if}

  {#if har}
    <div class="har-list">
      <p class="muted">{har.entries.length} entrada(s){har.creator ? ` · gerado por ${har.creator}` : ""}. Escolha uma para abrir no construtor.</p>
      <ul>
        {#each har.entries as e (e.index)}
          <li>
            <button type="button" class:active={selected === e.index} disabled={!!e.unsupported} title={e.unsupported ?? e.url} onclick={() => pick(e.index)}>
              <span class="method">{e.method}</span>
              <span class="mono url">{e.url}</span>
              <span class="muted">{e.unsupported ? "não importável" : (e.status ?? "sem resposta")}</span>
            </button>
          </li>
        {/each}
      </ul>
    </div>
  {/if}

  {#if outcome && summary}
    <div class="import-result">
      <p><strong>{summary.method}</strong> <code>{summary.url}</code></p>
      <p class="muted">Formato: {DIALECTS[outcome.dialect] ?? outcome.dialect} · {summary.headers} header(s) serão enviados · Body: {outcome.request.body.type}</p>
      {#if outcome.issues.length}
        <ul class="issues">
          {#each outcome.issues as i, n (n)}
            <li class={i.severity === "warning" ? "warning" : "info"}><span class="tag">{i.severity === "warning" ? "Aviso" : "Info"}</span>{#if i.option}<code>{i.option}</code> {/if}{i.message}</li>
          {/each}
        </ul>
      {:else}
        <p class="muted">Todas as opções foram convertidas.</p>
      {/if}
    </div>
  {/if}

  {#if outcome || har}
    <div class="toolbar end">
      {#if har && wb.persistent}
        <label class="inline">Nome <input bind:value={collectionName} /></label>
        <button type="button" disabled={busy || !collectionName.trim()} onclick={() => asCollection(() => api.importHarCollection(text, collectionName))}>Importar todas como coleção</button>
      {/if}
      <button type="button" onclick={close}>Cancelar</button>
      <button type="button" class="primary" disabled={!outcome} onclick={() => outcome && wb.loadImported(outcome.request, outcome.issues)}>Carregar no construtor</button>
    </div>
  {/if}
</div>

<style>
  .har-list ul { list-style: none; margin: 0; padding: 0; max-height: 180px; overflow: auto; border: 1px solid var(--border); border-radius: 6px; }
  .har-list li button { display: flex; gap: 10px; width: 100%; text-align: left; border: 0; border-radius: 0; background: transparent; padding: 4px 8px; align-items: baseline; }
  .har-list li button.active { background: var(--panel-2); }
  .har-list li button:disabled { opacity: 0.5; }
  .method { font-weight: 600; min-width: 56px; font-size: 12px; }
  .url { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 12px; }
</style>
