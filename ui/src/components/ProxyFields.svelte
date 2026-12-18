<!-- Campos de proxy, usados na aba Settings (por requisição) e nas preferências (global). -->
<script lang="ts">
  import SecretInput from "./SecretInput.svelte";
  import type { ProxyMode } from "../lib/bindings/ProxyMode";

  let { proxy = $bindable(), allowInherit = true }: { proxy: ProxyMode; allowInherit?: boolean } = $props();

  function setMode(mode: ProxyMode["mode"]) {
    proxy = mode === "custom" ? { mode: "custom", http: null, https: null, auth: null, no_proxy: null } : { mode };
  }
</script>

<select value={proxy.mode} onchange={(e) => setMode(e.currentTarget.value as ProxyMode["mode"])}>
  {#if allowInherit}<option value="inherit">Proxy global (preferências do app)</option>{/if}
  <option value="system">Proxy do sistema</option>
  <option value="direct">Sem proxy (conexão direta)</option>
  <option value="custom">Personalizado</option>
</select>
{#if proxy.mode === "custom"}
  {@const p = proxy}
  <label>Para http:// <input class="mono" value={p.http ?? ""} placeholder="http://proxy:3128 ou socks5://host:1080" oninput={(e) => (p.http = e.currentTarget.value || null)} /></label>
  <label>Para https:// <input class="mono" value={p.https ?? ""} placeholder="http://proxy:3128" oninput={(e) => (p.https = e.currentTarget.value || null)} /></label>
  <label>Exceções (NO_PROXY) <input class="mono" value={p.no_proxy ?? ""} placeholder="localhost,.interno" oninput={(e) => (p.no_proxy = e.currentTarget.value || null)} /></label>
  <label class="check"><input type="checkbox" checked={p.auth !== null} onchange={(e) => (p.auth = e.currentTarget.checked ? { username: "", password: "" } : null)} /> Autenticação no proxy</label>
  {#if p.auth}
    <label>Usuário <input class="mono" bind:value={p.auth.username} /></label>
    <label>Senha <SecretInput bind:value={p.auth.password} /></label>
  {/if}
{/if}
