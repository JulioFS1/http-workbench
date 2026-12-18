<script lang="ts">
  import { wb } from "../lib/state.svelte";
  import SecretInput from "./SecretInput.svelte";
  import type { ProxyMode } from "../lib/bindings/ProxyMode";
  import type { Timeouts } from "../lib/bindings/Timeouts";

  const s = $derived(wb.request!.settings);
  const timeoutFields: { key: keyof Timeouts; label: string; fallback: number }[] = [
    { key: "connect_ms", label: "Conexão", fallback: 30000 },
    { key: "read_ms", label: "Leitura (sem dados)", fallback: 60000 },
    { key: "total_ms", label: "Total da requisição", fallback: 120000 },
  ];

  function setProxyMode(mode: ProxyMode["mode"]) {
    s.proxy = mode === "custom" ? { mode: "custom", http: null, https: null, auth: null, no_proxy: null } : { mode };
  }
  function setStatusList(text: string) {
    s.retry.on_status = text.split(/[\s,;]+/).map(Number).filter((n) => Number.isInteger(n) && n >= 100 && n <= 999);
  }
  function lines(v: string): string[] {
    return v.split("\n").map((x) => x.trim()).filter(Boolean);
  }
</script>

<div class="settings">
  <fieldset>
    <legend>Protocolo</legend>
    <select bind:value={s.http_version}>
      <option value="auto">Automático (HTTP/2 via ALPN quando disponível)</option>
      <option value="http1_only">HTTP/1.1</option>
      <option value="http2_only">HTTP/2 (prior knowledge em http://)</option>
      <option value="http3">HTTP/3 (ainda não suportado pelo motor)</option>
    </select>
    <label class="check"><input type="checkbox" bind:checked={s.http1_title_case_headers} /> Nomes de headers em Title-Case no HTTP/1.1</label>
  </fieldset>

  <fieldset>
    <legend>Timeouts</legend>
    {#each timeoutFields as t (t.key)}
      <div class="row">
        <span class="label">{t.label}</span>
        <label class="check"><input type="checkbox" checked={s.timeouts[t.key] !== null} onchange={(e) => (s.timeouts[t.key] = e.currentTarget.checked ? t.fallback : null)} /> limitar</label>
        {#if s.timeouts[t.key] !== null}
          <input type="number" min="1" value={s.timeouts[t.key]} oninput={(e) => (s.timeouts[t.key] = Math.max(1, Number(e.currentTarget.value) || 1))} /> ms
        {:else}
          <span class="muted">sem limite</span>
        {/if}
      </div>
    {/each}
  </fieldset>

  <fieldset>
    <legend>Redirecionamentos</legend>
    <label class="check"><input type="checkbox" bind:checked={s.redirects.follow} /> Seguir automaticamente</label>
    {#if s.redirects.follow}<label class="inline">Máximo <input type="number" min="0" bind:value={s.redirects.max} /></label>{/if}
  </fieldset>

  <fieldset>
    <legend>TLS / certificados</legend>
    <label class="check"><input type="checkbox" bind:checked={s.tls.verify} /> Validar certificado do servidor</label>
    {#if !s.tls.verify}<p class="warn-inline">⚠ Sem validação, a conexão pode ser interceptada sem aviso. Use apenas em testes.</p>{/if}
    <label class="check"><input type="checkbox" bind:checked={s.tls.use_builtin_roots} /> Confiar nas autoridades do sistema</label>
    <label>CAs adicionais (um caminho PEM/DER por linha)
      <textarea class="mono small-area" value={s.tls.extra_ca_certs.join("\n")} oninput={(e) => (s.tls.extra_ca_certs = lines(e.currentTarget.value))}></textarea>
    </label>
    <label class="check"><input type="checkbox" checked={s.tls.client_identity !== null} onchange={(e) => (s.tls.client_identity = e.currentTarget.checked ? { format: "pem", cert_path: "", key_path: null } : null)} /> Certificado de cliente (mTLS, PEM)</label>
    {#if s.tls.client_identity?.format === "pem"}
      {@const id = s.tls.client_identity}
      <label>Certificado <input class="mono" bind:value={id.cert_path} placeholder="caminho do .pem/.crt" /></label>
      <label>Chave privada <input class="mono" value={id.key_path ?? ""} placeholder="(vazio se estiver no mesmo arquivo)" oninput={(e) => (id.key_path = e.currentTarget.value || null)} /></label>
    {/if}
  </fieldset>

  <fieldset>
    <legend>Proxy</legend>
    <select value={s.proxy.mode} onchange={(e) => setProxyMode(e.currentTarget.value as ProxyMode["mode"])}>
      <option value="inherit">Configuração global (sistema)</option>
      <option value="system">Proxy do sistema</option>
      <option value="direct">Sem proxy (conexão direta)</option>
      <option value="custom">Personalizado</option>
    </select>
    {#if s.proxy.mode === "custom"}
      {@const p = s.proxy}
      <label>Para http:// <input class="mono" value={p.http ?? ""} placeholder="http://proxy:3128 ou socks5://host:1080" oninput={(e) => (p.http = e.currentTarget.value || null)} /></label>
      <label>Para https:// <input class="mono" value={p.https ?? ""} placeholder="http://proxy:3128" oninput={(e) => (p.https = e.currentTarget.value || null)} /></label>
      <label>Exceções (NO_PROXY) <input class="mono" value={p.no_proxy ?? ""} placeholder="localhost,.interno" oninput={(e) => (p.no_proxy = e.currentTarget.value || null)} /></label>
      <label class="check"><input type="checkbox" checked={p.auth !== null} onchange={(e) => (p.auth = e.currentTarget.checked ? { username: "", password: "" } : null)} /> Autenticação no proxy</label>
      {#if p.auth}
        <label>Usuário <input class="mono" bind:value={p.auth.username} /></label>
        <label>Senha <SecretInput bind:value={p.auth.password} /></label>
      {/if}
    {/if}
  </fieldset>

  <fieldset>
    <legend>Outros</legend>
    <label>User-Agent <input class="mono" value={s.user_agent ?? ""} placeholder="(nenhum; um header manual tem prioridade)" oninput={(e) => (s.user_agent = e.currentTarget.value || null)} /></label>
    <label class="check"><input type="checkbox" bind:checked={s.decompress} /> Aceitar e descompactar respostas comprimidas</label>
    <label class="inline">Manter em memória até <input type="number" min="1" value={Math.round(s.max_body_in_memory / 1048576)} oninput={(e) => (s.max_body_in_memory = Math.max(1, Number(e.currentTarget.value) || 1) * 1048576)} /> MB da resposta (o restante vai para arquivo temporário)</label>
  </fieldset>

  <fieldset>
    <legend>Retry</legend>
    <label class="inline">Tentativas extras <input type="number" min="0" max="10" bind:value={s.retry.max_retries} /></label>
    {#if s.retry.max_retries > 0}
      <label class="inline">Intervalo <input type="number" min="0" bind:value={s.retry.delay_ms} /> ms</label>
      <label class="check"><input type="checkbox" bind:checked={s.retry.on_connect_error} /> Em erro de conexão/DNS/proxy</label>
      <label class="check"><input type="checkbox" bind:checked={s.retry.on_timeout} /> Em timeout</label>
      <label>Em status HTTP <input class="mono" value={s.retry.on_status.join(", ")} placeholder="502, 503" onchange={(e) => setStatusList(e.currentTarget.value)} /></label>
      <label class="check"><input type="checkbox" bind:checked={s.retry.allow_non_idempotent} /> Permitir em métodos não idempotentes (POST, PATCH, personalizados)</label>
    {:else}
      <p class="hint">Desativado. Requisições nunca são repetidas sem configuração explícita.</p>
    {/if}
  </fieldset>
</div>
