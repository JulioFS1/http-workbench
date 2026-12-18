<script lang="ts">
  import { wb } from "../lib/state.svelte";
  import KeyValueTable from "./KeyValueTable.svelte";
  import type { QueryParam } from "../lib/bindings/QueryParam";
  const req = $derived(wb.request!);
</script>

<p class="hint">Valores ficam como aparecem na URL (já codificados), para preservar o original. Parâmetros repetidos são mantidos.</p>
<KeyValueTable
  bind:rows={req.query}
  getValue={(r: QueryParam) => r.value ?? ""}
  setValue={(r: QueryParam, v: string) => (r.value = v)}
  valuePlaceholder={(r: QueryParam) => (r.value === null ? "(sem =)" : "Valor")}
  create={() => ({ name: "", value: "", enabled: true })}
  onchange={() => wb.syncUrlFromParams()}
/>
<div class="final-url">
  <span class="label">URL final</span>
  <code>{wb.prepared?.url ?? ""}</code>
</div>
