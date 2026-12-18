<!-- Histórico de execuções: busca, reabrir, excluir, limpar e configurações de retenção. -->
<script lang="ts">
  import { wb } from "../lib/state.svelte";
  import * as api from "../lib/api";
  import type { HistoryEntry } from "../lib/bindings/HistoryEntry";
  import type { HistorySettings } from "../lib/bindings/HistorySettings";
  import { formatBytes, formatMs, statusTone } from "../lib/format";
  import { formatWhen } from "../lib/workspace";

  const PAGE = 100;
  let query = $state("");
  let entries = $state<HistoryEntry[]>([]);
  let more = $state(false);
  let error = $state<string | null>(null);
  let settings = $state<HistorySettings | null>(null);
  let showSettings = $state(false);
  let savedNote = $state<string | null>(null);

  async function load(append = false) {
    error = null;
    try {
      const page = await api.listHistory(query.trim(), PAGE, append ? entries.length : 0);
      entries = append ? [...entries, ...page] : page;
      more = page.length === PAGE;
    } catch (e) {
      error = api.errorText(e);
    }
  }

  // Recarrega ao buscar e após cada execução.
  $effect(() => {
    void wb.historyVersion;
    void query;
    const t = setTimeout(() => load(), 150);
    return () => clearTimeout(t);
  });

  $effect(() => {
    api.historySettings().then((s) => (settings = s), (e) => (error = api.errorText(e)));
  });

  async function open(e: HistoryEntry) {
    error = null;
    try {
      await wb.openHistory(e.id);
    } catch (err) {
      error = api.errorText(err);
    }
  }

  async function remove(e: HistoryEntry) {
    try {
      await api.deleteHistory(e.id);
      entries = entries.filter((x) => x.id !== e.id);
    } catch (err) {
      error = api.errorText(err);
    }
  }

  function clearAll() {
    wb.dialog = {
      title: "Limpar histórico",
      message: "Todas as execuções registradas serão excluídas. Modelos salvos não são afetados.",
      fields: [],
      confirm: "Limpar",
      danger: true,
      run: async () => {
        await api.clearHistory();
        await load();
      },
    };
  }

  async function saveSettings() {
    if (!settings) return;
    error = null;
    try {
      await api.setHistorySettings($state.snapshot(settings));
      savedNote = "Configurações salvas.";
      setTimeout(() => (savedNote = null), 2000);
      await load();
    } catch (e) {
      error = api.errorText(e);
    }
  }

  const outcome = (e: HistoryEntry) => (e.status != null ? String(e.status) : (e.error_title ?? "Erro"));
</script>

<div class="panel-tools">
  <input bind:value={query} placeholder="Buscar por URL ou método" aria-label="Buscar no histórico" spellcheck="false" />
  <button class="icon" onclick={() => (showSettings = !showSettings)} title="Configurações do histórico">⚙</button>
  <button class="icon" onclick={clearAll} title="Limpar histórico" disabled={!entries.length}>🗑</button>
</div>
{#if error}<p class="err pad">{error}</p>{/if}

{#if showSettings && settings}
  <div class="history-settings">
    <label class="inline"><input type="checkbox" bind:checked={settings.enabled} /> Registrar execuções</label>
    <label class="inline">Manter no máximo <input type="number" min="0" bind:value={settings.max_entries} /> registros</label>
    <label class="inline">Apagar após <input type="number" min="0" bind:value={settings.max_age_days} /> dias</label>
    <p class="hint">0 = sem limite.</p>
    <label class="inline"><input type="checkbox" bind:checked={settings.store_request_bodies} /> Guardar corpos de requisição</label>
    <label class="inline"><input type="checkbox" bind:checked={settings.store_response_bodies} /> Guardar corpos de resposta</label>
    {#if settings.store_request_bodies || settings.store_response_bodies}
      <p class="warn-inline">Corpos podem conter dados sensíveis (senhas, tokens, dados pessoais) que não são detectados automaticamente e ficam no banco local sem cifragem.</p>
    {/if}
    {#if settings.store_response_bodies}
      <label class="inline">Limite por resposta <input type="number" min="0" bind:value={settings.max_response_body_bytes} /> bytes</label>
    {/if}
    <div class="toolbar end">
      {#if savedNote}<span class="muted">{savedNote}</span>{/if}
      <button class="primary" onclick={saveSettings}>Salvar</button>
    </div>
  </div>
{/if}

{#each entries as e (e.id)}
  <div class="tree-row history">
    <button class="tree-label" onclick={() => open(e)} title={e.url}>
      <span class="hist-top">
        <span class="method-badge">{e.method}</span>
        <span class="status status-chip {e.status != null ? statusTone(e.status) : 'server'}">{outcome(e)}</span>
        <span class="muted">{formatWhen(e.executed_at)} · {formatMs(e.duration_ms)}{e.response_size != null ? ` · ${formatBytes(e.response_size)}` : ""}</span>
      </span>
      <span class="hist-url mono">{e.url}</span>
    </button>
    <span class="row-actions"><button class="icon" onclick={() => remove(e)} title="Excluir">🗑</button></span>
  </div>
{:else}
  <p class="muted pad">{settings && !settings.enabled ? "O registro do histórico está desligado." : "Nenhuma execução registrada."}</p>
{/each}
{#if more}<button class="link" onclick={() => load(true)}>Carregar mais</button>{/if}
