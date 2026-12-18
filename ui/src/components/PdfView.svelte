<script lang="ts">
  // Visualizador de PDF com pdf.js. As páginas são desenhadas em canvas quando
  // entram na área visível; a camada de texto permite selecionar e buscar.
  // Scripts de PDF (AcroForm/XFA JavaScript) não são executados: o pdf.js só os
  // roda no visualizador completo com "scripting", que não é usado aqui. O pdf.js
  // 6.x não gera código com eval/new Function; XFA fica desligado.
  import { onDestroy } from "svelte";
  import * as pdfjs from "pdfjs-dist";
  import type { PDFDocumentProxy, PDFPageProxy } from "pdfjs-dist";
  import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
  import * as api from "../lib/api";
  import { searchItems, type ItemMatch } from "../lib/search";

  pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;

  let { executionId, query = "", current = 0, count = $bindable(0) }: { executionId: string; query?: string; current?: number; count?: number } = $props();

  type PageInfo = { width: number; height: number };
  let doc: PDFDocumentProxy | null = null;
  let task: ReturnType<typeof pdfjs.getDocument> | null = null;
  let pages = $state<PageInfo[]>([]);
  let texts = $state<string[][]>([]);
  let error = $state<string | null>(null);
  let loading = $state(true);
  let zoom = $state(1.25);
  let container: HTMLDivElement | undefined = $state();
  const pageEls: HTMLDivElement[] = [];
  const rendered = new Map<number, { zoom: number; divs: HTMLElement[] }>();
  let observer: IntersectionObserver | null = null;
  /** Ocorrência à qual rolar assim que sua página estiver desenhada. */
  let pendingScroll: ItemMatch | null = null;

  const matches = $derived(searchItems(texts, query));
  $effect(() => {
    count = matches.length;
  });

  async function load(id: string) {
    loading = true;
    error = null;
    pages = [];
    texts = [];
    rendered.clear();
    try {
      const data = new Uint8Array(await api.pdfBytes(id));
      task = pdfjs.getDocument({
        data,
        enableXfa: false,
        cMapUrl: "/pdfjs/cmaps/",
        cMapPacked: true,
        standardFontDataUrl: "/pdfjs/standard_fonts/",
        wasmUrl: "/pdfjs/wasm/",
        iccUrl: "/pdfjs/iccs/",
      });
      doc = await task.promise;
      const infos: PageInfo[] = [];
      const allTexts: string[][] = [];
      for (let n = 1; n <= doc.numPages; n++) {
        const page = await doc.getPage(n);
        const vp = page.getViewport({ scale: 1 });
        infos.push({ width: vp.width, height: vp.height });
        const tc = await page.getTextContent();
        allTexts.push(tc.items.map((it) => ("str" in it ? it.str : "")));
      }
      pages = infos;
      texts = allTexts;
    } catch (e) {
      error = e instanceof Error ? `Não foi possível abrir o PDF: ${e.message}` : String(e);
    } finally {
      loading = false;
    }
  }

  async function renderPage(index: number) {
    const el = pageEls[index];
    if (!doc || !el) return;
    const done = rendered.get(index);
    if (done && done.zoom === zoom) return;
    const z = zoom;
    rendered.set(index, { zoom: z, divs: [] });
    const page: PDFPageProxy = await doc.getPage(index + 1);
    const viewport = page.getViewport({ scale: z });
    const ratio = window.devicePixelRatio || 1;
    const canvas = document.createElement("canvas");
    canvas.width = Math.floor(viewport.width * ratio);
    canvas.height = Math.floor(viewport.height * ratio);
    canvas.style.width = `${viewport.width}px`;
    canvas.style.height = `${viewport.height}px`;
    await page.render({ canvas, viewport, transform: ratio !== 1 ? [ratio, 0, 0, ratio, 0, 0] : undefined }).promise;
    const textDiv = document.createElement("div");
    textDiv.className = "textLayer";
    const layer = new pdfjs.TextLayer({ textContentSource: page.streamTextContent(), container: textDiv, viewport });
    await layer.render();
    if (rendered.get(index)?.zoom !== z) return; // o zoom mudou durante o desenho
    el.replaceChildren(canvas, textDiv);
    rendered.set(index, { zoom: z, divs: layer.textDivs });
    markMatches(index);
  }

  function markMatches(index: number) {
    const divs = rendered.get(index)?.divs ?? [];
    for (const d of divs) d.classList.remove("hit", "current");
    matches.forEach((m, k) => {
      if (m.page !== index) return;
      const d = divs[m.item];
      d?.classList.add("hit");
      if (k === current) d?.classList.add("current");
    });
    if (pendingScroll?.page === index) {
      const d = divs[pendingScroll.item];
      if (d) {
        d.scrollIntoView({ block: "center" });
        pendingScroll = null;
      }
    }
  }

  function observe() {
    observer?.disconnect();
    observer = new IntersectionObserver(
      (entries) => {
        for (const e of entries) if (e.isIntersecting) renderPage(Number((e.target as HTMLElement).dataset.index));
      },
      { root: container, rootMargin: "600px 0px" },
    );
    pageEls.forEach((el) => el && observer?.observe(el));
  }

  $effect(() => {
    load(executionId);
  });

  // Novas páginas ou novo zoom: redesenha as visíveis.
  $effect(() => {
    void zoom;
    if (pages.length) queueMicrotask(observe);
  });

  // Busca: destaca e rola até a ocorrência atual.
  $effect(() => {
    void matches;
    const m = matches[current];
    pendingScroll = m ?? null;
    // Leva a página para a área visível (o observer a desenha); markMatches rola
    // até o trecho exato quando ele existir.
    if (m && !rendered.get(m.page)?.divs.length) pageEls[m.page]?.scrollIntoView({ block: "start" });
    for (const i of rendered.keys()) markMatches(i);
  });

  onDestroy(() => {
    observer?.disconnect();
    task?.destroy();
  });
