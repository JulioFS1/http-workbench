<!-- Seleção de arquivo local com nome e tamanho; o arquivo pode ser removido antes do envio. -->
<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { fileInfo } from "../lib/api";
  import { formatBytes } from "../lib/format";
  import type { FileInfo } from "../lib/bindings/FileInfo";

  let { path = $bindable(), onchange }: { path: string; onchange?: () => void } = $props();
  let info = $state<FileInfo | null>(null);
  let error = $state<string | null>(null);

  $effect(() => {
    const p = path;
    info = null;
    error = null;
    if (!p) return;
    fileInfo(p).then((i) => { if (path === p) info = i; }).catch((e) => { if (path === p) error = String(e); });
  });

  async function pick() {
    const chosen = await open({ multiple: false, directory: false });
    if (typeof chosen === "string") {
      path = chosen;
      onchange?.();
    }
  }
  function clear() {
    path = "";
    onchange?.();
  }
</script>

<span class="file-picker">
  <button type="button" onclick={pick}>Escolher arquivo…</button>
  {#if path}
    <span class="file-meta" title={path}>
      {#if info}<strong>{info.name}</strong> · {formatBytes(info.size)}{:else if error}<span class="err">{error}</span>{:else}{path}{/if}
    </span>
    <button class="icon" type="button" onclick={clear} title="Remover arquivo">✕</button>
  {:else}
    <span class="muted">nenhum arquivo</span>
  {/if}
</span>
