// Gera THIRD_PARTY_NOTICES.txt: dependências Rust (só as que entram no
// binário Linux) e JS (só as de produção), com versão e licença.
// Uso: node scripts/third-party.mjs   (rodar após mudar dependências)
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";

const root = new URL("..", import.meta.url).pathname;
const run = (cmd, args) => execFileSync(cmd, args, { cwd: root, encoding: "utf8", maxBuffer: 64 << 20 });

const meta = JSON.parse(run("cargo", ["metadata", "--format-version", "1", "--filter-platform", "x86_64-unknown-linux-gnu"]));
const tree = run("cargo", ["tree", "-p", "colmeia", "-e", "normal", "--prefix", "none", "--target", "x86_64-unknown-linux-gnu"]);
const used = new Set(tree.split("\n").map((l) => l.trim().split(" ").slice(0, 2).join(" ")).filter(Boolean));
const ours = new Set(["colmeia", "colmeia-core"]);
const rust = meta.packages
  .filter((p) => used.has(`${p.name} v${p.version}`) && !ours.has(p.name))
  .map((p) => `${p.name} ${p.version} — ${p.license ?? "ver repositório"}`)
  .sort();

const lock = JSON.parse(readFileSync(`${root}/package-lock.json`, "utf8"));
const js = Object.entries(lock.packages)
  .filter(([path, p]) => path.startsWith("node_modules/") && !p.dev)
  .map(([path, p]) => `${path.replace(/^.*node_modules\//, "")} ${p.version} — ${p.license ?? "ver repositório"}`)
  .sort();

const text = [
  "Colmeia inclui os componentes abaixo, cada um sob a sua licença.",
  "Os textos completos das licenças estão nos repositórios de cada projeto.",
  "",
  `Rust (${rust.length})`,
  ...rust,
  "",
  `JavaScript (${js.length})`,
  ...js,
  "",
].join("\n");
writeFileSync(`${root}/THIRD_PARTY_NOTICES.txt`, text);
console.log(`THIRD_PARTY_NOTICES.txt: ${rust.length} crates, ${js.length} pacotes npm`);