</script>

<div class="pdf">
  <div class="pdf-tools">
    <button class="icon" onclick={() => (zoom = Math.max(0.5, +(zoom - 0.25).toFixed(2)))} title="Diminuir">−</button>
    <span class="muted">{Math.round(zoom * 100)}%</span>
    <button class="icon" onclick={() => (zoom = Math.min(4, +(zoom + 0.25).toFixed(2)))} title="Aumentar">+</button>
    {#if pages.length}<span class="muted">{pages.length} página(s)</span>{/if}
  </div>
  {#if loading}
    <p class="hint">Abrindo PDF…</p>
  {:else if error}
    <p class="warn-inline">{error}</p>
  {/if}
  <div class="pages" bind:this={container}>
    {#each pages as p, i (i)}
      <div class="page" data-index={i} bind:this={pageEls[i]} style:width="{p.width * zoom}px" style:height="{p.height * zoom}px" style:--total-scale-factor={zoom}></div>
    {/each}
  </div>
</div>

<style>
  .pdf { display: flex; flex-direction: column; flex: 1; min-height: 0; }
  .pdf-tools { display: flex; gap: 8px; align-items: center; padding: 4px 0 6px; font-size: 12.5px; }
  .pages { flex: 1; min-height: 0; overflow: auto; background: #3a4256; padding: 12px; display: flex; flex-direction: column; align-items: center; gap: 12px; border-radius: var(--radius); }
  .page { position: relative; background: white; box-shadow: 0 1px 4px rgba(0, 0, 0, .5); flex: none; }
  .page :global(canvas) { display: block; }
  .page :global(.textLayer) { position: absolute; inset: 0; overflow: hidden; line-height: 1; opacity: 1; transform-origin: 0 0; z-index: 0;
    --min-font-size: 1; --text-scale-factor: calc(var(--total-scale-factor) * var(--min-font-size)); --min-font-size-inv: calc(1 / var(--min-font-size)); }
  .page :global(.textLayer span), .page :global(.textLayer br) { color: transparent; position: absolute; white-space: pre; cursor: text; transform-origin: 0% 0%; }
  .page :global(.textLayer > :not(.markedContent)), .page :global(.textLayer .markedContent span:not(.markedContent)) {
    z-index: 1; --font-height: 0; font-size: calc(var(--text-scale-factor) * var(--font-height));
    --scale-x: 1; --rotate: 0deg; transform: rotate(var(--rotate)) scaleX(var(--scale-x)) scale(var(--min-font-size-inv)); }
  .page :global(.textLayer .markedContent) { display: contents; }
  .page :global(.textLayer ::selection) { background: rgba(0, 100, 255, .3); }
  .page :global(.textLayer .hit) { background: rgba(250, 204, 21, .45); }
  .page :global(.textLayer .current) { background: rgba(249, 115, 22, .75); }
</style>
