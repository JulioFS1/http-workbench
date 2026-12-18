<script lang="ts">
  import { onMount } from "svelte";
  import { wb } from "./lib/state.svelte";
  import RequestBar from "./components/RequestBar.svelte";
  import IssuesList from "./components/IssuesList.svelte";
  import ParamsTab from "./components/ParamsTab.svelte";
  import HeadersTab from "./components/HeadersTab.svelte";
  import AuthTab from "./components/AuthTab.svelte";
  import BodyTab from "./components/BodyTab.svelte";
  import CookiesTab from "./components/CookiesTab.svelte";
  import SettingsTab from "./components/SettingsTab.svelte";
  import ResponsePanel from "./components/ResponsePanel.svelte";
  import ImportDialog from "./components/ImportDialog.svelte";
  import ImportNotice from "./components/ImportNotice.svelte";

  type Tab = "params" | "headers" | "auth" | "body" | "cookies" | "settings";
  let tab = $state<Tab>("params");
  let loadError = $state<string | null>(null);

  onMount(() => {
    wb.init().catch((e) => (loadError = String(e)));
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
        e.preventDefault();
        if (!wb.hasErrors) wb.send();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  // Revalida (no Rust) sempre que a requisição muda, com um pequeno atraso.
  $effect(() => {
    if (!wb.request) return;
    JSON.stringify(wb.request);
    const t = setTimeout(() => wb.refreshAnalysis(), 150);
    return () => clearTimeout(t);
  });

  const count = (n: number) => (n ? ` (${n})` : "");
  const tabs = $derived.by(() => {
    const r = wb.request;
    if (!r) return [];
    return [
      { id: "params" as Tab, label: `Params${count(r.query.filter((q) => q.enabled).length)}` },
      { id: "headers" as Tab, label: `Headers${count(r.headers.filter((h) => h.enabled).length)}` },
      { id: "auth" as Tab, label: r.auth.type === "none" ? "Auth" : "Auth ●" },
      { id: "body" as Tab, label: r.body.type === "none" ? "Body" : "Body ●" },
      { id: "cookies" as Tab, label: `Cookies${count(r.cookies.filter((c) => c.enabled).length)}` },
      { id: "settings" as Tab, label: "Settings" },
    ];
  });
</script>

<main>
  {#if loadError}
    <p class="err">Falha ao iniciar: {loadError}</p>
  {:else if wb.request}
    <section class="builder">
      <RequestBar />
      <ImportNotice />
      <nav class="tabs">
        {#each tabs as t (t.id)}<button class:active={tab === t.id} onclick={() => (tab = t.id)}>{t.label}</button>{/each}
      </nav>
      <div class="tab-body">
        {#if tab === "params"}<ParamsTab />
        {:else if tab === "headers"}<HeadersTab />
        {:else if tab === "auth"}<AuthTab />
        {:else if tab === "body"}<BodyTab />
        {:else if tab === "cookies"}<CookiesTab />
        {:else}<SettingsTab />{/if}
      </div>
      <IssuesList />
    </section>
    <ResponsePanel />
    {#if wb.importText !== null}<ImportDialog />{/if}
  {:else}
    <p class="muted">Carregando…</p>
  {/if}
</main>
