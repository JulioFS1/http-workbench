<script lang="ts">
  import { wb } from "../lib/state.svelte";
  import KeyValueTable from "./KeyValueTable.svelte";
  import type { Header } from "../lib/bindings/Header";
  const req = $derived(wb.request!);
  const sensitive = $derived(new Set(wb.prepared?.sensitive_header_names ?? []));
</script>

<KeyValueTable
  bind:rows={req.headers}
  getValue={(r: Header) => r.value}
  setValue={(r: Header, v: string) => (r.value = v)}
  create={() => ({ name: "", value: "", enabled: true })}
  suggestions={wb.commonHeaders}
  isSecret={(r: Header) => sensitive.has(r.name.trim().toLowerCase())}
/>

<details class="sent-preview" open>
  <summary>Headers que serão entregues ao motor ({wb.prepared?.headers.length ?? 0})</summary>
  <p class="hint">Inclui autenticação, cookies, Content-Type e User-Agent aplicados automaticamente. O motor ainda acrescenta Host, Content-Length e, se ausentes, Accept e Accept-Encoding.</p>
  <table class="plain">
    <tbody>
      {#each wb.prepared?.headers ?? [] as h, i (i)}
        <tr><td class="mono name">{h.name}</td><td class="mono">{h.value}</td></tr>
      {/each}
    </tbody>
  </table>
</details>
