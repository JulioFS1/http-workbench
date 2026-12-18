<script lang="ts">
  import { wb } from "../lib/state.svelte";
  // "URL vazia" já é evidente pela barra vazia e pelo Send desabilitado.
  const issues = $derived(wb.report.issues.filter((i) => i.code !== "url_empty"));
</script>

{#if issues.length}
  <ul class="issues">
    {#each issues as i, n (n)}
      <li class={i.severity}><span class="tag">{i.severity === "error" ? "Erro" : "Aviso"}</span> {i.message}</li>
    {/each}
  </ul>
{/if}
