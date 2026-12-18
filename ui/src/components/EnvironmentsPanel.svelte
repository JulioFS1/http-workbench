<!-- Variáveis globais e por ambiente. Valores secretos nunca voltam do cofre para a tela:
     ficam em branco ("guardado no cofre") até o usuário digitar um novo valor. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { wb } from "../lib/state.svelte";
  import * as api from "../lib/api";
  import type { Variable } from "../lib/bindings/Variable";
  import SecretInput from "./SecretInput.svelte";

  const GLOBALS = "__globals";
  interface Row {
    id: string | null;
    name: string;
    value: string;
    is_secret: boolean;
    enabled: boolean;
    /** Segredo já gravado e não alterado: enviado como `null` (mantém o do cofre). */
    keep: boolean;
  }

  let scope = $state(GLOBALS);
  let rows = $state<Row[]>([]);
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);
  let edited = $state(false);

  const envs = $derived(wb.vars?.environments ?? []);
  const env = $derived(envs.find((e) => e.id === scope) ?? null);

  const toRow = (v: Variable): Row => ({
    id: v.id,
    name: v.name,
    value: v.value,
    is_secret: v.is_secret,
    enabled: v.enabled,
    keep: v.is_secret && v.has_secret_value,
  });

  function reload() {
    const list = scope === GLOBALS ? (wb.vars?.globals ?? []) : (env?.variables ?? []);
    rows = list.map(toRow);
    edited = false;
  }

  // Troca de escopo (ou ambiente excluído): recarrega as linhas.
  $effect(() => {
    void scope;
    untrack(() => {
      if (scope !== GLOBALS && !envs.some((e) => e.id === scope)) scope = GLOBALS;
      reload();
    });
  });

  const touch = () => {
    edited = true;
    note = null;
  };
  function add() {
    rows.push({ id: null, name: "", value: "", is_secret: false, enabled: true, keep: false });
    touch();
  }
  function remove(i: number) {
    rows.splice(i, 1);
    touch();
  }
  function setSecret(r: Row, secret: boolean) {
    r.is_secret = secret;
    // Deixar de ser segredo exige um novo valor visível; o do cofre não é revelado.
    if (!secret && r.keep) r.value = "";
    r.keep = false;
    touch();
  }

  async function save() {
    error = null;
    try {
      const inputs = rows.map((r) => ({
        id: r.id,
        name: r.name,
        value: r.keep ? null : r.value,
        is_secret: r.is_secret,
        enabled: r.enabled,
      }));
      const dropped = await api.saveVariables(scope === GLOBALS ? null : scope, inputs);
      await wb.refreshWorkspace();
      reload();
      note = dropped.length ? null : "Variáveis salvas.";
      if (dropped.length) error = `Cofre indisponível: os valores destes segredos não foram gravados: ${dropped.join(", ")}.`;
      await wb.refreshAnalysis();
    } catch (e) {
      error = api.errorText(e);
    }
  }

  function newEnv() {
    wb.dialog = {
      title: "Novo ambiente",
      fields: [{ key: "name", label: "Nome", kind: "text", value: "" }],
      confirm: "Criar",
      run: async (v) => {
        const e = await api.createEnvironment(v.name ?? "");
        await wb.refreshWorkspace();
        scope = e.id;
      },
    };
  }
  function renameEnv() {
    const e = env;
    if (!e) return;
    wb.dialog = {
      title: "Renomear ambiente",
      fields: [{ key: "name", label: "Nome", kind: "text", value: e.name }],
      confirm: "Salvar",
      run: async (v) => {
        await api.renameEnvironment(e.id, v.name ?? "");
        await wb.refreshWorkspace();
      },
    };
  }
  function removeEnv() {
    const e = env;
    if (!e) return;
    wb.dialog = {
      title: "Excluir ambiente",
      message: `"${e.name}" e as ${e.variables.length} variável(is) dele, incluindo segredos no cofre, serão excluídos.`,
      fields: [],
      confirm: "Excluir",
      danger: true,
      run: async () => {
        await api.deleteEnvironment(e.id);
        await wb.refreshWorkspace();
        scope = GLOBALS;
        await wb.refreshAnalysis();
      },
    };
  }
</script>

<div class="panel-tools">
  <select bind:value={scope} aria-label="Escopo das variáveis" disabled={edited}>
    <option value={GLOBALS}>Variáveis globais</option>
    {#each envs as e (e.id)}<option value={e.id}>{e.name}{wb.activeEnv === e.id ? " (ativo)" : ""}</option>{/each}
  </select>
  <button class="icon" onclick={newEnv} title="Novo ambiente" disabled={edited}>+</button>
  {#if env}
    <button class="icon" onclick={renameEnv} title="Renomear ambiente">✎</button>
    <button class="icon" onclick={removeEnv} title="Excluir ambiente">🗑</button>
  {/if}
</div>
<p class="hint pad">
  {scope === GLOBALS
    ? "Valem em qualquer ambiente; o ambiente ativo sobrescreve as de mesmo nome."
    : "Sobrescrevem as globais de mesmo nome quando este ambiente está ativo."}
  Use <code>{"{{nome}}"}</code> na URL, headers, auth, cookies, body ou settings.
</p>

<div class="vars">
  {#each rows as r, i (i)}
    <div class="var-row" class:disabled={!r.enabled}>
      <input type="checkbox" bind:checked={r.enabled} onchange={touch} title="Ativa" />
      <input class="mono name" bind:value={r.name} oninput={touch} placeholder="nome" spellcheck="false" />
      {#if r.is_secret}
        {#if r.keep}
          <button class="keep mono" onclick={() => { r.keep = false; r.value = ""; touch(); }} title="Substituir o valor guardado">•••• no cofre</button>
        {:else}
          <SecretInput bind:value={r.value} placeholder="valor secreto" oninput={touch} />
        {/if}
      {:else}
        <input class="mono value" bind:value={r.value} oninput={touch} placeholder="valor" spellcheck="false" />
      {/if}
      <label class="inline secret-flag" title="Guardar no cofre cifrado e mascarar na interface">
        <input type="checkbox" checked={r.is_secret} onchange={(e) => setSecret(r, e.currentTarget.checked)} /> 🔒
      </label>
      <button class="icon" onclick={() => remove(i)} title="Remover">✕</button>
    </div>
  {/each}
</div>
<div class="toolbar pad">
  <button onclick={add}>+ Variável</button>
  {#if edited}<button onclick={reload}>Descartar</button>{/if}
  <button class="primary" onclick={save} disabled={!edited}>Salvar</button>
</div>
{#if note}<p class="muted pad">{note}</p>{/if}
{#if error}<p class="err pad">{error}</p>{/if}
{#if wb.storage?.vault_description}<p class="hint pad">{wb.storage.vault_description}</p>{/if}
