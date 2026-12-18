<script lang="ts">
  // Árvore JSON expansível. Os valores aparecem como vieram (números sem perda de
  // precisão, strings com seus escapes); chaves duplicadas são sinalizadas.
  import { tick } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import VirtualList from "./VirtualList.svelte";
  import type { JsonNode } from "../lib/bindings/JsonNode";
  import { ancestors, containersFrom, countNodes, flatten, searchTree } from "../lib/jsonTree";
  import { highlight } from "../lib/search";

  let { root, query = "", current = 0, count = $bindable(0) }: { root: JsonNode; query?: string; current?: number; count?: number } = $props();

  /** Acima disso, a árvore abre recolhida a partir do 2º nível. */
  const AUTO_EXPAND_NODES = 2000;

  let list: VirtualList | undefined = $state();
  const collapsed = new SvelteSet<string>();

  $effect.pre(() => {
    collapsed.clear();
    if (countNodes(root) > AUTO_EXPAND_NODES) for (const p of containersFrom(root, 2)) collapsed.add(p);
  });

  const rows = $derived(flatten(root, collapsed));
  const matches = $derived(searchTree(root, query));
  const byPath = $derived.by(() => {
    const m = new Map<string, { key: number; value: number }>();
    matches.forEach((x, i) => {
      const e = m.get(x.path) ?? { key: -1, value: -1 };
      e[x.field] = i;
      m.set(x.path, e);
    });
    return m;
  });

  $effect(() => {
    count = matches.length;
  });

  $effect(() => {
    const m = matches[current];
    if (!m) return;
    for (const a of ancestors(m.path)) collapsed.delete(a);
    tick().then(() => {
      const idx = rows.findIndex((r) => r.path === m.path);
      if (idx >= 0) list?.scrollToIndex(idx);
    });
  });

  function toggle(path: string) {
    if (collapsed.has(path)) collapsed.delete(path);
    else collapsed.add(path);
  }

  export function expandAll() {
    collapsed.clear();
  }

  export function collapseAll() {
    collapsed.clear();
    for (const p of containersFrom(root, 1)) collapsed.add(p);
  }
</script>

{#snippet marked(text: string, matchIndex: number)}{#if matchIndex < 0}{text}{:else}{#each highlight(text, query) as s, k (k)}{#if s.match < 0}{s.text}{:else}<mark class:current={matchIndex === current}>{s.text}</mark>{/if}{/each}{/if}{/snippet}

<div class="tree mono">
  <VirtualList bind:this={list} count={rows.length}>
    {#snippet row(i)}
      {@const r = rows[i]!}
      {@const hit = byPath.get(r.path)}
      <span class="indent">{"  ".repeat(r.depth)}</span>{#if (r.kind === "object" || r.kind === "array") && r.size > 0}<button class="toggle" onclick={() => toggle(r.path)} aria-label={r.open ? "Recolher" : "Expandir"}>{r.open ? "▾" : "▸"}</button>{:else}<span class="toggle-space"> </span>{/if}{#if r.key !== null}<span class={r.keyIsIndex ? "idx" : "key"}>{@render marked(r.key, hit?.key ?? -1)}</span><span class="punct">{": "}</span>{/if}<span class="v {r.kind}">{@render marked(r.text, hit?.value ?? -1)}</span>{#if r.decoded !== null}<span class="decoded" title="Texto decodificado (os escapes foram interpretados)">{" → "}{r.decoded}</span>{/if}{#if !r.open && r.size > 0}<span class="muted">{" "}{r.size} {r.kind === "object" ? (r.size === 1 ? "chave" : "chaves") : r.size === 1 ? "item" : "itens"}</span>{/if}{#if r.comma}<span class="punct">,</span>{/if}{#if r.duplicate}<span class="dup" title="Esta chave já apareceu antes neste objeto. Muitos interpretadores ficam só com o último valor.">chave duplicada</span>{/if}
    {/snippet}
  </VirtualList>
</div>

<style>
  .tree { height: 100%; min-height: 0; background: var(--panel-2); border: 1px solid var(--border); border-radius: var(--radius); padding: 4px 8px; }
  .toggle { background: none; border: none; padding: 0; width: 16px; color: var(--muted); font-size: 11px; line-height: inherit; }
  .toggle:hover { color: var(--text); }
  .toggle-space { display: inline-block; width: 16px; }
  .key { color: var(--accent); }
  .idx { color: var(--muted); }
  .punct { color: var(--muted); }
  .v.string { color: #fbbf24; }
  .v.number { color: #93c5fd; }
  .v.bool { color: #c084fc; }
  .v.null { color: var(--muted); font-style: italic; }
  .v.object, .v.array, .v.close { color: var(--text); }
  .decoded { color: var(--muted); }
  .dup { margin-left: 8px; font-size: 11px; color: var(--warn); border: 1px solid var(--warn); border-radius: 4px; padding: 0 4px; }
</style>
