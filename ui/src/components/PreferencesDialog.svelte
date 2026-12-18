<!-- Preferências do app: proxy global (usado pelas requisições com proxy "global"). -->
<script lang="ts">
  import { onMount } from "svelte";
  import { wb } from "../lib/state.svelte";
  import * as api from "../lib/api";
  import type { ProxyMode } from "../lib/bindings/ProxyMode";
  import ProxyFields from "./ProxyFields.svelte";

  let proxy = $state<ProxyMode | null>(null);
  let error = $state<string | null>(null);
  let warning = $state<string | null>(null);
  let busy = $state(false);

  onMount(async () => {
    try {
      const g = await api.globalProxy();
      proxy = g.proxy;
      if (g.unreadable_secrets.length) warning = "A senha do proxy não pôde ser lida do cofre; informe-a novamente.";
    } catch (e) {
      error = api.errorText(e);
    }
  });

  async function save(e: SubmitEvent) {
    e.preventDefault();
    if (!proxy) return;
    busy = true;
    error = null;
    try {
      const dropped = await api.setGlobalProxy($state.snapshot(proxy) as ProxyMode);
      if (dropped.length) wb.notices = ["Cofre indisponível: a senha do proxy global não foi gravada."];
      wb.preferencesOpen = false;
      await wb.refreshAnalysis();
    } catch (err) {
      error = api.errorText(err);
    } finally {
      busy = false;
    }
  }
  const close = () => (wb.preferencesOpen = false);
</script>

<div class="modal-backdrop" role="presentation" onclick={close}></div>
<div class="modal small" role="dialog" aria-modal="true" aria-label="Preferências">
  <form class="dialog-form settings" onsubmit={save}>
    <header>
      <h3>Preferências</h3>
      <button class="icon" type="button" onclick={close} title="Fechar">✕</button>
    </header>
    <fieldset>
      <legend>Proxy global</legend>
      <p class="hint">Vale para as requisições cujo proxy (em Settings) é "Proxy global". A senha vai para o cofre.</p>
      {#if proxy}<ProxyFields bind:proxy allowInherit={false} />{:else if !error}<p class="muted">Carregando…</p>{/if}
    </fieldset>
    {#if warning}<p class="warn-inline">{warning}</p>{/if}
    {#if error}<p class="err">{error}</p>{/if}
    <div class="toolbar end">
      <button type="button" onclick={close}>Cancelar</button>
      <button type="submit" class="primary" disabled={busy || !proxy}>Salvar</button>
    </div>
  </form>
</div>
