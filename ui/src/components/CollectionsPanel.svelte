<!-- Coleções, pastas e modelos salvos. Toda alteração passa pelo Rust (workbench-storage). -->
<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import { wb } from "../lib/state.svelte";
  import * as api from "../lib/api";
  import type { CollectionTree } from "../lib/bindings/CollectionTree";
  import type { Folder } from "../lib/bindings/Folder";
  import type { ModelSummary } from "../lib/bindings/ModelSummary";
  import { childFolders, folderModels, locations, locationValue, parseLocation } from "../lib/workspace";

  let query = $state("");
  let results = $state<ModelSummary[] | null>(null);
  let error = $state<string | null>(null);
  const collapsed = new SvelteSet<string>();

  $effect(() => {
    const q = query.trim();
    if (!q) {
      results = null;
      return;
    }
    const t = setTimeout(() => {
      api.searchModels(q).then((r) => (results = r), (e) => (error = api.errorText(e)));
    }, 150);
    return () => clearTimeout(t);
  });

  const toggle = (id: string) => (collapsed.has(id) ? collapsed.delete(id) : collapsed.add(id));
  const done = () => wb.afterTreeChange();

  function newCollection() {
    wb.dialog = {
      title: "Nova coleção",
      fields: [
        { key: "name", label: "Nome", kind: "text", value: "" },
        { key: "description", label: "Descrição", kind: "textarea", value: "" },
      ],
      confirm: "Criar",
      run: async (v) => {
        await api.createCollection(v.name ?? "", v.description ?? "");
        await done();
      },
    };
  }

  function editCollection(t: CollectionTree) {
    wb.dialog = {
      title: "Editar coleção",
      fields: [
        { key: "name", label: "Nome", kind: "text", value: t.collection.name },
        { key: "description", label: "Descrição", kind: "textarea", value: t.collection.description },
      ],
      confirm: "Salvar",
      run: async (v) => {
        await api.renameCollection(t.collection.id, v.name ?? "", v.description ?? "");
        await done();
      },
    };
  }

  function removeCollection(t: CollectionTree) {
    wb.dialog = {
      title: "Excluir coleção",
      message: `"${t.collection.name}" será excluída com ${t.folders.length} pasta(s) e ${t.models.length} modelo(s), incluindo as credenciais guardadas no cofre.`,
      fields: [],
      confirm: "Excluir",
      danger: true,
      run: async () => {
        await api.deleteCollection(t.collection.id);
        await done();
      },
    };
  }

  function newFolder(collectionId: string, parentId: string | null) {
    wb.dialog = {
      title: "Nova pasta",
      fields: [{ key: "name", label: "Nome", kind: "text", value: "" }],
      confirm: "Criar",
      run: async (v) => {
        await api.createFolder(collectionId, parentId, v.name ?? "");
        if (parentId) collapsed.delete(parentId);
        collapsed.delete(collectionId);
        await done();
      },
    };
  }

  function renameFolder(f: Folder) {
    wb.dialog = {
      title: "Renomear pasta",
      fields: [{ key: "name", label: "Nome", kind: "text", value: f.name }],
      confirm: "Salvar",
      run: async (v) => {
        await api.renameFolder(f.id, v.name ?? "");
        await done();
      },
    };
  }

  function removeFolder(f: Folder) {
    wb.dialog = {
      title: "Excluir pasta",
      message: `"${f.name}" será excluída com as subpastas e os modelos que contém, incluindo as credenciais guardadas no cofre.`,
      fields: [],
      confirm: "Excluir",
      danger: true,
      run: async () => {
        await api.deleteFolder(f.id);
        await done();
      },
    };
  }

  function editModel(m: ModelSummary) {
    wb.dialog = {
      title: "Renomear modelo",
      fields: [
        { key: "name", label: "Nome", kind: "text", value: m.name },
        { key: "description", label: "Descrição", kind: "textarea", value: m.description },
      ],
      confirm: "Salvar",
      run: async (v) => {
        await api.renameModel(m.id, v.name ?? "", v.description ?? "");
        await done();
      },
    };
  }

  function moveModel(m: ModelSummary) {
    wb.dialog = {
      title: `Mover "${m.name}"`,
      fields: [
        {
          key: "location",
          label: "Destino",
          kind: "select",
          value: locationValue(m),
          options: locations(wb.tree).map((l) => ({ value: locationValue(l), label: l.label })),
        },
      ],
      confirm: "Mover",
      run: async (v) => {
        const l = parseLocation(v.location ?? "");
        await api.moveModel(m.id, l.collection_id, l.folder_id);
        await done();
      },
    };
  }

  async function duplicate(m: ModelSummary) {
    error = null;
    try {
      const r = await api.duplicateModel(m.id);
      if (r.dropped_secrets.length) error = `Cópia criada sem as credenciais: ${r.dropped_secrets.join(", ")} (cofre indisponível).`;
      await done();
    } catch (e) {
      error = api.errorText(e);
    }
  }

  function removeModel(m: ModelSummary) {
    wb.dialog = {
      title: "Excluir modelo",
      message: `"${m.name}" e as credenciais dele no cofre serão excluídos. O histórico de execuções é mantido.`,
      fields: [],
      confirm: "Excluir",
      danger: true,
      run: async () => {
        await api.deleteModel(m.id);
        await done();
      },
    };
  }

  async function open(m: ModelSummary) {
    error = null;
    try {
      await wb.openModel(m.id);
    } catch (e) {
      error = api.errorText(e);
    }
  }
