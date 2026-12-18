<script lang="ts">
  import { save } from "@tauri-apps/plugin-dialog";
  import { writeText } from "@tauri-apps/plugin-clipboard-manager";
  import { wb } from "../lib/state.svelte";
  import * as api from "../lib/api";
  import { formatBytes, formatMs, statusTone } from "../lib/format";
  import type { ResponseView } from "../lib/bindings/ResponseView";
  import JsonTreeView from "./JsonTreeView.svelte";
  import TextView from "./TextView.svelte";
  import TimelineView from "./TimelineView.svelte";
  import StatusExplain from "./StatusExplain.svelte";
  import HtmlPreview from "./HtmlPreview.svelte";
  import PdfView from "./PdfView.svelte";

  type Tab = "html" | "pdf" | "pretty" | "raw" | "preview" | "headers" | "cookies" | "timeline" | "sent";
  let tab = $state<Tab>("pretty");
  let elapsed = $state(0);
  let query = $state("");
  let current = $state(0);
  let count = $state(0);
  let notice = $state<{ text: string; error: boolean } | null>(null);
  let tree: JsonTreeView | undefined = $state();
  let lastId: string | null = null;

  $effect(() => {
    if (!wb.running) return;
    const t = setInterval(() => (elapsed = performance.now() - (wb.startedAt ?? performance.now())), 100);
    return () => clearInterval(t);
  });

  const response = $derived(wb.result?.ok ? wb.result.response : null);
  const isBinary = $derived(!!response?.body_is_binary);
  const hasPretty = $derived(response?.pretty.type === "json_tree" || response?.pretty.type === "formatted");

  // Nova resposta: escolhe a aba mais útil e limpa a busca.
  $effect(() => {
    if (!response || response.execution_id === lastId) return;
    lastId = response.execution_id;
    tab =
      response.kind === "html" ? "html"
      : response.kind === "pdf" ? "pdf"
      : isBinary ? "preview"
      : hasPretty || response.pretty.type === "invalid" ? "pretty"
      : "raw";
    current = 0;
    notice = null;
  });

  // Ao mudar a busca, a aba ou a resposta, volta para a primeira ocorrência.
  $effect(() => {
    void query;
    void tab;
    void response;
    current = 0;
  });

  const searchable = $derived(
    (tab === "pretty" && hasPretty) || (tab === "raw" && !isBinary && response?.size !== 0) || (tab === "preview" && !!response?.hex_preview && !response.image_data_url) ||
      tab === "pdf",
  );

  // A contagem vem da visualização montada; só vale se ela aceita busca.
  const matchCount = $derived(searchable ? count : 0);

  function step(delta: number) {
    if (matchCount === 0) return;
    current = (current + delta + matchCount) % matchCount;
  }

  function onSearchKey(e: KeyboardEvent) {
    if (e.key === "Enter") {
      e.preventDefault();
      step(e.shiftKey ? -1 : 1);
    } else if (e.key === "Escape") {
      query = "";
    }
  }

  function flash(text: string, error = false) {
    notice = { text, error };
    if (!error) setTimeout(() => notice?.text === text && (notice = null), 4000);
  }

  async function copyRaw(r: ResponseView) {
    try {
      await writeText(r.body_text);
      flash(r.body_truncated ? `Copiado o início do corpo (${formatBytes(r.body_text.length)}). Use Baixar para o conteúdo completo.` : "Corpo bruto copiado.");
    } catch (e) {
      flash(`Não foi possível copiar: ${e}`, true);
    }
  }

  async function copyFormatted(r: ResponseView) {
    try {
      const text = r.pretty.type === "formatted" ? r.pretty.text : await api.formatBody("json", r.body_text);
      await writeText(text);
      flash("Corpo formatado copiado.");
    } catch (e) {
      flash(`Não foi possível copiar: ${e}`, true);
    }
  }

  async function download(r: ResponseView) {
    try {
      const path = await save({ title: "Salvar corpo da resposta", defaultPath: r.suggested_file_name });
      if (!path) return;
      const written = await api.saveResponseBody(r.execution_id, path);
      flash(`Salvo em ${path} (${formatBytes(written)}).`);
    } catch (e) {
      flash(String(e), true);
    }
  }
</script>

