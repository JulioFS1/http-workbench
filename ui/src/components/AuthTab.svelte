<script lang="ts">
  import { wb } from "../lib/state.svelte";
  import SecretInput from "./SecretInput.svelte";
  import KeyValueTable from "./KeyValueTable.svelte";
  import type { Auth } from "../lib/bindings/Auth";
  import type { Header } from "../lib/bindings/Header";
  import type { QueryParam } from "../lib/bindings/QueryParam";

  const req = $derived(wb.request!);
  type Kind = Auth["type"];
  const kinds: { value: Kind; label: string }[] = [
    { value: "none", label: "Sem autenticação" },
    { value: "basic", label: "Basic" },
    { value: "bearer", label: "Bearer Token" },
    { value: "api_key", label: "API Key" },
    { value: "custom", label: "Personalizada (headers / parâmetros)" },
  ];

  function blank(kind: Kind): Auth {
    switch (kind) {
      case "none": return { type: "none" };
      case "basic": return { type: "basic", username: "", password: "" };
      case "bearer": return { type: "bearer", token: "", prefix: null };
      case "api_key": return { type: "api_key", name: "X-API-Key", value: "", location: "header" };
      case "custom": return { type: "custom", headers: [], query: [] };
    }
  }
</script>

<div class="form">
  <label>
    Tipo
    <select value={req.auth.type} onchange={(e) => (req.auth = blank(e.currentTarget.value as Kind))}>
      {#each kinds as k (k.value)}<option value={k.value}>{k.label}</option>{/each}
    </select>
  </label>

  {#if req.auth.type === "basic"}
    <label>Usuário <input class="mono" bind:value={req.auth.username} autocomplete="off" /></label>
    <label>Senha <SecretInput bind:value={req.auth.password} /></label>
  {:else if req.auth.type === "bearer"}
    <label>Token <SecretInput bind:value={req.auth.token} /></label>
    <label>
      Prefixo
      <input class="mono" value={req.auth.prefix ?? ""} placeholder="Bearer" oninput={(e) => { if (req.auth.type === "bearer") req.auth.prefix = e.currentTarget.value || null; }} />
    </label>
  {:else if req.auth.type === "api_key"}
    <label>Nome <input class="mono" bind:value={req.auth.name} /></label>
    <label>Valor <SecretInput bind:value={req.auth.value} /></label>
    <label>
      Enviar em
      <select bind:value={req.auth.location}>
        <option value="header">Header</option>
        <option value="query">Parâmetro de URL</option>
      </select>
    </label>
  {:else if req.auth.type === "custom"}
    <h4>Headers de autenticação</h4>
    <KeyValueTable bind:rows={req.auth.headers} getValue={(r: Header) => r.value} setValue={(r: Header, v: string) => (r.value = v)} create={() => ({ name: "", value: "", enabled: true })} isSecret={() => true} />
    <h4>Parâmetros de URL de autenticação</h4>
    <KeyValueTable bind:rows={req.auth.query} getValue={(r: QueryParam) => r.value ?? ""} setValue={(r: QueryParam, v: string) => (r.value = v)} create={() => ({ name: "", value: "", enabled: true })} isSecret={() => true} />
  {:else}
    <p class="hint">Nenhuma credencial é adicionada. Você ainda pode informar headers manualmente.</p>
  {/if}
  <p class="hint">OAuth 2.0 e Digest chegam na Etapa 7. As credenciais aparecem mascaradas em todas as visualizações.</p>
</div>
