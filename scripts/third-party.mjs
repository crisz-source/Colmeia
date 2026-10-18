// Gera THIRD_PARTY_NOTICES.txt: dependências Rust (só as que entram nos
// binários Linux e Windows) e JS (só as de produção), com versão e licença.
// Uso: node scripts/third-party.mjs   (rodar após mudar dependências)
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

// fileURLToPath, não .pathname: no Windows .pathname dá "/C:/..." e o
// execFileSync falha com um ENOENT enganoso (parece faltar o cargo).
const root = fileURLToPath(new URL("..", import.meta.url));
const run = (cmd, args) => execFileSync(cmd, args, { cwd: root, encoding: "utf8", maxBuffer: 64 << 20 });

// Binários distribuídos: Linux e Windows (as dependências diferem).
const TARGETS = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"];
const meta = JSON.parse(run("cargo", ["metadata", "--format-version", "1"]));
const used = new Set();
for (const t of TARGETS) {
  const tree = run("cargo", ["tree", "-p", "colmeia", "-e", "normal", "--prefix", "none", "--target", t]);
  tree.split("\n").map((l) => l.trim().split(" ").slice(0, 2).join(" ")).filter(Boolean).forEach((x) => used.add(x));
}
const ours = new Set(["colmeia", "colmeia-core"]);
const rust = [...new Set(meta.packages
  .filter((p) => used.has(`${p.name} v${p.version}`) && !ours.has(p.name))
  .map((p) => `${p.name} ${p.version} — ${p.license ?? "ver repositório"}`))]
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
