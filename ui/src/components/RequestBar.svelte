<script lang="ts">
  import { wb } from "../lib/state.svelte";
  import { errorText, looksLikeCurl } from "../lib/api";

  /** Colar um comando cURL na barra de URL abre a importação em vez de virar URL. */
  async function onPaste(e: ClipboardEvent) {
    const text = e.clipboardData?.getData("text") ?? "";
    if (!/^\s*&?\s*curl/i.test(text)) return;
    e.preventDefault();
    if (await looksLikeCurl(text)) wb.importText = text;
    else wb.setUrlText(text);
  }
  const req = $derived(wb.request!);
  const isStandard = $derived(wb.methods.includes(req.method));
  let customMode = $state(false);

  function chooseMethod(value: string) {
    if (value === "__custom") {
      customMode = true;
      req.method = "";
    } else {
      customMode = false;
      req.method = value;
    }
  }
</script>

<div class="model-line">
  {#if wb.loaded}
    <span class="model-name" title={wb.loaded.summary.description}>{wb.loaded.summary.name}</span>
    {#if wb.dirty}<span class="dirty" title="O modelo salvo não muda até você salvar">● alterações não salvas</span>{/if}
  {:else}
    <span class="muted">Requisição não salva</span>
  {/if}
  <span class="spacer"></span>
  {#if wb.persistent}
    <label class="inline env">Ambiente
      <select value={wb.activeEnv ?? ""} onchange={(e) => wb.setEnvironment(e.currentTarget.value || null)} aria-label="Ambiente ativo">
        <option value="">Nenhum (só globais)</option>
        {#each wb.vars?.environments ?? [] as env (env.id)}<option value={env.id}>{env.name}</option>{/each}
      </select>
    </label>
  {/if}
  <button type="button" onclick={() => wb.newRequest()} title="Nova requisição em branco">Nova</button>
  {#if wb.persistent}
    <button type="button" onclick={() => wb.save().catch((e) => (wb.notices = [errorText(e)]))} disabled={!!wb.loaded && !wb.dirty} title="Salvar (Ctrl+S)">Salvar</button>
    <button type="button" onclick={() => wb.saveAs()} title="Salvar como novo modelo">Salvar como…</button>
  {/if}
  <button type="button" onclick={() => (wb.diagnosing = true)} title="Medir DNS, TCP e TLS e ver a cadeia de certificados, sem enviar a requisição">Diagnosticar</button>
  <button type="button" onclick={() => (wb.exporting = { kind: "request" })} title="Exportar como cURL ou HAR">Exportar…</button>
</div>
<form class="request-bar" onsubmit={(e) => { e.preventDefault(); wb.send(); }}>
  <select class="method" value={customMode || !isStandard ? "__custom" : req.method} onchange={(e) => chooseMethod(e.currentTarget.value)} aria-label="Método">
    {#each wb.methods as m (m)}<option value={m}>{m}</option>{/each}
    <option value="__custom">Personalizado…</option>
  </select>
  {#if customMode || !isStandard}
    <input class="method-custom mono" bind:value={req.method} placeholder="PURGE" aria-label="Método personalizado" spellcheck="false" />
  {/if}
  <input
    class="url mono"
    value={wb.urlText}
    oninput={(e) => wb.setUrlText(e.currentTarget.value)}
    onpaste={onPaste}
    placeholder="https://api.exemplo.com/v1/recurso?param=valor"
    aria-label="URL"
    spellcheck="false"
  />
  <button type="button" onclick={() => (wb.importText = "")} title="Importar cURL, HAR ou coleção">Importar</button>
  {#if wb.running}
    <button type="button" class="danger" onclick={() => wb.cancel()}>Cancelar</button>
  {:else}
    <button type="submit" class="primary" disabled={wb.hasErrors} title={wb.hasErrors ? "Corrija os erros antes de enviar" : "Enviar (Ctrl+Enter)"}>Send</button>
  {/if}
</form>
{#if wb.urlFragment !== null}
  <p class="warn-inline">O fragmento <code>#{wb.urlFragment}</code> não é enviado ao servidor.</p>
{/if}
{#if wb.usedVariables.length}
  <p class="vars-inline muted">Variáveis: {#each wb.usedVariables as v, i (v)}{i ? ", " : ""}<code>{`{{${v}}}`}</code>{/each}{wb.activeEnv ? "" : " · nenhum ambiente ativo"}</p>
{/if}
