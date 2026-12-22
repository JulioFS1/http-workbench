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
  import Notices from "./components/Notices.svelte";
  import Sidebar from "./components/Sidebar.svelte";
  import FormDialog from "./components/FormDialog.svelte";
  import PreferencesDialog from "./components/PreferencesDialog.svelte";
  import ExportDialog from "./components/ExportDialog.svelte";
  import DiagnosisDialog from "./components/DiagnosisDialog.svelte";
  import Splitter from "./components/Splitter.svelte";
  import { errorText } from "./lib/api";
  import { layout, saveLayout } from "./lib/layout.svelte";
  import { BUILDER, clamp, clampBuilder, RESPONSE_MIN, SIDEBAR, sidebarMax } from "./lib/layout";

  type Tab = "params" | "headers" | "auth" | "body" | "cookies" | "settings";
  let tab = $state<Tab>("params");
  let loadError = $state<string | null>(null);

  // Os tamanhos gravados não mudam quando a janela encolhe; só a exibição é limitada.
  let windowWidth = $state(window.innerWidth);
  let workareaHeight = $state(0);
  const maxSidebar = $derived(sidebarMax(windowWidth));
  const sidebarWidth = $derived(clamp(layout.sidebar, SIDEBAR.min, maxSidebar));
  const builderHeight = $derived(clampBuilder(layout.builder * workareaHeight, workareaHeight));

  onMount(() => {
    wb.init().catch((e) => (loadError = String(e)));
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
        e.preventDefault();
        if (!wb.hasErrors) wb.send();
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        wb.save().catch((err) => (wb.notices = [errorText(err)]));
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

<svelte:window bind:innerWidth={windowWidth} />

<main>
  {#if loadError}
    <p class="err">Falha ao iniciar: {loadError}</p>
  {:else if wb.request}
    <Sidebar width={sidebarWidth} />
    <Splitter
      axis="x"
      label="Largura da barra lateral"
      value={sidebarWidth}
      min={SIDEBAR.min}
      max={maxSidebar}
      onresize={(px) => (layout.sidebar = clamp(px, SIDEBAR.min, maxSidebar))}
      oncommit={saveLayout}
      onreset={() => { layout.sidebar = SIDEBAR.initial; saveLayout(); }}
    />
    <div class="workarea" bind:clientHeight={workareaHeight}>
    <section class="builder" style:height="{builderHeight}px">
      <RequestBar />
      <ImportNotice />
      <Notices />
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
    <Splitter
      axis="y"
      label="Altura da requisição"
      value={builderHeight}
      min={BUILDER.min}
      max={workareaHeight - RESPONSE_MIN}
      onresize={(px) => (layout.builder = clampBuilder(px, workareaHeight) / workareaHeight)}
      oncommit={saveLayout}
      onreset={() => { layout.builder = BUILDER.initial; saveLayout(); }}
    />
    <ResponsePanel />
    </div>
    {#if wb.importText !== null}<ImportDialog />{/if}
    {#if wb.preferencesOpen}<PreferencesDialog />{/if}
    {#if wb.exporting}<ExportDialog target={wb.exporting} />{/if}
    {#if wb.diagnosing}<DiagnosisDialog />{/if}
    {#key wb.dialog}{#if wb.dialog}<FormDialog spec={wb.dialog} />{/if}{/key}
  {:else}
    <p class="muted">Carregando…</p>
  {/if}
</main>
