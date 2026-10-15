import { open } from "@tauri-apps/plugin-dialog";

const KEY = "colmeia.projects";
const ACTIVE_KEY = "colmeia.activeProject";

// Lista de pastas é conveniência por usuário: se o armazenamento falhar,
// o app segue funcionando com a pasta pessoal.
function load<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : fallback;
  } catch {
    return fallback;
  }
}

function save(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    /* sem armazenamento: a lista vale só para esta sessão */
  }
}

/** Último nome do caminho; aceita `/` e `\\` (Windows). */
export function basename(path: string): string {
  return path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;
}

export class Projects {
  private list: string[] = load<string[]>(KEY, []);
  private activePath: string | null = load<string | null>(ACTIVE_KEY, null);

  constructor(private readonly onChange: () => void) {
    if (this.activePath && !this.list.includes(this.activePath)) this.activePath = null;
  }

  get all(): readonly string[] {
    return this.list;
  }

  get active(): string | null {
    return this.activePath;
  }

  /** Abre o seletor nativo de pasta. */
  async pick(): Promise<void> {
    const dir = await open({ directory: true, multiple: false, title: "Escolha a pasta do projeto" });
    if (typeof dir !== "string") return;
    if (!this.list.includes(dir)) this.list = [...this.list, dir];
    this.select(dir);
  }

  select(path: string | null): void {
    this.activePath = path;
    save(KEY, this.list);
    save(ACTIVE_KEY, path);
    this.onChange();
  }

  remove(path: string): void {
    this.list = this.list.filter((p) => p !== path);
    this.select(this.activePath === path ? null : this.activePath);
  }
}