<section class="response">
  {#if wb.running}
    <div class="loading"><span class="spinner"></span> Executando… {formatMs(elapsed)}</div>
  {:else if !wb.result}
    <div class="empty">Envie uma requisição para ver a resposta aqui.</div>
  {:else if !wb.result.ok}
    {@const e = wb.result.error}
    <div class="transport-error" class:cancelled={e.kind === "cancelled"}>
      <h3>{e.title}</h3>
      <p class="muted">Nenhuma resposta HTTP foi recebida. Falha durante: <strong>{e.phase_label}</strong>{e.attempts > 1 ? ` · ${e.attempts} tentativas` : ""}</p>
      <p>{e.message}</p>
      {#if e.details.length}
        <details>
          <summary>Detalhes técnicos</summary>
          <ol class="mono">{#each e.details as d, i (i)}<li>{d}</li>{/each}</ol>
        </details>
      {/if}
    </div>
  {:else if response}
    {@const r = response}
    <div class="summary">
      <span class="status {statusTone(r.status)}">{r.status} {r.reason_phrase ?? ""}</span>
      <span><span class="muted">Tempo</span> {formatMs(r.timeline.total_ms)}</span>
      <span><span class="muted">Tamanho</span> {formatBytes(r.size)}</span>
      <span><span class="muted">Tipo</span> {r.content_type ?? "—"}</span>
      <span class="muted">{r.http_version}</span>
      {#if r.attempts > 1}<span class="muted">{r.attempts} tentativas</span>{/if}
    </div>
    <StatusExplain response={r} />
    <div class="final-url"><span class="label">URL final</span><code>{r.final_url}</code>{#if r.redirects.length}<span class="muted"> · {r.redirects.length} redirecionamento(s)</span>{/if}</div>
    <nav class="tabs small">
      {#if r.kind === "html"}<button class:active={tab === "html"} onclick={() => (tab = "html")}>Preview</button>{/if}
      {#if r.kind === "pdf"}<button class:active={tab === "pdf"} onclick={() => (tab = "pdf")}>PDF</button>{/if}
      {#if !isBinary}
        <button class:active={tab === "pretty"} onclick={() => (tab = "pretty")}>Pretty</button>
        <button class:active={tab === "raw"} onclick={() => (tab = "raw")}>Raw</button>
      {:else}
        <button class:active={tab === "preview"} onclick={() => (tab = "preview")}>{r.kind === "image" ? "Imagem" : r.kind === "pdf" ? "Hex" : "Binário"}</button>
      {/if}
      <button class:active={tab === "headers"} onclick={() => (tab = "headers")}>Headers ({r.headers.length})</button>
      <button class:active={tab === "cookies"} onclick={() => (tab = "cookies")}>Cookies ({r.cookies.length})</button>
      <button class:active={tab === "timeline"} onclick={() => (tab = "timeline")}>Timeline</button>
      <button class:active={tab === "sent"} onclick={() => (tab = "sent")}>Enviado</button>
    </nav>
    {#if tab === "pretty" || tab === "raw" || tab === "preview" || tab === "pdf"}
      <div class="body-tools">
        {#if searchable}
          <input class="search small" placeholder="Buscar no corpo" bind:value={query} onkeydown={onSearchKey} aria-label="Buscar no corpo" />
          <span class="muted count">{query ? (matchCount ? `${current + 1} de ${matchCount >= 10000 ? "10000+" : matchCount}` : "nenhuma ocorrência") : ""}</span>
          <button class="icon" disabled={!matchCount} onclick={() => step(-1)} title="Anterior (Shift+Enter)">↑</button>
          <button class="icon" disabled={!matchCount} onclick={() => step(1)} title="Próxima (Enter)">↓</button>
        {/if}
        {#if tab === "pretty" && r.pretty.type === "json_tree"}
          <button class="link" onclick={() => tree?.expandAll()}>Expandir tudo</button>
          <button class="link" onclick={() => tree?.collapseAll()}>Recolher tudo</button>
        {/if}
        <span class="spacer"></span>
        {#if !isBinary && r.size > 0}
          <button class="small-btn" onclick={() => copyRaw(r)}>{r.body_truncated ? "Copiar início" : "Copiar bruto"}</button>
          <button class="small-btn" disabled={!hasPretty} onclick={() => copyFormatted(r)}>Copiar formatado</button>
        {/if}
        <button class="small-btn" disabled={r.size === 0} onclick={() => download(r)}>Baixar ({formatBytes(r.size)})</button>
      </div>
      {#if notice}<p class={notice.error ? "err notice" : "muted notice"}>{notice.text}</p>{/if}
    {/if}
    <div class="tab-body" class:fill={["pretty", "raw", "preview", "html", "pdf"].includes(tab)}>
      {#if tab === "html"}
        <HtmlPreview response={r} />
      {:else if tab === "pdf"}
        {#key r.execution_id}<PdfView executionId={r.execution_id} {query} {current} bind:count />{/key}
      {:else if r.size === 0 && (tab === "pretty" || tab === "raw")}
        <p class="hint">Resposta sem corpo.</p>
      {:else if tab === "pretty"}
        {#if r.pretty.type === "json_tree"}
          <JsonTreeView bind:this={tree} root={r.pretty.root} {query} {current} bind:count />
        {:else if r.pretty.type === "formatted"}
          <TextView text={r.pretty.text} {query} {current} bind:count />
        {:else if r.pretty.type === "invalid"}
          <p class="warn-inline">{r.pretty.message}</p>
          <p class="hint">O corpo foi recebido como está; veja a aba Raw.</p>
        {:else}
          <p class="hint">{r.pretty.reason}</p>
        {/if}
      {:else if tab === "raw"}
        {#if r.body_truncated}<p class="warn-inline">Exibindo apenas o início do corpo ({formatBytes(r.body_text.length)} de {formatBytes(r.size)}). Use Baixar para o conteúdo completo.</p>{/if}
        <TextView text={r.body_text} {query} {current} bind:count />
      {:else if tab === "preview"}
        {#if r.image_data_url}
          <div class="image-box"><img src={r.image_data_url} alt="Imagem recebida na resposta" /></div>
        {:else if r.image_note}
          <p class="hint">{r.image_note}</p>
        {/if}
        {#if r.hex_preview && !r.image_data_url}
          {#if r.hex_truncated}<p class="warn-inline">Exibindo os primeiros 64 KB em hexadecimal.</p>{/if}
          <TextView text={r.hex_preview} {query} {current} bind:count />
        {/if}
      {:else if tab === "headers"}
        <table class="plain">
          <tbody>{#each r.headers as h, i (i)}<tr><td class="mono name">{h.name}</td><td class="mono">{h.value}{#if h.lossy}<span class="muted"> (bytes não UTF-8 substituídos)</span>{/if}</td></tr>{/each}</tbody>
        </table>
      {:else if tab === "cookies"}
        {#if r.cookies.length === 0}<p class="hint">Nenhum Set-Cookie recebido.</p>{/if}
        <table class="plain">
          <thead>{#if r.cookies.length}<tr><th>Nome</th><th>Valor</th><th>Domínio</th><th>Path</th><th>Expira</th><th>Flags</th></tr>{/if}</thead>
          <tbody>
            {#each r.cookies as c, i (i)}
              <tr>
                {#if c.parse_error}
                  <td colspan="6" class="mono">{c.raw} <span class="err">({c.parse_error})</span></td>
                {:else}
                  <td class="mono">{c.name}</td><td class="mono">{c.value}</td><td>{c.domain ?? ""}</td><td>{c.path ?? ""}</td>
                  <td>{c.expires ?? (c.max_age_secs !== null ? `${c.max_age_secs}s` : "sessão")}</td>
                  <td>{[c.secure && "Secure", c.http_only && "HttpOnly", c.same_site && `SameSite=${c.same_site}`].filter(Boolean).join(" ")}</td>
                {/if}
              </tr>
            {/each}
          </tbody>
        </table>
      {:else if tab === "timeline"}
        <TimelineView response={r} />
      {:else}
        <p class="mono">{r.sent.method} {r.sent.url}</p>
        <table class="plain"><tbody>{#each r.sent.headers as h, i (i)}<tr><td class="mono name">{h.name}</td><td class="mono">{h.value}</td></tr>{/each}</tbody></table>
        {#if r.redirects.length}
          <h4>Redirecionamentos</h4>
          <ol class="mono">{#each r.redirects as hop, i (i)}<li>{hop.status}: {hop.from} → {hop.to}</li>{/each}</ol>
        {/if}
        <h4>Observações do motor</h4>
        <ul>{#each r.sent.notes as n, i (i)}<li>{n}</li>{/each}</ul>
        {#if r.remote_addr}<p class="muted">Endereço remoto: {r.remote_addr}</p>{/if}
      {/if}
    </div>
  {/if}
</section>

<style>
  .body-tools { display: flex; gap: 6px; align-items: center; padding: 8px 2px 0; flex-wrap: wrap; }
  .search { width: 240px; }
  .count { font-size: 12px; }
  .spacer { flex: 1; }
  .small-btn { font-size: 12px; padding: 4px 10px; }
  .notice { margin: 6px 2px 0; font-size: 12.5px; }
  .tab-body.fill { display: flex; flex-direction: column; overflow: hidden; }
  .tab-body.fill > :global(.text-view), .tab-body.fill > :global(.tree) { flex: 1; }
  .image-box { flex: 1; min-height: 0; overflow: auto; display: flex; align-items: flex-start; justify-content: center; padding: 12px;
    background: repeating-conic-gradient(#222a3c 0% 25%, #1a2132 0% 50%) 50% / 16px 16px; border-radius: var(--radius); }
  .image-box img { max-width: 100%; image-rendering: auto; }
  :global(mark) { background: rgba(250, 204, 21, .35); color: inherit; border-radius: 2px; }
  :global(mark.current) { background: var(--warn); color: #1a1a1a; }
</style>
