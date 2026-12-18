import { describe, expect, it } from "vitest";
import type { CollectionTree } from "./bindings/CollectionTree";
import { descendants, formatWhen, locations, locationValue, parseLocation, stableKey } from "./workspace";

const tree: CollectionTree[] = [
  {
    collection: { id: "c1", name: "API", description: "", created_at: 0, updated_at: 0 },
    folders: [
      { id: "f2", collection_id: "c1", parent_id: "f1", name: "Pedidos" },
      { id: "f1", collection_id: "c1", parent_id: null, name: "Loja" },
      { id: "f3", collection_id: "c1", parent_id: null, name: "Auth" },
    ],
    models: [],
  },
];

describe("workspace", () => {
  it("compara requisições independentemente da ordem das chaves", () => {
    expect(stableKey({ a: 1, b: { y: [1, { d: 1, c: 2 }], x: null } })).toBe(
      stableKey({ b: { x: null, y: [1, { c: 2, d: 1 }] }, a: 1 }),
    );
    expect(stableKey({ a: [1, 2] })).not.toBe(stableKey({ a: [2, 1] }));
  });

  it("lista coleções e pastas com o caminho completo", () => {
    expect(locations(tree).map((l) => l.label)).toEqual(["API", "API / Auth", "API / Loja", "API / Loja / Pedidos"]);
  });

  it("serializa destinos", () => {
    expect(parseLocation(locationValue({ collection_id: "c1", folder_id: null }))).toEqual({ collection_id: "c1", folder_id: null });
    expect(parseLocation("c1|f2")).toEqual({ collection_id: "c1", folder_id: "f2" });
  });

  it("encontra descendentes de uma pasta", () => {
    expect([...descendants(tree[0]!.folders, "f1")].sort()).toEqual(["f1", "f2"]);
  });

  it("formata datas", () => {
    const d = new Date(2026, 11, 18, 9, 5).getTime();
    expect(formatWhen(d, d)).toBe("18/12 09:05");
    expect(formatWhen(d, new Date(2027, 0, 1).getTime())).toBe("18/12/2026 09:05");
  });
});
