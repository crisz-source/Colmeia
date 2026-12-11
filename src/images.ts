// Imagens na conversa: colar (Ctrl+V), arrastar ou escolher arquivo.
// Cada imagem é conferida e, se preciso, reduzida aqui, antes de ir ao
// backend: a API recusa imagem acima de 5 MB (em base64).

export interface ChatImage {
  media_type: string;
  /** Base64, sem o prefixo `data:`. */
  data: string;
}

export const MAX_IMAGES = 10;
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

/** As imagens esperando o envio, acima da caixa de mensagem. */
export class Attachments {
  private items: ChatImage[] = [];
  private pending: Promise<void> = Promise.resolve();

  constructor(
    private readonly tray: HTMLElement,
    private readonly say: (text: string) => void,
  ) {}

  add(files: File[]): void {
    this.pending = this.pending.then(async () => {
      for (const f of files) {
        if (this.items.length >= MAX_IMAGES) {
          this.say(`No máximo ${MAX_IMAGES} imagens por mensagem.`);
          break;
        }
        try {
          this.items.push(await prepareImage(f));
        } catch (e) {
          this.say(`Imagem não anexada: ${e instanceof Error ? e.message : e}`);
        }
      }
      this.paint();
    });
  }

  /** As imagens, depois que as recém-coladas terminaram de carregar. */
  async ready(): Promise<ChatImage[]> {
    await this.pending;
    return [...this.items];
  }

  /** Tira as que foram enviadas; as coladas durante o envio ficam. */
  remove(sent: ChatImage[]): void {
    this.items = this.items.filter((i) => !sent.includes(i));
    this.paint();
  }

  private paint(): void {
    this.tray.replaceChildren(
      ...this.items.map((i) => {
        const box = document.createElement("div");
        box.className = "attach";
        const x = document.createElement("button");
        x.type = "button";
        x.className = "attach-x";
        x.textContent = "×";
        x.title = "Tirar a imagem";
        x.setAttribute("aria-label", "Tirar a imagem");
        x.addEventListener("click", () => this.remove([i]));
        box.append(thumb(i), x);
        return box;
      }),
    );
  }
}
