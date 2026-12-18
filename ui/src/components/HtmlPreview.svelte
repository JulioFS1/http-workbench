<script lang="ts">
  // Pré-visualização de HTML. No painel, o documento roda num <iframe> com
  // `sandbox` sem permissões e com CSP sem scripts (definido no Rust). JavaScript
  // só roda numa janela separada, sem acesso ao app, após confirmação.
  import * as api from "../lib/api";
  import type { PreviewTicket } from "../lib/bindings/PreviewTicket";
  import type { ResponseView } from "../lib/bindings/ResponseView";

  let { response }: { response: ResponseView } = $props();

  let allowExternal = $state(false);
  let ticket = $state<PreviewTicket | null>(null);
  let error = $state<string | null>(null);
  let confirming = $state(false);
  let windowExternal = $state(false);
  let windowError = $state<string | null>(null);

  $effect(() => {
    const id = response.execution_id;
    const options = { allow_scripts: false, allow_external: allowExternal };
    ticket = null;
    error = null;
    api.createPreview(id, options).then(
      (t) => (ticket = t),
      (e) => (error = String(e)),
    );
  });

  async function openWindow() {
    windowError = null;
    try {
      await api.openPreviewWindow(response.execution_id, { allow_scripts: true, allow_external: windowExternal });
      confirming = false;
    } catch (e) {
      windowError = String(e);
    }
  }
</script>

<div class="html-preview">
  <div class="preview-tools">
    <span class="badge safe">JavaScript desativado</span>
    <label class="check">
      <input type="checkbox" bind:checked={allowExternal} />
      Carregar recursos externos (imagens, CSS, fontes)
    </label>
    <span class="spacer"></span>
    <button class="small-btn" onclick={() => (confirming = !confirming)}>Abrir com JavaScript…</button>
  </div>
  {#if allowExternal}
    <p class="warn-inline">
      Os recursos são buscados direto da internet pela pré-visualização, sem passar pelas configurações da requisição (proxy, TLS,
      cookies). O servidor de origem fica sabendo que o documento foi aberto.
    </p>
  {/if}
  {#if confirming}
    <div class="confirm">
      <p><strong>Executar o JavaScript deste documento?</strong></p>
      <ul>
        <li>O código vem do servidor e roda numa janela separada, sem acesso aos comandos do HTTP Workbench, a arquivos ou a outras respostas.</li>
        <li>Formulários, pop-ups e navegação para fora da pré-visualização continuam bloqueados.</li>
        <li>Ainda assim, um script pode consumir CPU e memória ou explorar falhas do motor do navegador. Abra só conteúdo em que você confia.</li>
      </ul>
      <label class="check">
        <input type="checkbox" bind:checked={windowExternal} />
        Permitir também acesso à rede (scripts, imagens e requisições do documento para a internet)
      </label>
      {#if windowError}<p class="err">{windowError}</p>{/if}
      <div class="row">
        <button class="danger" onclick={openWindow}>Abrir com JavaScript</button>
        <button onclick={() => (confirming = false)}>Cancelar</button>
      </div>
    </div>
  {/if}
  {#if error}
    <p class="warn-inline">{error}</p>
  {:else if ticket}
    {#key ticket.token}
      <iframe class="frame" src={ticket.url} sandbox={ticket.sandbox} referrerpolicy="no-referrer" title="Pré-visualização do HTML recebido"></iframe>
    {/key}
  {/if}
</div>

<style>
  .html-preview { display: flex; flex-direction: column; flex: 1; min-height: 0; gap: 6px; }
  .preview-tools { display: flex; gap: 12px; align-items: center; flex-wrap: wrap; font-size: 12.5px; }
  .check { display: flex; gap: 6px; align-items: center; color: var(--muted); }
  .badge.safe { color: var(--ok); border: 1px solid var(--ok); border-radius: 4px; padding: 0 6px; font-size: 11.5px; }
  .spacer { flex: 1; }
  .small-btn { font-size: 12px; padding: 4px 10px; }
  .frame { flex: 1; min-height: 0; width: 100%; border: 1px solid var(--border); border-radius: var(--radius); background: white; }
  .confirm { border: 1px solid var(--warn); border-radius: var(--radius); padding: 6px 14px 10px; background: var(--panel-2); font-size: 12.5px; }
  .confirm ul { margin: 4px 0 8px; padding-left: 18px; }
  .confirm .row { display: flex; gap: 8px; margin-top: 8px; }
</style>