</script>

{#snippet model(m: ModelSummary, depth: number)}
  <div class="tree-row model" class:current={wb.loaded?.summary.id === m.id} style:padding-left="{depth * 14 + 6}px">
    <button class="tree-label" onclick={() => open(m)} title={m.description || m.url}>
      <span class="method-badge">{m.method}</span> {m.name}{#if wb.loaded?.summary.id === m.id && wb.dirty}<span class="dirty" title="Alterações não salvas"> ●</span>{/if}
    </button>
    <span class="row-actions">
      <button class="icon" onclick={() => duplicate(m)} title="Duplicar">⧉</button>
      <button class="icon" onclick={() => moveModel(m)} title="Mover">⇄</button>
      <button class="icon" onclick={() => editModel(m)} title="Renomear">✎</button>
      <button class="icon" onclick={() => removeModel(m)} title="Excluir">🗑</button>
    </span>
  </div>
{/snippet}

{#snippet folder(t: CollectionTree, f: Folder, depth: number)}
  <div class="tree-row" style:padding-left="{depth * 14 + 6}px">
    <button class="tree-label" onclick={() => toggle(f.id)}>{collapsed.has(f.id) ? "▸" : "▾"} 📁 {f.name}</button>
    <span class="row-actions">
      <button class="icon" onclick={() => newFolder(t.collection.id, f.id)} title="Nova subpasta">+</button>
      <button class="icon" onclick={() => renameFolder(f)} title="Renomear">✎</button>
      <button class="icon" onclick={() => removeFolder(f)} title="Excluir">🗑</button>
    </span>
  </div>
  {#if !collapsed.has(f.id)}
    {#each childFolders(t.folders, f.id) as sub (sub.id)}{@render folder(t, sub, depth + 1)}{/each}
    {#each folderModels(t.models, f.id) as m (m.id)}{@render model(m, depth + 1)}{/each}
  {/if}
{/snippet}

<div class="panel-tools">
  <input bind:value={query} placeholder="Buscar modelos" aria-label="Buscar modelos" spellcheck="false" />
  <button onclick={newCollection} title="Nova coleção">+ Coleção</button>
</div>
{#if error}<p class="err pad">{error}</p>{/if}

{#if results}
  {#each results as m (m.id)}
    <div class="search-hit">
      {@render model(m, 0)}
      <span class="muted path">{locations(wb.tree).find((l) => l.collection_id === m.collection_id && l.folder_id === m.folder_id)?.label ?? ""}</span>
    </div>
  {:else}
    <p class="muted pad">Nenhum modelo encontrado.</p>
  {/each}
{:else if wb.tree.length === 0}
  <p class="muted pad">Nenhuma coleção. Use "Salvar" no construtor ou crie uma coleção.</p>
{:else}
  {#each wb.tree as t (t.collection.id)}
    <div class="tree-row collection">
      <button class="tree-label" onclick={() => toggle(t.collection.id)} title={t.collection.description}>
        {collapsed.has(t.collection.id) ? "▸" : "▾"} {t.collection.name} <span class="muted">({t.models.length})</span>
      </button>
      <span class="row-actions">
        <button class="icon" onclick={() => newFolder(t.collection.id, null)} title="Nova pasta">+</button>
        <button class="icon" onclick={() => (wb.exporting = { kind: "collection", id: t.collection.id, name: t.collection.name })} title="Exportar coleção">⇩</button>
        <button class="icon" onclick={() => editCollection(t)} title="Editar">✎</button>
        <button class="icon" onclick={() => removeCollection(t)} title="Excluir">🗑</button>
      </span>
    </div>
    {#if !collapsed.has(t.collection.id)}
      {#each childFolders(t.folders, null) as f (f.id)}{@render folder(t, f, 1)}{/each}
      {#each folderModels(t.models, null) as m (m.id)}{@render model(m, 1)}{/each}
    {/if}
  {/each}
{/if}
