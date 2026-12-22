// Tamanhos dos painéis e diálogos ajustados pelo usuário: limites, leitura e gravação.
// Ficam no armazenamento local do WebView, pois são preferências só desta tela.

export type DialogId = "import" | "export" | "diagnosis" | "preferences" | "form";
export type Size = { width: number; height: number };
export type Layout = {
  /** Largura da barra lateral, em px. */
  sidebar: number;
  /** Fração da altura ocupada pela requisição; o resto é da resposta. */
  builder: number;
  /** Diálogos redimensionados; os demais usam o tamanho automático. */
  dialogs: Partial<Record<DialogId, Size>>;
};

export const LAYOUT_KEY = "workbench.layout";
export const SIDEBAR = { initial: 300, min: 220, max: 700 };
/** Largura que sempre sobra para a requisição e a resposta. */
export const WORKAREA_MIN = 480;
export const BUILDER = { initial: 0.52, min: 200 };
export const RESPONSE_MIN = 160;
export const DIALOG_MIN: Size = { width: 360, height: 180 };
/** Margem mínima entre o diálogo e a borda da janela. */
export const DIALOG_MARGIN = 0.04;

const DIALOGS: DialogId[] = ["import", "export", "diagnosis", "preferences", "form"];

/** Limita `value` a [min, max]; se os limites se cruzam, o mínimo vence. */
export const clamp = (value: number, min: number, max: number) => Math.max(min, Math.min(max, value));

export const defaultLayout = (): Layout => ({ sidebar: SIDEBAR.initial, builder: BUILDER.initial, dialogs: {} });

const isPositive = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v) && v > 0;

/** Lê o layout gravado; qualquer campo ausente ou inválido volta ao padrão. */
export function parseLayout(raw: string | null): Layout {
  const layout = defaultLayout();
  let saved: unknown;
  try {
    saved = JSON.parse(raw ?? "null");
  } catch {
    return layout;
  }
  if (typeof saved !== "object" || saved === null) return layout;
  const { sidebar, builder, dialogs } = saved as Record<string, unknown>;
  if (isPositive(sidebar)) layout.sidebar = clamp(sidebar, SIDEBAR.min, SIDEBAR.max);
  if (isPositive(builder) && builder < 1) layout.builder = builder;
  if (typeof dialogs === "object" && dialogs !== null) {
    for (const id of DIALOGS) {
      const size = (dialogs as Record<string, Partial<Size> | null>)[id];
      if (isPositive(size?.width) && isPositive(size.height)) layout.dialogs[id] = { width: size.width, height: size.height };
    }
  }
  return layout;
}

/** Maior largura da barra lateral para a janela atual. */
export const sidebarMax = (windowWidth: number) => clamp(windowWidth - WORKAREA_MIN, SIDEBAR.min, SIDEBAR.max);

/** Altura da requisição, em px, dentro dos limites da área de trabalho. */
export const clampBuilder = (height: number, available: number) => clamp(height, BUILDER.min, available - RESPONSE_MIN);

/** Tamanho do diálogo limitado à janela; `top` é a distância dele até o topo. */
export function clampDialog(size: Size, window: Size, top: number): Size {
  return {
    width: Math.round(clamp(size.width, DIALOG_MIN.width, window.width * (1 - 2 * DIALOG_MARGIN))),
    height: Math.round(clamp(size.height, DIALOG_MIN.height, window.height * (1 - DIALOG_MARGIN) - top)),
  };
}
