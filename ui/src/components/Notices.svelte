<!-- Avisos de persistência (credenciais não gravadas, dados ausentes no histórico). -->
<script lang="ts">
  import { wb } from "../lib/state.svelte";
</script>

{#each wb.notices as n, i (i)}
  <div class="import-notice has-warn">
    <span>{n}</span>
    <button class="icon" type="button" onclick={() => wb.notices.splice(i, 1)} title="Dispensar">✕</button>
  </div>
{/each}
