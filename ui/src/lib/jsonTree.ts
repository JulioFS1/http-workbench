// Achata a árvore JSON (montada no Rust, fiel ao texto recebido) em linhas para
// exibição virtualizada, e procura texto nela. Apenas apresentação.
import type { JsonNode } from "./bindings/JsonNode";

export type RowKind = "object" | "array" | "string" | "number" | "bool" | "null" | "close";

export interface TreeRow {
  /** Caminho estável: "$", "$/0", "$/0/3"… (posição, não chave, para suportar chaves duplicadas). */
  path: string;
  depth: number;
  /** Chave do objeto (texto original, com aspas) ou índice do array; null na raiz e no fechamento. */
  key: string | null;
  keyIsIndex: boolean;
  duplicate: boolean;
  kind: RowKind;
  /** Texto do valor: original para escalares; abertura/resumo para contêineres. */
  text: string;
  /** Para contêineres: se está expandido. */
  open: boolean;
  /** Para contêineres: número de filhos. */
  size: number;
  /** Para strings com escapes: o texto decodificado; senão null. */
  decoded: string | null;
  /** Se a linha é seguida de vírgula (como no JSON). */
  comma: boolean;
}

function scalarText(n: JsonNode): string {
  switch (n.type) {
    case "string":
    case "number":
      return n.raw;
    case "bool":
      return String(n.value);
    case "null":
      return "null";
    default:
      return "";
  }
}

/** Linhas visíveis, respeitando os contêineres recolhidos. */
export function flatten(root: JsonNode, collapsed: ReadonlySet<string>): TreeRow[] {
  const rows: TreeRow[] = [];
  const walk = (n: JsonNode, path: string, depth: number, key: string | null, keyIsIndex: boolean, duplicate: boolean, comma: boolean) => {
    if (n.type === "object" || n.type === "array") {
      const children: { node: JsonNode; key: string; isIndex: boolean; dup: boolean }[] =
        n.type === "object"
          ? n.entries.map((e) => ({ node: e.value, key: e.key_raw, isIndex: false, dup: e.duplicate }))
          : n.items.map((it, i) => ({ node: it, key: String(i), isIndex: true, dup: false }));
      const [o, c] = n.type === "object" ? ["{", "}"] : ["[", "]"];
      const open = children.length > 0 && !collapsed.has(path);
      rows.push({
        path, depth, key, keyIsIndex, duplicate, kind: n.type, open, size: children.length,
        text: open ? o : `${o}${children.length ? " … " : ""}${c}`, comma: !open && comma, decoded: null,
      });
      if (open) {
        children.forEach((ch, i) => walk(ch.node, `${path}/${i}`, depth + 1, ch.key, ch.isIndex, ch.dup, i < children.length - 1));
        rows.push({ path: `${path}#end`, depth, key: null, keyIsIndex: false, duplicate: false, kind: "close", text: c, open: false, size: 0, comma, decoded: null });
      }
      return;
    }
    const decoded = n.type === "string" && n.raw.includes("\\") ? n.value : null;
    rows.push({ path, depth, key, keyIsIndex, duplicate, kind: n.type, text: scalarText(n), open: false, size: 0, comma, decoded });
  };
  walk(root, "$", 0, null, false, false, false);
  return rows;
}

/** Caminhos de todos os contêineres a partir de `minDepth` (para recolher por padrão). */
export function containersFrom(root: JsonNode, minDepth: number): string[] {
  const out: string[] = [];
  const walk = (n: JsonNode, path: string, depth: number) => {
    if (n.type !== "object" && n.type !== "array") return;
    if (depth >= minDepth) out.push(path);
    const kids = n.type === "object" ? n.entries.map((e) => e.value) : n.items;
    kids.forEach((k, i) => walk(k, `${path}/${i}`, depth + 1));
  };
  walk(root, "$", 0);
  return out;
}

export function countNodes(root: JsonNode): number {
  if (root.type === "object") return 1 + root.entries.reduce((s, e) => s + countNodes(e.value), 0);
  if (root.type === "array") return 1 + root.items.reduce((s, i) => s + countNodes(i), 0);
  return 1;
}

/** Caminhos dos ancestrais de `path` (para expandi-los ao navegar até uma ocorrência). */
export function ancestors(path: string): string[] {
  const parts = path.split("/");
  const out: string[] = [];
  for (let i = 1; i < parts.length; i++) out.push(parts.slice(0, i).join("/"));
  return out;
}

export interface TreeMatch {
  path: string;
  /** Onde o texto foi encontrado. */
  field: "key" | "value";
}

/** Procura `query` (sem diferenciar maiúsculas) nas chaves e valores escalares, na ordem do documento. */
export function searchTree(root: JsonNode, query: string, limit = 10_000): TreeMatch[] {
  const q = query.toLowerCase();
  if (!q) return [];
  const out: TreeMatch[] = [];
  for (const row of flatten(root, new Set())) {
    if (out.length >= limit) break;
    if (row.kind === "close") continue;
    if (row.key !== null && !row.keyIsIndex && row.key.toLowerCase().includes(q)) out.push({ path: row.path, field: "key" });
    const scalar = row.kind !== "object" && row.kind !== "array";
    if (scalar && row.text.toLowerCase().includes(q)) out.push({ path: row.path, field: "value" });
  }
  return out;
}
