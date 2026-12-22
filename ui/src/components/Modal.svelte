<!-- Diálogo com tamanho ajustável pelas bordas direita e inferior e pelo canto. -->
<script lang="ts">
  import type { Snippet } from "svelte";
  import { trackDrag } from "../lib/drag";
  import { layout, saveLayout } from "../lib/layout.svelte";
  import { clampDialog, type DialogId } from "../lib/layout";

  let { id, label, small = false, onclose, children }: {
    /** Identifica o diálogo na preferência de tamanho. */
    id: DialogId;
    label: string;
    small?: boolean;
    onclose: () => void;
    children: Snippet;
  } = $props();

  let frame: HTMLDivElement | undefined = $state();
  let innerWidth = $state(window.innerWidth);
  let innerHeight = $state(window.innerHeight);

  // O tamanho gravado é mantido; numa janela menor, só a exibição é limitada.
  const size = $derived.by(() => {
    const saved = layout.dialogs[id];
    return saved && clampDialog(saved, { width: innerWidth, height: innerHeight }, innerHeight * 0.06);
  });

  function start(e: PointerEvent, x: boolean, y: boolean) {
    if (!frame) return;
    const { width, height, top } = frame.getBoundingClientRect();
    trackDrag(
      e,
      (dx, dy) => {
        // O diálogo é centralizado: cresce para os dois lados, daí o dobro na largura.
        const next = { width: width + (x ? 2 * dx : 0), height: height + (y ? dy : 0) };
        layout.dialogs[id] = clampDialog(next, { width: innerWidth, height: innerHeight }, top);
      },
      saveLayout,
    );
  }

  function reset() {
    delete layout.dialogs[id];
    saveLayout();
  }
</script>

<svelte:window bind:innerWidth bind:innerHeight />

<div class="modal-backdrop" role="presentation" onclick={onclose}></div>
<div
  class="modal-frame"
  class:small
  role="dialog"
  aria-modal="true"
  aria-label={label}
  bind:this={frame}
  style:width={size && `${size.width}px`}
  style:height={size && `${size.height}px`}
>
  <div class="modal">{@render children()}</div>
  <div class="edge right" role="presentation" onpointerdown={(e) => start(e, true, false)} ondblclick={reset}></div>
  <div class="edge bottom" role="presentation" onpointerdown={(e) => start(e, false, true)} ondblclick={reset}></div>
  <div class="edge corner" role="presentation" title="Arraste para redimensionar; duplo clique restaura o padrão" onpointerdown={(e) => start(e, true, true)} ondblclick={reset}></div>
</div>

<style>
  .edge { position: absolute; touch-action: none; }
  .right { top: 10px; bottom: 16px; right: -4px; width: 8px; cursor: ew-resize; }
  .bottom { left: 10px; right: 16px; bottom: -4px; height: 8px; cursor: ns-resize; }
  .corner { right: 0; bottom: 0; width: 16px; height: 16px; cursor: nwse-resize; border-bottom-right-radius: 10px;
    background: linear-gradient(135deg, transparent 55%, var(--muted) 55% 62%, transparent 62% 74%, var(--muted) 74% 81%, transparent 81%); }
  .corner:hover, .corner:global(.dragging) { filter: brightness(1.6); }
</style>
