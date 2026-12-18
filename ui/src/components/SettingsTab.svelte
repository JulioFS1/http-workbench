<script lang="ts">
  import { wb } from "../lib/state.svelte";
  import SecretInput from "./SecretInput.svelte";
  import ProxyFields from "./ProxyFields.svelte";
  import type { Timeouts } from "../lib/bindings/Timeouts";

  const s = $derived(wb.request!.settings);
  const timeoutFields: { key: keyof Timeouts; label: string; fallback: number }[] = [
    { key: "connect_ms", label: "Conexão", fallback: 30000 },
    { key: "read_ms", label: "Leitura (sem dados)", fallback: 60000 },
    { key: "total_ms", label: "Total da requisição", fallback: 120000 },
  ];

  type IdentityFormat = "none" | "pem" | "pkcs12";
  function setIdentity(format: IdentityFormat) {
    s.tls.client_identity =
      format === "pem" ? { format: "pem", cert_path: "", key_path: null } : format === "pkcs12" ? { format: "pkcs12", path: "", password: "" } : null;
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
    <label>Certificado de cliente (mTLS)
      <select value={s.tls.client_identity?.format ?? "none"} onchange={(e) => setIdentity(e.currentTarget.value as IdentityFormat)}>
        <option value="none">Nenhum</option>
        <option value="pem">PEM (certificado + chave)</option>
        <option value="pkcs12">PFX / P12</option>
      </select>
    </label>
    {#if s.tls.client_identity?.format === "pem"}
      {@const id = s.tls.client_identity}
      <label>Certificado <input class="mono" bind:value={id.cert_path} placeholder="caminho do .pem/.crt" /></label>
      <label>Chave privada <input class="mono" value={id.key_path ?? ""} placeholder="(vazio se estiver no mesmo arquivo)" oninput={(e) => (id.key_path = e.currentTarget.value || null)} /></label>
    {:else if s.tls.client_identity?.format === "pkcs12"}
      {@const id = s.tls.client_identity}
      <label>Arquivo <input class="mono" bind:value={id.path} placeholder="caminho do .pfx/.p12" /></label>
      <label>Senha <SecretInput bind:value={id.password} placeholder="(vazia se o arquivo não tiver senha)" /></label>
      <p class="hint">O arquivo é convertido em memória; a senha vai para o cofre ao salvar o modelo.</p>
    {/if}
  </fieldset>

  <fieldset>
    <legend>Proxy</legend>
    <ProxyFields bind:proxy={s.proxy} />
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
