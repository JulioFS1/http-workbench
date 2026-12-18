<script lang="ts">
  // Explicação do código de status (base local em português, mantida no Rust).
  // A frase enviada pelo servidor é mostrada à parte e nunca substituída.
  import type { ResponseView } from "../lib/bindings/ResponseView";

  let { response }: { response: ResponseView } = $props();
  let open = $state(false);
  const info = $derived(response.status_info);
  const reasonDiffers = $derived(
    !!response.reason_phrase && !!info.name && response.reason_phrase.trim().toLowerCase() !== info.name.toLowerCase(),
  );
</script>

<div class="status-explain">
  <div class="line">
    <span class="cat">{info.category_label}</span>
    {#if info.name}<span class="name">{info.code} {info.name}</span>{/if}
    {#if !info.known}<span class="badge">código fora da base</span>{:else if !info.official}<span class="badge">não oficial{info.source ? ` · ${info.source}` : ""}</span>{/if}
    <span class="text">{info.explanation}</span>
    <button class="link" onclick={() => (open = !open)}>{open ? "Menos" : "Detalhes"}</button>
  </div>
  {#if reasonDiffers}
    <p class="hint">O servidor enviou a frase "{response.reason_phrase}", diferente do nome padrão "{info.name}". A frase é informativa; o que vale é o código.</p>
  {:else if !response.reason_phrase && response.http_version.startsWith("HTTP/2")}
    <p class="hint">HTTP/2 não transporta frase de status; só o código foi recebido.</p>
  {/if}
  {#if open}
    <div class="details">
      <p>{info.meaning}</p>
      {#if info.causes.length}
        <h4>Causas comuns</h4>
        <ul>{#each info.causes as c, i (i)}<li>{c}</li>{/each}</ul>
      {/if}
      {#if info.next_steps.length}
        <h4>O que fazer</h4>
        <ul>{#each info.next_steps as c, i (i)}<li>{c}</li>{/each}</ul>
      {/if}
    </div>
  {/if}
</div>

<style>
  .status-explain { margin-top: 8px; font-size: 12.5px; }
  .line { display: flex; gap: 8px; align-items: baseline; flex-wrap: wrap; }
  .cat { color: var(--muted); }
  .name { font-weight: 600; }
  .badge { font-size: 11px; color: var(--warn); border: 1px solid var(--warn); border-radius: 4px; padding: 0 4px; }
  .text { color: var(--text); }
  .details { background: var(--panel-2); border: 1px solid var(--border); border-radius: var(--radius); padding: 4px 12px 8px; margin-top: 6px; max-height: 220px; overflow: auto; }
  .details ul { margin: 4px 0; padding-left: 20px; }
  .hint { margin: 4px 0 0; }
</style>
