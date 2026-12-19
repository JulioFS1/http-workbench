<!-- Diagnóstico de conexão: tempos de DNS, TCP e TLS, sessão TLS e cadeia de
     certificados. Tudo é medido no Rust; aqui só se exibe. Nenhuma requisição HTTP
     é enviada. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { wb } from "../lib/state.svelte";
  import * as api from "../lib/api";
  import { formatMs, newExecutionId } from "../lib/format";
  import { formatWhen } from "../lib/workspace";
  import type { ConnectionDiagnosis } from "../lib/bindings/ConnectionDiagnosis";
  import type { DiagStepKind } from "../lib/bindings/DiagStepKind";
  import type { HttpRequest } from "../lib/bindings/HttpRequest";

  let result = $state<ConnectionDiagnosis | null>(null);
  let error = $state<string | null>(null);
  let running = $state<string | null>(null);

  const LABELS: Record<DiagStepKind, string> = { dns: "DNS", tcp: "TCP", tls: "TLS" };
  const longest = $derived(Math.max(1, ...(result?.steps.map((s) => s.duration_ms ?? 0) ?? [1])));

  async function run() {
    if (!wb.request || running) return;
    const id = newExecutionId();
    running = id;
    error = null;
    try {
      result = await api.diagnoseConnection(id, $state.snapshot(wb.request) as HttpRequest, wb.activeEnv);
    } catch (e) {
      result = null;
      error = api.errorText(e);
    } finally {
      running = null;
    }
  }
  onMount(run);

  function cancel() {
    if (running) api.cancelRequest(running);
  }
  function close() {
    cancel();
    wb.diagnosing = false;
  }
  const when = (iso: string) => (iso ? formatWhen(Date.parse(iso)) : "—");
</script>

<div class="modal-backdrop" role="presentation" onclick={close}></div>
<div class="modal wide" role="dialog" aria-modal="true" aria-label="Diagnóstico de conexão">
  <header>
    <h3>Diagnóstico de conexão{result ? ` · ${result.host}:${result.port}` : ""}</h3>
    <button class="icon" type="button" onclick={close} title="Fechar">✕</button>
  </header>

  {#if running}<p class="muted">Medindo DNS, TCP e TLS…</p>{/if}
  {#if error}<p class="err">{error}</p>{/if}

  {#if result}
    <table class="steps">
      <tbody>
        {#each result.steps as s (s.kind)}
          <tr class:fail={!s.ok}>
            <th>{LABELS[s.kind]}</th>
            <td class="time">{s.duration_ms == null ? "—" : formatMs(s.duration_ms)}</td>
            <td class="bar"><span style:width={`${((s.duration_ms ?? 0) / longest) * 100}%`}></span></td>
            <td>
              {s.ok ? "✓" : "✕"} {s.detail}
              {#if s.error?.details.length}
                <details><summary>Detalhes técnicos</summary><ul>{#each s.error.details as d, i (i)}<li class="mono">{d}</li>{/each}</ul></details>
              {/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
    <p class="muted">Total: {formatMs(result.total_ms)}{result.connected_to ? ` · conectado a ${result.connected_to}` : ""}</p>

    {#if result.tls}
      {@const t = result.tls}
      <h4>Sessão TLS</h4>
      <dl class="tls">
        {#if t.version}<dt>Versão</dt><dd>{t.version}</dd>{/if}
        {#if t.cipher_suite}<dt>Cifra</dt><dd class="mono">{t.cipher_suite}</dd>{/if}
        <dt>ALPN</dt><dd>oferecido {t.alpn_offered.join(", ")} · negociado {t.alpn ?? "nenhum"}</dd>
        <dt>Cadeia</dt>
        <dd class:ok={t.verified} class:bad={!t.verified}>{t.verified ? "✓ Confiável para este host" : `✕ ${t.verification_message ?? "Não confiável"}`}</dd>
        <dt>Certificado de cliente</dt><dd>{t.client_certificate ? "oferecido" : "não configurado"}</dd>
      </dl>

      <h4>Certificados apresentados pelo servidor ({t.chain.length})</h4>
      {#each t.chain as c, i (c.sha256)}
        <div class="cert">
          <p><strong>{i === 0 ? "Servidor" : c.is_ca ? "Autoridade" : "Intermediário"}</strong>{c.self_signed ? " · autoassinado" : ""}</p>
          <dl>
            <dt>Assunto</dt><dd class="mono">{c.subject}</dd>
            <dt>Emissor</dt><dd class="mono">{c.issuer}</dd>
            <dt>Validade</dt>
            <dd class:bad={c.days_left < 0} class:warn={c.days_left >= 0 && c.days_left < 30}>
              {when(c.not_before)} até {when(c.not_after)} ({c.days_left < 0 ? `expirou há ${-c.days_left} dia(s)` : `${c.days_left} dia(s) restantes`})
            </dd>
            {#if c.dns_names.length || c.ip_addresses.length}<dt>Nomes</dt><dd class="mono">{[...c.dns_names, ...c.ip_addresses].join(", ")}</dd>{/if}
            <dt>Chave</dt><dd>{c.public_key} · assinatura {c.signature_algorithm}</dd>
            <dt>Série</dt><dd class="mono small">{c.serial}</dd>
            <dt>SHA-256</dt><dd class="mono small">{c.sha256}</dd>
          </dl>
        </div>
      {/each}
    {/if}

    {#if result.notes.length}
      <ul class="issues">{#each result.notes as n, i (i)}<li class="info"><span class="tag">Nota</span>{n}</li>{/each}</ul>
    {/if}
  {/if}

  <div class="toolbar end">
    {#if running}<button type="button" class="danger" onclick={cancel}>Cancelar</button>{/if}
    <button type="button" onclick={run} disabled={!!running}>Repetir</button>
    <button type="button" class="primary" onclick={close}>Fechar</button>
  </div>
</div>

<style>
  .wide { max-height: 86vh; overflow: auto; }
  .steps { width: 100%; border-collapse: collapse; margin: 6px 0; }
  .steps th { text-align: left; width: 44px; padding: 4px; }
  .steps td { padding: 4px; vertical-align: top; }
  .steps .time { width: 72px; text-align: right; font-variant-numeric: tabular-nums; }
  .steps .bar { width: 160px; }
  .steps .bar span { display: block; height: 10px; margin-top: 4px; border-radius: 3px; background: var(--accent, #2bb8a6); min-width: 2px; }
  .steps tr.fail td { color: var(--err); }
  h4 { margin: 14px 0 6px; font-size: 13px; }
  dl { display: grid; grid-template-columns: 130px 1fr; gap: 3px 10px; margin: 0; }
  dt { color: var(--muted); }
  dd { margin: 0; word-break: break-word; }
  .cert { border: 1px solid var(--border); border-radius: 6px; padding: 6px 10px; margin-bottom: 8px; }
  .cert p { margin: 0 0 4px; }
  .small { font-size: 11.5px; }
  .ok { color: var(--ok, #3fb950); }
  .bad { color: var(--err); }
  .warn { color: var(--warn); }
</style>
