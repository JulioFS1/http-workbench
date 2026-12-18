<script lang="ts">
  // Texto com números de linha, destaque de busca e rolagem até a ocorrência atual.
  import VirtualList from "./VirtualList.svelte";
  import { firstMatchAtLine, searchLines, segments } from "../lib/search";

  let { text, query = "", current = 0, count = $bindable(0) }: { text: string; query?: string; current?: number; count?: number } = $props();

  let list: VirtualList | undefined = $state();
  // O \r de finais CRLF não é exibido, mas o texto original fica intacto para cópia.
  const lines = $derived(text.split("\n").map((l) => (l.endsWith("\r") ? l.slice(0, -1) : l)));
  const matches = $derived(searchLines(lines, query));
  const gutter = $derived(String(lines.length).length);

  $effect(() => {
    count = matches.length;
  });
  $effect(() => {
    const m = matches[current];
    if (m) list?.scrollToIndex(m.line);
  });
</script>

<div class="text-view mono">
  <VirtualList bind:this={list} count={lines.length}>
    {#snippet row(i)}
      <span class="ln">{String(i + 1).padStart(gutter)}</span>{#each segments(lines[i] ?? "", i, matches, firstMatchAtLine(matches, i)) as s, k (k)}{#if s.match < 0}{s.text}{:else}<mark class:current={s.match === current}>{s.text}</mark>{/if}{/each}
    {/snippet}
  </VirtualList>
</div>

<style>
  .text-view { height: 100%; min-height: 0; background: var(--panel-2); border: 1px solid var(--border); border-radius: var(--radius); padding: 4px 0; }
  .ln { display: inline-block; color: var(--muted); opacity: .6; padding: 0 10px 0 8px; user-select: none; }
</style>
