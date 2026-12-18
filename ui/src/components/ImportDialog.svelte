<!-- Importação de cURL: converte, mostra os avisos e só então carrega no construtor. -->
<script lang="ts">
  import { wb } from "../lib/state.svelte";
  import { importCurl, prepareRequest } from "../lib/api";
  import type { Dialect } from "../lib/bindings/Dialect";
  import type { ImportOutcome } from "../lib/bindings/ImportOutcome";

  let text = $state(wb.importText ?? "");
  let dialect = $state<Dialect>("auto");
  let outcome = $state<ImportOutcome | null>(null);
  let error = $state<string | null>(null);
  let summary = $state<{ method: string; url: string; headers: number } | null>(null);

  const DIALECTS: Record<string, string> = { bash: "Bash", powershell: "PowerShell", cmd: "Windows CMD" };

  async function convert() {
    error = null;
    outcome = null;
    summary = null;
    try {
      const o = await importCurl(text, dialect);
      outcome = o;
      const p = await prepareRequest(o.request);
      summary = { method: p.method, url: p.url, headers: p.headers.length };
    } catch (e) {
      error = e && typeof e === "object" && "message" in e ? String((e as { message: string }).message) : String(e);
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
<div class="modal" role="dialog" aria-modal="true" aria-label="Importar cURL">
  <header>
    <h3>Importar cURL</h3>
    <button class="icon" type="button" onclick={close} title="Fechar">✕</button>
  </header>
  <p class="hint">O comando é apenas interpretado, nunca executado. A requisição vai para o construtor para você revisar antes de enviar.</p>
  <textarea class="editor mono" bind:value={text} placeholder="curl 'https://api.exemplo.com/v1' -H 'Accept: application/json'" spellcheck="false"></textarea>
  <div class="toolbar">
    <label class="inline">Sintaxe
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
  {#if outcome && summary}
    <div class="import-result">
      <p><strong>{summary.method}</strong> <code>{summary.url}</code></p>
      <p class="muted">Sintaxe: {DIALECTS[outcome.dialect] ?? outcome.dialect} · {summary.headers} header(s) serão enviados · Body: {outcome.request.body.type}</p>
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
    <div class="toolbar end">
      <button type="button" onclick={close}>Cancelar</button>
      <button type="button" class="primary" onclick={() => outcome && wb.loadImported(outcome.request, outcome.issues)}>Carregar no construtor</button>
    </div>
  {/if}
</div>
