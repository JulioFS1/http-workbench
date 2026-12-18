<!-- Avisos da importação, visíveis no construtor até o usuário dispensar. -->
<script lang="ts">
  import { wb } from "../lib/state.svelte";
  const warnings = $derived(wb.importIssues.filter((i) => i.severity === "warning"));
  let open = $state(false);
</script>

{#if wb.importIssues.length}
  <div class="import-notice" class:has-warn={warnings.length > 0}>
    <span>Requisição importada de cURL · {warnings.length} aviso(s), {wb.importIssues.length - warnings.length} observação(ões). Revise antes de enviar.</span>
    <button class="link" type="button" onclick={() => (open = !open)}>{open ? "Ocultar" : "Ver"}</button>
    <button class="icon" type="button" onclick={() => (wb.importIssues = [])} title="Dispensar">✕</button>
  </div>
  {#if open}
    <ul class="issues">
      {#each wb.importIssues as i, n (n)}
        <li class={i.severity === "warning" ? "warning" : "info"}><span class="tag">{i.severity === "warning" ? "Aviso" : "Info"}</span>{#if i.option}<code>{i.option}</code> {/if}{i.message}</li>
      {/each}
    </ul>
  {/if}
{/if}
