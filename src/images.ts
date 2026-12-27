// Anexos na conversa: colar (Ctrl+V), arrastar ou escolher arquivo.
// Imagem vai como bloco de imagem; qualquer outro arquivo (PDF, planilha,
// .zip, código) é gravado em <dados>/anexos e o caminho segue no texto.
// Cada imagem é conferida e, se preciso, reduzida aqui, antes de ir ao
// backend: a API recusa imagem acima de 5 MB (em base64).

export interface ChatImage {
  media_type: string;
  /** Base64, sem o prefixo `data:`. */
  data: string;
}

import { invoke } from "@tauri-apps/api/core";
import { icons } from "./icons";

export const MAX_IMAGES = 10;
export const MAX_FILES = 10;
/** Igual ao limite do backend (anexos.rs). */
const MAX_FILE_BYTES = 50 * 1024 * 1024;

/** Arquivo anexado (não imagem), já gravado no disco. */
export interface ChatFile {
  name: string;
  size: number;
  path: string;
}

const FILES_MARK = "[Arquivos anexados pelo usuário";

/** Texto da mensagem com os caminhos dos arquivos no fim. */
export function withFiles(text: string, files: ChatFile[]): string {
  if (!files.length) return text;
  const list = files.map((f) => `"${f.path}"`).join(", ");
  const note = `${FILES_MARK} (abra cada um antes de responder; Read lê texto, código, CSV e PDF; .zip e outros compactados: extraia com Bash numa pasta temporária; .docx, .xlsx e .pptx: extraia o conteúdo com uma ferramenta adequada): ${list}]`;
  return text ? `${text}\n\n${note}` : note;
}

/** Separa o texto que o usuário escreveu dos arquivos anexados. */
export function splitFiles(text: string): { text: string; files: { name: string; path: string }[] } {
  const i = text.lastIndexOf(FILES_MARK);
  if (i < 0) return { text, files: [] };
  const tail = text.slice(i);
  const colon = tail.indexOf("): ");
  if (colon < 0 || !tail.trimEnd().endsWith("]")) return { text, files: [] };
  const files = [...tail.slice(colon + 3).matchAll(/"([^"]+)"/g)].map((m) => ({ path: m[1], name: m[1].split(/[\\/]/).pop() ?? m[1] }));
  return { text: text.slice(0, i).trimEnd(), files };
}

