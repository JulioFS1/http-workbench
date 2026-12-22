<!-- Divisória arrastável entre dois painéis. Setas do teclado ajustam; duplo clique restaura. -->
<script lang="ts">
  import { trackDrag } from "../lib/drag";

  let { axis, label, value, min, max, onresize, oncommit, onreset }: {
    /** "x": painéis lado a lado; "y": um sobre o outro. */
    axis: "x" | "y";
    label: string;
    /** Tamanho atual do primeiro painel e seus limites, em px. */
    value: number;
    min: number;
    max: number;
    onresize: (px: number) => void;
    oncommit: () => void;
    onreset: () => void;
  } = $props();

  const STEP = 20;

  function start(e: PointerEvent) {
    const initial = value;
    trackDrag(e, (dx, dy) => onresize(initial + (axis === "x" ? dx : dy)), oncommit);
  }

  function onKey(e: KeyboardEvent) {
    const [less, more] = axis === "x" ? ["ArrowLeft", "ArrowRight"] : ["ArrowUp", "ArrowDown"];
    if (e.key === less) onresize(value - STEP);
    else if (e.key === more) onresize(value + STEP);
    else if (e.key === "Home") onresize(min);
    else if (e.key === "End") onresize(max);
    else return;
    e.preventDefault();
    oncommit();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
  class="splitter {axis}"
  role="separator"
  tabindex="0"
  aria-label={label}
  aria-orientation={axis === "x" ? "vertical" : "horizontal"}
  aria-valuenow={Math.round(value)}
  aria-valuemin={Math.round(min)}
  aria-valuemax={Math.round(max)}
  title="Arraste para redimensionar; duplo clique restaura o padrão"
  onpointerdown={start}
  onkeydown={onKey}
  ondblclick={onreset}
></div>

<style>
  .splitter { flex: none; position: relative; z-index: 2; touch-action: none; background: var(--border); }
  .splitter.x { width: 1px; cursor: col-resize; }
  .splitter.y { height: 1px; cursor: row-resize; }
  /* Área de clique maior que a linha visível. */
  .splitter::after { content: ""; position: absolute; }
  .splitter.x::after { inset: 0 -4px; }
  .splitter.y::after { inset: -4px 0; }
  .splitter:hover::after, .splitter:focus-visible::after, .splitter:global(.dragging)::after { background: var(--accent); opacity: .55; }
  .splitter:focus { outline: none; }
</style>
