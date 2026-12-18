// Utilidades de exibição para coleções, modelos e histórico (sem regras de negócio:
// persistência, segredos e variáveis ficam no Rust).
import type { CollectionTree } from "./bindings/CollectionTree";
import type { Folder } from "./bindings/Folder";
import type { ModelSummary } from "./bindings/ModelSummary";

/**
 * Serialização estável (chaves ordenadas) para comparar a requisição do construtor
 * com a do modelo carregado e indicar alterações não salvas.
 */
export function stableKey(value: unknown): string {
  return JSON.stringify(value, (_k, v: unknown) => {
    if (v && typeof v === "object" && !Array.isArray(v)) {
      return Object.fromEntries(Object.entries(v as Record<string, unknown>).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)));
    }
    return v;
  });
}

/** Um destino possível para salvar ou mover um modelo. */
export interface Location {
  collection_id: string;
  folder_id: string | null;
  label: string;
}

/** Valor serializado de um destino, para uso em `<select>`. */
export const locationValue = (l: { collection_id: string; folder_id: string | null }) =>
  `${l.collection_id}|${l.folder_id ?? ""}`;

export function parseLocation(v: string): { collection_id: string; folder_id: string | null } {
  const [c = "", f = ""] = v.split("|");
  return { collection_id: c, folder_id: f || null };
}

/** Todas as coleções e pastas (com o caminho completo), em ordem de árvore. */
export function locations(tree: CollectionTree[]): Location[] {
  const out: Location[] = [];
  for (const t of tree) {
    out.push({ collection_id: t.collection.id, folder_id: null, label: t.collection.name });
    const walk = (parent: string | null, prefix: string) => {
      for (const f of childFolders(t.folders, parent)) {
        const label = `${prefix} / ${f.name}`;
        out.push({ collection_id: t.collection.id, folder_id: f.id, label });
        walk(f.id, label);
      }
    };
    walk(null, t.collection.name);
  }
  return out;
}

export function childFolders(folders: Folder[], parent: string | null): Folder[] {
  return folders.filter((f) => f.parent_id === parent).sort((a, b) => a.name.localeCompare(b.name, "pt-BR"));
}

export function folderModels(models: ModelSummary[], folder: string | null): ModelSummary[] {
  return models.filter((m) => m.folder_id === folder).sort((a, b) => a.name.localeCompare(b.name, "pt-BR"));
}

/** Pastas abaixo de `id` (inclusive), para não oferecer mover uma pasta para dentro de si. */
export function descendants(folders: Folder[], id: string): Set<string> {
  const out = new Set([id]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const f of folders) {
      if (f.parent_id && out.has(f.parent_id) && !out.has(f.id)) {
        out.add(f.id);
        grew = true;
      }
    }
  }
  return out;
}

/** Data e hora local curtas (dd/mm hh:mm, com o ano se for outro). */
export function formatWhen(ms: number, now = Date.now()): string {
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, "0");
  const sameYear = d.getFullYear() === new Date(now).getFullYear();
  const date = `${pad(d.getDate())}/${pad(d.getMonth() + 1)}${sameYear ? "" : `/${d.getFullYear()}`}`;
  return `${date} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}
