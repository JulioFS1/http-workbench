import { defaultLayout, LAYOUT_KEY, parseLayout, type Layout } from "./layout";

function read(): string | null {
  try {
    return localStorage.getItem(LAYOUT_KEY);
  } catch {
    return null; // sem armazenamento local, os tamanhos valem só para esta sessão
  }
}

export const layout = $state<Layout>(parseLayout(read()));

export function saveLayout() {
  try {
    localStorage.setItem(LAYOUT_KEY, JSON.stringify(layout));
  } catch {
    // idem: continua valendo até fechar o app
  }
}

export function resetLayout() {
  Object.assign(layout, defaultLayout());
  saveLayout();
}
