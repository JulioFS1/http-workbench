// Copia os recursos do pdf.js (mapas de caracteres, fontes padrão, decodificadores
// WASM e perfis ICC) para ui/public/pdfjs, de onde o app os serve localmente.
// Nada é baixado da internet em tempo de execução.
import { cpSync, existsSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const src = join(root, "node_modules", "pdfjs-dist");
const dest = join(root, "ui", "public", "pdfjs");
if (!existsSync(src)) throw new Error("pdfjs-dist não instalado; rode npm install.");
mkdirSync(dest, { recursive: true });
for (const dir of ["cmaps", "standard_fonts", "wasm", "iccs"]) {
  cpSync(join(src, dir), join(dest, dir), { recursive: true });
}
