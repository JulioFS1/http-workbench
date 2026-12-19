<script lang="ts">
  import { wb } from "../lib/state.svelte";
  import SecretInput from "./SecretInput.svelte";
  import KeyValueTable from "./KeyValueTable.svelte";
  import type { Auth } from "../lib/bindings/Auth";
  import type { Header } from "../lib/bindings/Header";
  import type { QueryParam } from "../lib/bindings/QueryParam";
  import type { FormField } from "../lib/bindings/FormField";
  import { formatWhen } from "../lib/workspace";

  const req = $derived(wb.request!);
  type Kind = Auth["type"];
  const kinds: { value: Kind; label: string }[] = [
    { value: "none", label: "Sem autenticação" },
    { value: "basic", label: "Basic" },
    { value: "bearer", label: "Bearer Token" },
    { value: "api_key", label: "API Key" },
    { value: "oauth2", label: "OAuth 2.0" },
    { value: "digest", label: "Digest" },
    { value: "custom", label: "Personalizada (headers / parâmetros)" },
  ];

  function blank(kind: Kind): Auth {
    switch (kind) {
      case "none": return { type: "none" };
      case "basic": return { type: "basic", username: "", password: "" };
      case "bearer": return { type: "bearer", token: "", prefix: null };
      case "api_key": return { type: "api_key", name: "X-API-Key", value: "", location: "header" };
      case "digest": return { type: "digest", username: "", password: "" };
      case "oauth2":
        return {
          type: "oauth2", grant: "client_credentials", token_url: "", authorization_url: "", client_id: "", client_secret: "",
          scope: "", client_auth: "basic_header", use_pkce: true, redirect_port: null, extra_params: [],
          access_token: "", refresh_token: "", expires_at: null, token_prefix: null,
        };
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

  {#if req.auth.type === "digest"}
    <label>Usuário <input class="mono" bind:value={req.auth.username} autocomplete="off" /></label>
    <label>Senha <SecretInput bind:value={req.auth.password} /></label>
    <p class="hint">A primeira tentativa vai sem credenciais; ao receber o desafio 401, o Workbench calcula a resposta (MD5 ou SHA-256, qop=auth) e reenvia. Um corpo, se houver, é enviado nas duas.</p>
  {:else if req.auth.type === "oauth2"}
    {@const o = req.auth}
    <label>Fluxo
      <select bind:value={o.grant}>
        <option value="client_credentials">Client Credentials</option>
        <option value="authorization_code">Authorization Code (navegador)</option>
      </select>
    </label>
    {#if o.grant === "authorization_code"}
      <label>URL de autorização <input class="mono" bind:value={o.authorization_url} placeholder="https://auth.exemplo.com/authorize" /></label>
    {/if}
    <label>URL de token <input class="mono" bind:value={o.token_url} placeholder="https://auth.exemplo.com/oauth/token" /></label>
    <label>Client ID <input class="mono" bind:value={o.client_id} autocomplete="off" /></label>
    <label>Client secret <SecretInput bind:value={o.client_secret} placeholder="(vazio para cliente público)" /></label>
    <label>Escopo <input class="mono" bind:value={o.scope} placeholder="read write" /></label>
    <label>Autenticação do cliente
      <select bind:value={o.client_auth}>
        <option value="basic_header">Header Basic</option>
        <option value="request_body">No corpo (client_id/client_secret)</option>
      </select>
    </label>
    {#if o.grant === "authorization_code"}
      <label class="check"><input type="checkbox" bind:checked={o.use_pkce} /> PKCE (S256)</label>
      <label class="inline">Porta do retorno
        <input type="number" min="1" max="65535" value={o.redirect_port ?? ""} placeholder="aleatória" oninput={(e) => (o.redirect_port = Number(e.currentTarget.value) || null)} />
      </label>
      <p class="hint">Cadastre no provedor o retorno <code>http://127.0.0.1:{o.redirect_port ?? "<porta>"}/callback</code>. O navegador do sistema é aberto e o código volta direto para o app.</p>
    {/if}
    <h4>Parâmetros extras (ex.: audience)</h4>
    <KeyValueTable bind:rows={o.extra_params} getValue={(r: FormField) => r.value} setValue={(r: FormField, v: string) => (r.value = v)} create={() => ({ name: "", value: "", enabled: true })} />
    <h4>Token</h4>
    <label>Access token <SecretInput bind:value={o.access_token} placeholder="(obtenha ou cole um token)" /></label>
    <p class="hint">
      {#if o.expires_at}{o.expires_at <= Date.now() ? "Expirou" : "Expira"} em {formatWhen(o.expires_at)}.{/if}
      {o.refresh_token ? "Refresh token guardado." : ""}
    </p>
    <div class="toolbar">
      {#if wb.oauthRunning}
        <span class="spinner"></span><span class="muted">{o.grant === "authorization_code" ? "Aguardando o navegador…" : "Obtendo token…"}</span>
        <button type="button" class="danger" onclick={() => wb.cancelOAuth()}>Cancelar</button>
      {:else}
        <button type="button" class="primary" onclick={() => wb.oauthToken("obtain")}>Obter token</button>
        {#if o.refresh_token}<button type="button" onclick={() => wb.oauthToken("refresh")}>Renovar token</button>{/if}
      {/if}
    </div>
    {#if wb.oauthError}<p class="err">{wb.oauthError.title}: {wb.oauthError.message}</p>{/if}
  {:else if req.auth.type === "basic"}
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
  <p class="hint">As credenciais aparecem mascaradas em todas as visualizações e vão para o cofre ao salvar.</p>
</div>
