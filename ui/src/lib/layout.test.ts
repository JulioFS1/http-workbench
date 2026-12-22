import { describe, expect, it } from "vitest";
import { clampBuilder, clampDialog, defaultLayout, parseLayout, sidebarMax } from "./layout";

describe("layout", () => {
  it("usa o padrão sem dados gravados ou com dados corrompidos", () => {
    for (const raw of [null, "", "{", "[]", "3", '{"sidebar":"300","builder":2,"dialogs":{"import":{"width":-1,"height":5},"export":null}}'])
      expect(parseLayout(raw)).toEqual(defaultLayout());
  });

  it("recupera os tamanhos gravados e ignora diálogos desconhecidos", () => {
    const saved = { sidebar: 410, builder: 0.3, dialogs: { export: { width: 700, height: 500 } } };
    expect(parseLayout(JSON.stringify({ ...saved, dialogs: { ...saved.dialogs, outro: { width: 1, height: 1 } } }))).toEqual(saved);
    expect(parseLayout('{"sidebar":5000}').sidebar).toBe(700);
  });

  it("preserva espaço para os dois painéis", () => {
    expect(sidebarMax(900)).toBe(420);
    expect(sidebarMax(3000)).toBe(700);
    expect(clampBuilder(10, 800)).toBe(200);
    expect(clampBuilder(790, 800)).toBe(640);
  });

  it("mantém o diálogo dentro da janela", () => {
    const window = { width: 1000, height: 700 };
    expect(clampDialog({ width: 5000, height: 5000 }, window, 42)).toEqual({ width: 920, height: 630 });
    expect(clampDialog({ width: 1, height: 1 }, window, 42)).toEqual({ width: 360, height: 180 });
  });
});
