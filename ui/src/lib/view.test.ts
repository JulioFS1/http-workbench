import { describe, expect, it } from "vitest";
import type { JsonNode } from "./bindings/JsonNode";
import { ancestors, containersFrom, countNodes, flatten, searchTree } from "./jsonTree";
import { firstMatchAtLine, highlight, searchItems, searchLines, segments } from "./search";

const num = (raw: string): JsonNode => ({ type: "number", raw });
const str = (raw: string): JsonNode => ({ type: "string", raw, value: JSON.parse(raw) });
const tree: JsonNode = {
  type: "object",
  entries: [
    { key: "id", key_raw: '"id"', duplicate: false, value: num("12345678901234567890") },
    { key: "tags", key_raw: '"tags"', duplicate: false, value: { type: "array", items: [str('"a"'), str('"Beta"')] } },
    { key: "id", key_raw: '"id"', duplicate: true, value: { type: "null" } },
    { key: "vazio", key_raw: '"vazio"', duplicate: false, value: { type: "object", entries: [] } },
  ],
};

describe("árvore JSON", () => {
  it("achata com fechamentos, vírgulas e números originais", () => {
    const rows = flatten(tree, new Set());
    expect(rows.map((r) => `${"  ".repeat(r.depth)}${r.key ?? ""}:${r.text}${r.comma ? "," : ""}`)).toEqual([
      ":{",
      '  "id":12345678901234567890,',
      '  "tags":[',
      '    0:"a",',
      '    1:"Beta"',
      "  :],",
      '  "id":null,',
      '  "vazio":{}',
      ":}",
    ]);
    expect(rows[6]!.duplicate).toBe(true);
    const esc = flatten({ type: "string", raw: '"Jos\\u00e9"', value: "José" }, new Set());
    expect(esc[0]!.decoded).toBe("José");
    expect(rows[3]!.decoded).toBeNull();
  });

  it("recolhe contêineres", () => {
    const rows = flatten(tree, new Set(["$/1"]));
    expect(rows[2]).toMatchObject({ text: "[ … ]", open: false, size: 2, comma: true });
    expect(rows).toHaveLength(6);
    expect(flatten(tree, new Set(["$"]))).toHaveLength(1);
    expect(containersFrom(tree, 1)).toEqual(["$/1", "$/3"]);
    expect(countNodes(tree)).toBe(7);
  });

  it("busca em chaves e valores e expõe ancestrais", () => {
    expect(searchTree(tree, "beta")).toEqual([{ path: "$/1/1", field: "value" }]);
    expect(searchTree(tree, "id").map((m) => m.field)).toEqual(["key", "key"]);
    expect(searchTree(tree, "")).toEqual([]);
    expect(ancestors("$/1/1")).toEqual(["$", "$/1"]);
  });
});

describe("busca em texto", () => {
  it("encontra ocorrências e segmenta", () => {
    const lines = ["Abc abc", "x", "ABC"];
    const ms = searchLines(lines, "abc");
    expect(ms).toEqual([
      { line: 0, start: 0, end: 3 },
      { line: 0, start: 4, end: 7 },
      { line: 2, start: 0, end: 3 },
    ]);
    expect(firstMatchAtLine(ms, 1)).toBe(2);
    expect(segments(lines[0]!, 0, ms, 0)).toEqual([
      { text: "Abc", match: 0 },
      { text: " ", match: -1 },
      { text: "abc", match: 1 },
    ]);
    expect(segments("x", 1, ms, 2)).toEqual([{ text: "x", match: -1 }]);
    expect(searchLines(["aaaa"], "aa")).toHaveLength(2);
    expect(searchLines(["a".repeat(100)], "a", 5)).toHaveLength(5);
    expect(highlight("chave", "AV")).toEqual([
      { text: "ch", match: -1 },
      { text: "av", match: 0 },
      { text: "e", match: -1 },
    ]);
  });
});

describe("busca em PDF", () => {
  it("encontra trechos por página", () => {
    const pages = [["Fatura", "Total: R$ 10"], [], ["total geral"]];
    expect(searchItems(pages, "TOTAL")).toEqual([
      { page: 0, item: 1 },
      { page: 2, item: 0 },
    ]);
    expect(searchItems(pages, "")).toEqual([]);
  });
});
