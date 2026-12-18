<script lang="ts">
  import { wb } from "../lib/state.svelte";
  import { formatBody } from "../lib/api";
  import KeyValueTable from "./KeyValueTable.svelte";
  import FilePicker from "./FilePicker.svelte";
  import type { Body } from "../lib/bindings/Body";
  import type { FormField } from "../lib/bindings/FormField";

  const req = $derived(wb.request!);
  type Kind = Body["type"];
  const kinds: { value: Kind; label: string }[] = [
    { value: "none", label: "None" },
    { value: "raw", label: "Raw" },
    { value: "json", label: "JSON" },
    { value: "xml", label: "XML" },
    { value: "text", label: "Text" },
    { value: "html", label: "HTML" },
    { value: "form_url_encoded", label: "Form URL Encoded" },
    { value: "multipart", label: "Multipart" },
    { value: "binary", label: "Binário / arquivo" },
  ];
  let formatError = $state<string | null>(null);

  /** Ao trocar o tipo, o texto digitado é mantido entre os formatos textuais. */
  function switchTo(kind: Kind) {
    const b = req.body;
    const text = "content" in b ? b.content : "";
    formatError = null;
    switch (kind) {
      case "none": req.body = { type: "none" }; break;
      case "raw": req.body = { type: "raw", content: text, content_type: null }; break;
      case "json": case "xml": case "text": case "html": req.body = { type: kind, content: text }; break;
      case "form_url_encoded": req.body = { type: "form_url_encoded", fields: [] }; break;
      case "multipart": req.body = { type: "multipart", fields: [] }; break;
      case "binary": req.body = { type: "binary", path: "", content_type: null }; break;
    }
  }

  async function format() {
    const b = req.body;
    if (b.type !== "json" && b.type !== "xml") return;
    try {
      b.content = await formatBody(b.type, b.content);
      formatError = null;
    } catch (e) {
      formatError = String(e);
    }
  }

  function addMultipart(kind: "text" | "file") {
    if (req.body.type !== "multipart") return;
    req.body.fields.push({
      name: "",
      enabled: true,
      value: kind === "text" ? { kind: "text", value: "", content_type: null } : { kind: "file", path: "", file_name: null, content_type: null },
    });
  }
</script>

<div class="body-kinds">
  {#each kinds as k (k.value)}
    <label class="radio"><input type="radio" name="body-kind" checked={req.body.type === k.value} onchange={() => switchTo(k.value)} /> {k.label}</label>
  {/each}
</div>

{#if req.body.type === "none"}
  <p class="hint">A requisição será enviada sem corpo.</p>
{:else if req.body.type === "raw"}
  <label class="inline">Content-Type <input class="mono" value={req.body.content_type ?? ""} placeholder="(nenhum)" oninput={(e) => { if (req.body.type === "raw") req.body.content_type = e.currentTarget.value || null; }} /></label>
  <textarea class="editor mono" bind:value={req.body.content} spellcheck="false"></textarea>
{:else if req.body.type === "json" || req.body.type === "xml" || req.body.type === "text" || req.body.type === "html"}
  {#if req.body.type === "json" || req.body.type === "xml"}
    <div class="toolbar">
      <button type="button" onclick={format}>Formatar {req.body.type.toUpperCase()}</button>
      {#if formatError}<span class="err">{formatError}</span>{/if}
    </div>
  {/if}
  <textarea class="editor mono" bind:value={req.body.content} spellcheck="false"></textarea>
{:else if req.body.type === "form_url_encoded"}
  <KeyValueTable bind:rows={req.body.fields} getValue={(r: FormField) => r.value} setValue={(r: FormField, v: string) => (r.value = v)} create={() => ({ name: "", value: "", enabled: true })} />
{:else if req.body.type === "multipart"}
  <table class="kv">
    <thead><tr><th class="on"></th><th>Nome</th><th>Tipo</th><th>Valor</th><th>Content-Type</th><th class="act"></th></tr></thead>
    <tbody>
      {#each req.body.fields as f, i (i)}
        <tr class:off={!f.enabled}>
          <td class="on"><input type="checkbox" bind:checked={f.enabled} /></td>
          <td><input class="mono" bind:value={f.name} placeholder="campo" /></td>
          <td>{f.value.kind === "text" ? "Texto" : "Arquivo"}</td>
          <td class="value">
            {#if f.value.kind === "text"}
              <input class="mono" bind:value={f.value.value} />
            {:else}
              <FilePicker bind:path={f.value.path} />
              <input class="mono small" value={f.value.file_name ?? ""} placeholder="nome enviado (padrão: nome do arquivo)" oninput={(e) => { if (f.value.kind === "file") f.value.file_name = e.currentTarget.value || null; }} />
            {/if}
          </td>
          <td><input class="mono" value={f.value.content_type ?? ""} placeholder="automático" oninput={(e) => (f.value.content_type = e.currentTarget.value || null)} /></td>
          <td class="act"><button class="icon" type="button" onclick={() => { if (req.body.type === "multipart") req.body.fields.splice(i, 1); }} title="Remover">✕</button></td>
        </tr>
      {/each}
    </tbody>
  </table>
  <button class="link" type="button" onclick={() => addMultipart("text")}>+ Campo de texto</button>
  <button class="link" type="button" onclick={() => addMultipart("file")}>+ Arquivo</button>
{:else if req.body.type === "binary"}
  <div class="form">
    <FilePicker bind:path={req.body.path} />
    <label>Content-Type <input class="mono" value={req.body.content_type ?? ""} placeholder="application/octet-stream" oninput={(e) => { if (req.body.type === "binary") req.body.content_type = e.currentTarget.value || null; }} /></label>
    <p class="hint">O arquivo é enviado em streaming, sem ser carregado inteiro na memória.</p>
  </div>
{/if}