export function fileSize(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(0)} KB`;
  return `${(n / 1024 / 1024).toFixed(1).replace(".", ",")} MB`;
}

/** Cartão de arquivo: ícone, nome e (se souber) o tamanho. */
export function fileCard(f: { name: string; path?: string; size?: number }): HTMLElement {
  const box = document.createElement("div");
  box.className = "file-card";
  box.title = f.path ?? f.name;
  const ico = document.createElement("span");
  ico.className = "file-ico";
  ico.innerHTML = icons.file;
  const txt = document.createElement("span");
  txt.className = "file-txt";
  const name = document.createElement("span");
  name.className = "file-name";
  name.textContent = f.name;
  txt.append(name);
  const ext = f.name.includes(".") ? f.name.split(".").pop()!.toUpperCase().slice(0, 6) : "ARQUIVO";
  const meta = document.createElement("span");
  meta.className = "file-meta";
  meta.textContent = f.size != null ? `${ext} · ${fileSize(f.size)}` : ext;
  txt.append(meta);
  box.append(ico, txt);
  return box;
}
/** Maior lado em pixels: acima disso o modelo reduz de qualquer jeito. */
const MAX_SIDE = 2000;
/** ~3,5 MB viram ~4,7 MB em base64. */
const MAX_BYTES = 3.5 * 1024 * 1024;

/** Imagens de um Ctrl+V ou arrasto. Texto junto (célula do Excel, trecho do
 * Word) vale mais que a imagem dele. */
export function imagesOf(dt: DataTransfer | null): File[] {
  if (!dt || dt.getData("text/plain").trim()) return [];
  return [...dt.files].filter((f) => f.type.startsWith("image/"));
}

/** Arquivos de um Ctrl+V ou arrasto, de qualquer tipo. Ctrl+V com texto
 * junto continua colando o texto. */
export function filesOf(dt: DataTransfer | null, pasted = false): File[] {
  if (!dt || (pasted && dt.getData("text/plain").trim())) return [];
  return [...dt.files];
}

export const hasFiles = (dt: DataTransfer | null): boolean => !!dt && [...dt.types].includes("Files");

/** Formato pelo conteúdo: um .png que na verdade é JPEG a API recusa. */
async function sniff(b: Blob): Promise<string | null> {
  const s = String.fromCharCode(...new Uint8Array(await b.slice(0, 12).arrayBuffer()));
  if (s.startsWith("\x89PNG")) return "image/png";
  if (s.startsWith("\xff\xd8\xff")) return "image/jpeg";
  if (s.startsWith("GIF8")) return "image/gif";
  if (s.startsWith("RIFF") && s.slice(8) === "WEBP") return "image/webp";
  return null;
}

function base64(b: Blob): Promise<string> {
  return new Promise((ok, fail) => {
    const r = new FileReader();
    r.onload = () => ok(String(r.result).split(",")[1] ?? "");
    r.onerror = () => fail(r.error);
    r.readAsDataURL(b);
  });
}

export async function prepareImage(file: Blob): Promise<ChatImage> {
  let bmp: ImageBitmap;
  try {
    bmp = await createImageBitmap(file);
  } catch {
    throw new Error("formato não reconhecido (use PNG, JPEG, GIF, WebP ou BMP)");
  }
  try {
    const scale = Math.min(1, MAX_SIDE / Math.max(bmp.width, bmp.height));
    const type = await sniff(file);
    if (type && scale === 1 && file.size <= MAX_BYTES) return { media_type: type, data: await base64(file) };
    const c = document.createElement("canvas");
    c.width = Math.max(1, Math.round(bmp.width * scale));
    c.height = Math.max(1, Math.round(bmp.height * scale));
    const g = c.getContext("2d")!;
    const encode = (t: string, q?: number) => new Promise<Blob | null>((ok) => c.toBlob(ok, t, q));
    g.drawImage(bmp, 0, 0, c.width, c.height);
    let out = await encode("image/png");
    if (!out || out.size > MAX_BYTES) {
      // JPEG não tem transparência: fundo branco no lugar do preto.
      g.fillStyle = "#fff";
      g.fillRect(0, 0, c.width, c.height);
      g.drawImage(bmp, 0, 0, c.width, c.height);
      out = await encode("image/jpeg", 0.85);
    }
    if (!out || out.size > MAX_BYTES) throw new Error("imagem grande demais");
    return { media_type: out.type, data: await base64(out) };
  } finally {
    bmp.close();
  }
}

/** Miniatura de imagem; o clique amplia e volta. */
export function thumb(i: ChatImage): HTMLImageElement {
  const img = document.createElement("img");
  img.className = "chat-img";
  img.src = `data:${i.media_type};base64,${i.data}`;
  img.alt = "Imagem anexada";
  img.title = "Clique para ampliar";
  img.addEventListener("click", () => {
    const d = document.createElement("dialog");
    d.className = "img-zoom";
    const big = document.createElement("img");
    big.src = img.src;
    big.alt = img.alt;
    d.append(big);
    d.addEventListener("click", () => d.close());
    d.addEventListener("close", () => d.remove());
    document.body.append(d);
    d.showModal();
  });
  return img;
}

/** Arquivo solto fora de um alvo faria a janela navegar até ele. */
export function guardDrops(): void {
  for (const t of ["dragover", "drop"] as const)
    window.addEventListener(t, (e) => {
      if (hasFiles(e.dataTransfer)) e.preventDefault();
    });
}

/** Imagens e arquivos esperando o envio, acima da caixa de mensagem. */
export class Attachments {
  private items: ChatImage[] = [];
  private files: ChatFile[] = [];
  private pending: Promise<void> = Promise.resolve();

  constructor(
    private readonly tray: HTMLElement,
    private readonly say: (text: string) => void,
  ) {}

  add(files: File[]): void {
    this.pending = this.pending.then(async () => {
      for (const f of files) {
        if (f.type.startsWith("image/") && f.type !== "image/svg+xml") {
          if (this.items.length >= MAX_IMAGES) {
            this.say(`No máximo ${MAX_IMAGES} imagens por mensagem.`);
            continue;
          }
          try {
            this.items.push(await prepareImage(f));
            continue;
          } catch (e) {
            // PNG/JPEG/GIF/WebP que não abre está quebrado: avisa. Formato que
            // o navegador não abre (TIFF, HEIC...) vai como arquivo.
            if (/^image\/(png|jpeg|gif|webp)$/.test(f.type)) {
              this.say(`Imagem não anexada: ${e instanceof Error ? e.message : e}`);
              continue;
            }
          }
        }
        await this.addFile(f);
      }
      this.paint();
    });
  }

  private async addFile(f: File): Promise<void> {
    if (this.files.length >= MAX_FILES) {
      this.say(`No máximo ${MAX_FILES} arquivos por mensagem.`);
      return;
    }
    if (f.size > MAX_FILE_BYTES) {
      this.say(`Arquivo não anexado: ${f.name} passa de 50 MB.`);
      return;
    }
    try {
      const data = await base64(f);
      const path = await invoke<string>("save_attachment", { name: f.name || "arquivo", data });
      this.files.push({ name: f.name || "arquivo", size: f.size, path });
    } catch (e) {
      this.say(`Arquivo não anexado: ${f.name}: ${e instanceof Error ? e.message : e}`);
    }
  }

  /** Os anexos, depois que os recém-colados terminaram de carregar. */
  async ready(): Promise<{ images: ChatImage[]; files: ChatFile[] }> {
    await this.pending;
    return { images: [...this.items], files: [...this.files] };
  }

  /** Tira os que foram enviados; os colados durante o envio ficam. */
  remove(sent: { images?: ChatImage[]; files?: ChatFile[] }): void {
    this.items = this.items.filter((i) => !sent.images?.includes(i));
    this.files = this.files.filter((f) => !sent.files?.includes(f));
    this.paint();
  }

  private close(label: string, run: () => void): HTMLButtonElement {
    const x = document.createElement("button");
    x.type = "button";
    x.className = "attach-x";
    x.textContent = "×";
    x.title = label;
    x.setAttribute("aria-label", label);
    x.addEventListener("click", run);
    return x;
  }

  private paint(): void {
    this.tray.replaceChildren(
      ...this.items.map((i) => {
        const box = document.createElement("div");
        box.className = "attach";
        box.append(thumb(i), this.close("Tirar a imagem", () => this.remove({ images: [i] })));
        return box;
      }),
      ...this.files.map((f) => {
        const box = document.createElement("div");
        box.className = "attach attach-file";
        box.append(fileCard(f), this.close("Tirar o arquivo", () => this.remove({ files: [f] })));
        return box;
      }),
    );
  }
}
