<script lang="ts">
  import { wb } from "../lib/state.svelte";
  import { formatBytes, formatMs, statusTone } from "../lib/format";
  import type { ResponseView } from "../lib/bindings/ResponseView";

  type Tab = "body" | "headers" | "cookies" | "sent";
  let tab = $state<Tab>("body");
  let elapsed = $state(0);

  $effect(() => {
    if (!wb.running) return;
    const t = setInterval(() => (elapsed = performance.now() - (wb.startedAt ?? performance.now())), 100);
    return () => clearInterval(t);
  });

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
  {:else}
    {@const r: ResponseView = wb.result.response}
    <div class="summary">
      <span class="status {statusTone(r.status)}">{r.status} {r.reason_phrase ?? ""}</span>
      <span><span class="muted">Tempo</span> {formatMs(r.timeline.total_ms)}</span>
      <span><span class="muted">Tamanho</span> {formatBytes(r.size)}</span>
      <span><span class="muted">Tipo</span> {r.content_type ?? "—"}</span>
      <span class="muted">{r.http_version}</span>
      {#if r.attempts > 1}<span class="muted">{r.attempts} tentativas</span>{/if}
    </div>
    <div class="final-url"><span class="label">URL final</span><code>{r.final_url}</code>{#if r.redirects.length}<span class="muted"> · {r.redirects.length} redirecionamento(s)</span>{/if}</div>
    <nav class="tabs small">
      <button class:active={tab === "body"} onclick={() => (tab = "body")}>Corpo</button>
      <button class:active={tab === "headers"} onclick={() => (tab = "headers")}>Headers ({r.headers.length})</button>
      <button class:active={tab === "cookies"} onclick={() => (tab = "cookies")}>Cookies ({r.cookies.length})</button>
      <button class:active={tab === "sent"} onclick={() => (tab = "sent")}>Enviado</button>
    </nav>
    <div class="tab-body">
      {#if tab === "body"}
        {#if r.body_is_binary}
          <p class="hint">Conteúdo binário ({formatBytes(r.size)}). Visualização e download chegam na Etapa 4.</p>
        {:else if r.size === 0}
          <p class="hint">Resposta sem corpo.</p>
        {:else}
          {#if r.body_truncated}<p class="warn-inline">Exibindo apenas o início do corpo ({formatBytes(r.body_text.length)} de {formatBytes(r.size)}).</p>{/if}
          <pre class="raw mono">{r.body_text}</pre>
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
