// Busca em texto para as visualizações Raw/Pretty/Hex. Apenas apresentação.

export interface TextMatch {
  line: number;
  start: number;
  end: number;
}

/** Ocorrências de `query` (sem diferenciar maiúsculas), linha a linha, até `limit`. */
export function searchLines(lines: readonly string[], query: string, limit = 10_000): TextMatch[] {
  const q = query.toLowerCase();
  if (!q) return [];
  const out: TextMatch[] = [];
  for (let line = 0; line < lines.length && out.length < limit; line++) {
    const l = (lines[line] ?? "").toLowerCase();
    let from = 0;
    for (;;) {
      const i = l.indexOf(q, from);
      if (i < 0 || out.length >= limit) break;
      out.push({ line, start: i, end: i + q.length });
      from = i + q.length;
    }
  }
  return out;
}

export interface Segment {
  text: string;
  /** -1 = sem destaque; senão, índice global da ocorrência. */
  match: number;
}

/** Divide uma linha em trechos com e sem destaque. `matches` deve estar ordenado. */
export function segments(text: string, line: number, matches: readonly TextMatch[], firstIndex: number): Segment[] {
  const out: Segment[] = [];
  let pos = 0;
  for (let k = firstIndex; k < matches.length; k++) {
    const m = matches[k]!;
    if (m.line !== line) break;
    if (m.start > pos) out.push({ text: text.slice(pos, m.start), match: -1 });
    out.push({ text: text.slice(m.start, m.end), match: k });
    pos = m.end;
  }
  if (pos < text.length || out.length === 0) out.push({ text: text.slice(pos), match: -1 });
  return out;
}

/** Índice da primeira ocorrência na linha `line` (busca binária), ou matches.length. */
export function firstMatchAtLine(matches: readonly TextMatch[], line: number): number {
  let lo = 0;
  let hi = matches.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (matches[mid]!.line < line) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** Divide um texto em trechos destacando `query` (para células e linhas avulsas). */
export function highlight(text: string, query: string): Segment[] {
  const ms = searchLines([text], query);
  return segments(text, 0, ms, 0);
}

export interface ItemMatch {
  page: number;
  item: number;
}

/**
 * Procura `query` nos trechos de texto de cada página (como o pdf.js os extrai).
 * Cada trecho com ocorrência conta uma vez.
 */
export function searchItems(pages: readonly (readonly string[])[], query: string, limit = 10_000): ItemMatch[] {
  const q = query.toLowerCase();
  if (!q) return [];
  const out: ItemMatch[] = [];
  pages.forEach((items, page) => {
    items.forEach((text, item) => {
      if (out.length < limit && text.toLowerCase().includes(q)) out.push({ page, item });
    });
  });
  return out;
}
