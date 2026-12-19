<!-- Exportação da requisição do construtor (cURL Bash/PowerShell ou HAR) ou de uma
     coleção (JSON). O texto é gerado no Rust; aqui só se escolhe formato e o que
     fazer com as credenciais, e se copia ou grava o resultado. -->
<script lang="ts">
  import { save } from "@tauri-apps/plugin-dialog";
  import { writeText } from "@tauri-apps/plugin-clipboard-manager";
  import { wb } from "../lib/state.svelte";
  import * as api from "../lib/api";
  import type { ExportFormat } from "../lib/bindings/ExportFormat";
  import type { CredentialMode } from "../lib/bindings/CredentialMode";
  import type { HttpRequest } from "../lib/bindings/HttpRequest";

  type Target = { kind: "request" } | { kind: "collection"; id: string; name: string };
  let { target }: { target: Target } = $props();

  let format = $state<ExportFormat>("curl_bash");
  let mode = $state<CredentialMode>("variable");
  let result = $state<{ text: string; notes: string[]; file_name: string } | null>(null);
  let error = $state<string | null>(null);
  let status = $state<string | null>(null);

  const MODES: { value: CredentialMode; label: string }[] = [
    { value: "variable", label: "Trocar por {{variável}}" },
    { value: "remove", label: "Remover" },
    { value: "mask", label: "Mascarar (********)" },
    { value: "include", label: "Manter os valores reais" },
  ];
  const modes = $derived(target.kind === "collection" ? MODES.filter((m) => m.value !== "include") : MODES);

  async function generate(f: ExportFormat, m: CredentialMode) {
    error = null;
    status = null;
    try {
      if (target.kind === "request") {
        result = await api.exportRequest($state.snapshot(wb.request) as HttpRequest, f, m);
      } else {
        const c = await api.exportCollection(target.id, m);
        result = { text: c.text, file_name: c.file_name, notes: [`${c.models} modelo(s) exportado(s).`, ...c.notes] };
      }
    } catch (e) {
      result = null;
      error = api.errorText(e);
    }
  }
  $effect(() => {
    generate(format, mode);
  });

  async function copy() {
    if (!result) return;
    await writeText(result.text);
    status = "Copiado para a área de transferência.";
  }

  async function saveFile() {
    if (!result) return;
    const ext = result.file_name.split(".").pop() ?? "txt";
    const path = await save({ defaultPath: result.file_name, filters: [{ name: ext.toUpperCase(), extensions: [ext] }] });
    if (!path) return;
    try {
      await api.saveTextFile(path, result.text);
      status = `Gravado em ${path}.`;
    } catch (e) {
      error = api.errorText(e);
    }
  }
  const close = () => (wb.exporting = null);
</script>

<div class="modal-backdrop" role="presentation" onclick={close}></div>
<div class="modal" role="dialog" aria-modal="true" aria-label="Exportar">
  <header>
    <h3>{target.kind === "request" ? "Exportar requisição" : `Exportar coleção "${target.name}"`}</h3>
    <button class="icon" type="button" onclick={close} title="Fechar">✕</button>
  </header>
  <div class="toolbar">
    {#if target.kind === "request"}
      <label class="inline">Formato
        <select bind:value={format}>
          <option value="curl_bash">cURL (Bash / macOS / Linux)</option>
          <option value="curl_powershell">cURL (PowerShell)</option>
          <option value="har">HAR 1.2</option>
        </select>
      </label>
    {:else}
      <span class="muted">Formato: coleção do HTTP Workbench (JSON), que pode ser importada de volta.</span>
    {/if}
    <label class="inline">Credenciais
      <select bind:value={mode}>
        {#each modes as m (m.value)}<option value={m.value}>{m.label}</option>{/each}
      </select>
    </label>
  </div>
  {#if mode === "include"}
    <p class="warn-inline">O texto exportado terá senhas e tokens em claro. Não o compartilhe nem o guarde em repositórios.</p>
  {/if}
  {#if error}<p class="err">{error}</p>{/if}
  {#if result}
    <textarea class="editor mono export-text" readonly value={result.text} spellcheck="false"></textarea>
    {#if result.notes.length}
      <ul class="issues">
        {#each result.notes as n, i (i)}<li class="info"><span class="tag">Nota</span>{n}</li>{/each}
      </ul>
    {/if}
  {/if}
  {#if status}<p class="muted">{status}</p>{/if}
  <div class="toolbar end">
    <button type="button" onclick={close}>Fechar</button>
    <button type="button" onclick={copy} disabled={!result}>Copiar</button>
    <button type="button" class="primary" onclick={saveFile} disabled={!result}>Salvar arquivo…</button>
  </div>
</div>

<style>
  .export-text { min-height: 220px; }
</style>
