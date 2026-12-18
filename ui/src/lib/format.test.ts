import { describe, expect, it } from "vitest";
import { formatBytes, formatMs, statusTone } from "./format";

describe("formatação", () => {
  it("bytes", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1,50 KB");
    expect(formatBytes(10 * 1024 * 1024)).toBe("10,0 MB");
  });
  it("tempo", () => {
    expect(formatMs(3.25)).toBe("3,3 ms");
    expect(formatMs(250)).toBe("250 ms");
    expect(formatMs(1500)).toBe("1,50 s");
  });
  it("categorias de status", () => {
    expect(statusTone(101)).toBe("info");
    expect(statusTone(204)).toBe("ok");
    expect(statusTone(302)).toBe("redirect");
    expect(statusTone(404)).toBe("client");
    expect(statusTone(503)).toBe("server");
    expect(statusTone(799)).toBe("unknown");
  });
});
