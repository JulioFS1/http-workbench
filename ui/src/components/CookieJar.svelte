<!-- Pote de cookies persistente do ambiente ativo: ligar/desligar, ver, editar e limpar.
     As regras (RFC 6265) e o cofre ficam no Rust; aqui só se exibe e se chama os comandos. -->
<script lang="ts">
  import { wb } from "../lib/state.svelte";
  import * as api from "../lib/api";
  import { formatWhen } from "../lib/workspace";
  import type { StoredCookie } from "../lib/bindings/StoredCookie";

  let enabled = $state(false);
  let cookies = $state<StoredCookie[]>([]);
  let error = $state<string | null>(null);
  /** Valores lidos do cofre a pedido do usuário (id → valor). */
  let shown = $state<Record<string, string>>({});
  let editing = $state<{ id: string; value: string } | null>(null);

  const envName = $derived(
    wb.activeEnv ? (wb.vars?.environments.find((e) => e.id === wb.activeEnv)?.name ?? "ambiente") : "Sem ambiente",
  );

  async function load(env: string | null) {
    try {
      error = null;
      enabled = await api.cookieJarEnabled();
      cookies = await api.jarList(env);
      shown = {};
    } catch (e) {
      error = api.errorText(e);
    }
  }
  $effect(() => {
    void wb.historyVersion;
    if (wb.persistent) load(wb.activeEnv);
  });

  async function run(f: () => Promise<unknown>) {
    try {
      error = null;
      await f();
      await load(wb.activeEnv);
    } catch (e) {
      error = api.errorText(e);
    }
  }
  const toggle = () => run(() => api.setCookieJarEnabled(!enabled));
  const clear = () => run(() => api.jarClear(wb.activeEnv));
  const remove = (id: string) => run(() => api.jarDelete(id));
  async function reveal(id: string) {
    try {
      shown[id] = await api.jarValue(id);
    } catch (e) {
      error = api.errorText(e);
    }
  }
  async function edit(id: string) {
    try {
      editing = { id, value: await api.jarValue(id) };
    } catch (e) {
      error = api.errorText(e);
    }
  }
  function saveEdit(e: SubmitEvent) {
    e.preventDefault();
    const ed = editing;
    if (!ed) return;
    editing = null;
    run(() => api.jarSetValue(ed.id, ed.value));
  }
  function attrs(c: StoredCookie): string {
    const out = [c.host_only ? c.domain : `.${c.domain}`, c.path];
    if (c.secure) out.push("Secure");
    if (c.http_only) out.push("HttpOnly");
    if (c.same_site) out.push(`SameSite=${c.same_site}`);
    out.push(c.expires_at == null ? "sessão" : `expira ${formatWhen(c.expires_at)}`);
    return out.join(" · ");
  }
</script>

{#if wb.persistent}
  <section class="jar">
    <div class="jar-head">
      <label><input type="checkbox" checked={enabled} onchange={toggle} /> Manter cookies entre requisições</label>
      <span class="muted">Pote: {envName}</span>
      <button type="button" onclick={clear} disabled={!cookies.length}>Limpar</button>
    </div>
    <p class="hint">
      Guarda os cookies recebidos (Set-Cookie) e os reenvia conforme domínio, caminho e expiração. Os valores ficam no cofre;
      cookies de sessão somem ao fechar o app. Os cookies acima, com o mesmo nome, têm prioridade.
    </p>
    {#if cookies.length}
      <table class="kv">
        <thead><tr><th>Nome</th><th>Valor</th><th>Escopo</th><th></th></tr></thead>
        <tbody>
          {#each cookies as c (c.id)}
            <tr>
              <td class="mono">{c.name}</td>
              <td class="mono value">
                {#if editing?.id === c.id}
                  <form class="inline" onsubmit={saveEdit}>
                    <input bind:value={editing.value} aria-label="Novo valor" />
                    <button type="submit">OK</button>
                    <button type="button" onclick={() => (editing = null)}>Cancelar</button>
                  </form>
                {:else if shown[c.id] !== undefined}
                  <span class="reveal">{shown[c.id]}</span>
                  <button type="button" class="icon" title="Ocultar" onclick={() => delete shown[c.id]}>🙈</button>
                {:else}
                  <span class="muted">••••</span>
                  <button type="button" class="icon" title="Mostrar valor" onclick={() => reveal(c.id)}>👁</button>
                {/if}
              </td>
              <td class="muted small">{attrs(c)}</td>
              <td class="actions">
                <button type="button" class="icon" title="Editar valor" onclick={() => edit(c.id)}>✎</button>
                <button type="button" class="icon" title="Excluir" onclick={() => remove(c.id)}>✕</button>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {:else if enabled}
      <p class="muted">Nenhum cookie guardado neste pote.</p>
    {/if}
    {#if error}<p class="err">{error}</p>{/if}
  </section>
{/if}

<style>
  .jar { margin-top: 18px; border-top: 1px solid var(--border); padding-top: 10px; }
  .jar-head { display: flex; gap: 12px; align-items: center; }
  .jar-head label { display: flex; gap: 6px; align-items: center; }
  .jar-head button { margin-left: auto; }
  .small { font-size: 12px; }
  .reveal { word-break: break-all; }
  .inline { display: flex; gap: 4px; flex: 1; }
  .inline input { flex: 1; }
  .actions { white-space: nowrap; }
</style>
