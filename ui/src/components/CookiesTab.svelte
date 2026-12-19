<script lang="ts">
  import { wb } from "../lib/state.svelte";
  import KeyValueTable from "./KeyValueTable.svelte";
  import CookieJar from "./CookieJar.svelte";
  import type { RequestCookie } from "../lib/bindings/RequestCookie";
  const req = $derived(wb.request!);
</script>

<p class="hint">Os cookies ativos são enviados juntos em um único header <code>Cookie</code>. Os cookies recebidos aparecem na resposta.</p>
<KeyValueTable
  bind:rows={req.cookies}
  getValue={(r: RequestCookie) => r.value}
  setValue={(r: RequestCookie, v: string) => (r.value = v)}
  create={() => ({ name: "", value: "", enabled: true })}
  isSecret={() => true}
/>
<CookieJar />
