// Utilidades de exibição (sem regras de negócio).

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(v < 10 ? 2 : 1).replace(".", ",")} ${units[i]}`;
}

export function formatMs(ms: number): string {
  if (ms < 1000) return `${ms.toFixed(ms < 10 ? 1 : 0).replace(".", ",")} ms`;
  return `${(ms / 1000).toFixed(2).replace(".", ",")} s`;
}

export type StatusTone = "info" | "ok" | "redirect" | "client" | "server" | "unknown";

export function statusTone(status: number): StatusTone {
  if (status >= 100 && status < 200) return "info";
  if (status < 300 && status >= 200) return "ok";
  if (status < 400 && status >= 300) return "redirect";
  if (status < 500 && status >= 400) return "client";
  if (status < 600 && status >= 500) return "server";
  return "unknown";
}

export function newExecutionId(): string {
  return globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random().toString(16).slice(2)}`;
}
