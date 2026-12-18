<script lang="ts">
  // Lista virtualizada de linhas de altura fixa: só as linhas visíveis vão para o
  // DOM, o que mantém corpos grandes (centenas de milhares de linhas) fluidos.
  import type { Snippet } from "svelte";

  let { count, rowHeight = 20, row }: { count: number; rowHeight?: number; row: Snippet<[number]> } = $props();

  let viewport: HTMLDivElement | undefined = $state();
  let scrollTop = $state(0);
  let height = $state(400);
  const overscan = 30;

  const first = $derived(Math.max(0, Math.floor(scrollTop / rowHeight) - overscan));
  const last = $derived(Math.min(count, Math.ceil((scrollTop + height) / rowHeight) + overscan));
  const indices = $derived(Array.from({ length: Math.max(0, last - first) }, (_, k) => first + k));

  /** Rola até a linha `i`, centralizando-a se estiver fora da área visível. */
  export function scrollToIndex(i: number) {
    if (!viewport) return;
    const top = i * rowHeight;
    if (top < viewport.scrollTop || top + rowHeight > viewport.scrollTop + viewport.clientHeight) {
      viewport.scrollTop = Math.max(0, top - viewport.clientHeight / 2);
      scrollTop = viewport.scrollTop;
    }
  }
</script>

<div class="vlist" bind:this={viewport} bind:clientHeight={height} onscroll={() => (scrollTop = viewport?.scrollTop ?? 0)}>
  <div class="vspace" style:height="{count * rowHeight}px">
    <div class="vwindow" style:top="{first * rowHeight}px">
      {#each indices as i (i)}
        <div class="vrow" style:height="{rowHeight}px" style:line-height="{rowHeight}px">{@render row(i)}</div>
      {/each}
    </div>
  </div>
</div>

<style>
  .vlist { overflow: auto; height: 100%; min-height: 0; }
  .vspace { position: relative; min-width: max-content; }
  .vwindow { position: absolute; left: 0; min-width: 100%; }
  .vrow { white-space: pre; }
</style>
