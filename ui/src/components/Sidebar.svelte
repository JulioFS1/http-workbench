<!-- Barra lateral: coleções, histórico e ambientes. -->
<script lang="ts">
  import { wb, type SidebarTab } from "../lib/state.svelte";
  import CollectionsPanel from "./CollectionsPanel.svelte";
  import HistoryPanel from "./HistoryPanel.svelte";
  import EnvironmentsPanel from "./EnvironmentsPanel.svelte";

  let { width }: { width: number } = $props();

  const TABS: { id: SidebarTab; label: string }[] = [
    { id: "collections", label: "Coleções" },
    { id: "history", label: "Histórico" },
    { id: "environments", label: "Ambientes" },
  ];
  const vault = $derived(wb.storage?.vault);
</script>

<aside class="sidebar" style:width="{width}px">
  <nav class="tabs small">
    {#each TABS as t (t.id)}<button class:active={wb.sidebar === t.id} onclick={() => (wb.sidebar = t.id)}>{t.label}</button>{/each}
    {#if wb.persistent}<button class="icon prefs" onclick={() => (wb.preferencesOpen = true)} title="Preferências (proxy global)">⚙</button>{/if}
  </nav>
  {#if !wb.persistent}
    <p class="err pad">Armazenamento indisponível: nada será salvo nesta sessão. {wb.storage?.error ?? ""}</p>
  {:else}
    {#if vault && vault.state !== "available"}
      <p class="vault-warn" title={wb.storage?.vault_description ?? ""}>
        {vault.state === "key_mismatch"
          ? "A chave do cofre não abre os segredos já gravados. Credenciais salvas não podem ser lidas."
          : `Cofre de segredos indisponível (${vault.reason}). Credenciais não serão gravadas.`}
      </p>
    {/if}
    <div class="sidebar-body">
      {#if wb.sidebar === "collections"}<CollectionsPanel />
      {:else if wb.sidebar === "history"}<HistoryPanel />
      {:else}<EnvironmentsPanel />{/if}
    </div>
  {/if}
</aside>
