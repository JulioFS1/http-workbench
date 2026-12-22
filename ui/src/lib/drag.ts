/**
 * Acompanha um arraste iniciado em `e`, informando o deslocamento desde o início.
 * O ponteiro fica capturado, então o arraste continua sobre iframes e fora da janela.
 */
export function trackDrag(e: PointerEvent, onMove: (dx: number, dy: number) => void, onEnd: () => void) {
  if (e.button !== 0) return;
  e.preventDefault();
  const el = e.currentTarget as HTMLElement;
  const { clientX, clientY, pointerId } = e;
  const move = (m: PointerEvent) => onMove(m.clientX - clientX, m.clientY - clientY);
  const end = () => {
    el.removeEventListener("pointermove", move);
    el.removeEventListener("lostpointercapture", end);
    el.classList.remove("dragging");
    onEnd();
  };
  el.setPointerCapture(pointerId);
  el.classList.add("dragging");
  el.addEventListener("pointermove", move);
  // Disparado ao soltar, ao cancelar e se a captura for perdida.
  el.addEventListener("lostpointercapture", end);
}
