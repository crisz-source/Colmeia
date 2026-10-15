import { invoke } from "@tauri-apps/api/core";
import { icons } from "./icons";

interface Entry {
  name: string;
  path: string;
  dir: boolean;
}

interface Listing {
  entries: Entry[];
  omitted: number;
}

/**
 * Árvore de arquivos do projeto ativo. Cada pasta só é lida quando
 * expandida; clicar num arquivo abre no editor externo.
 */
export class Explorer {
  private root: string | null = null;
  private readonly expanded = new Set<string>();

  constructor(
    private readonly host: HTMLElement,
    private readonly say: (text: string) => void,
  ) {}

  setRoot(root: string | null): void {
    if (root === this.root) return;
    this.root = root;
    this.expanded.clear();
    void this.refresh();
  }

  async refresh(): Promise<void> {
    if (!this.root) {
      this.host.replaceChildren();
      return;
    }
    const tree = document.createElement("ul");
    tree.className = "tree";
    tree.setAttribute("role", "tree");
    await this.fill(tree, "", 0);
    this.host.replaceChildren(tree);
  }

  async openInEditor(path = ""): Promise<void> {
    if (!this.root) return;
    try {
      const editor = await invoke<string>("open_in_editor", { root: this.root, path });
      this.say(`Aberto no ${editor}: ${path || this.root}`);
    } catch (e) {
      this.say(String(e));
    }
  }

  private async fill(list: HTMLElement, path: string, depth: number): Promise<void> {
    const root = this.root!;
    let listing: Listing;
    try {
      listing = await invoke<Listing>("list_dir", { root, path });
    } catch (e) {
      list.append(this.note(String(e), depth));
      return;
    }
    if (root !== this.root) return; // trocou de projeto no meio
    if (listing.entries.length === 0) list.append(this.note("(vazia)", depth));
    for (const entry of listing.entries) list.append(this.row(entry, depth));
    if (listing.omitted) list.append(this.note(`… mais ${listing.omitted} itens`, depth));
  }

  private row(entry: Entry, depth: number): HTMLElement {
    const li = document.createElement("li");
    li.setAttribute("role", "treeitem");
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "tree-row";
    btn.dataset.path = entry.path;
    btn.style.paddingLeft = `${6 + depth * 12}px`;
    btn.title = entry.path;
    const open = this.expanded.has(entry.path);
    btn.innerHTML = `<span class="tree-chevron">${entry.dir ? (open ? icons.chevronDown : icons.chevronRight) : ""}</span><span class="tree-icon">${entry.dir ? icons.folder : icons.file}</span><span class="tree-name"></span>`;
    btn.querySelector(".tree-name")!.textContent = entry.name;
    li.append(btn);

    if (entry.dir) {
      li.setAttribute("aria-expanded", String(open));
      const children = document.createElement("ul");
      children.setAttribute("role", "group");
      li.append(children);
      if (open) void this.fill(children, entry.path, depth + 1);
      btn.addEventListener("click", () => {
        const nowOpen = !this.expanded.has(entry.path);
        if (nowOpen) this.expanded.add(entry.path);
        else this.expanded.delete(entry.path);
        li.setAttribute("aria-expanded", String(nowOpen));
        btn.querySelector(".tree-chevron")!.innerHTML = nowOpen ? icons.chevronDown : icons.chevronRight;
        children.replaceChildren();
        if (nowOpen) void this.fill(children, entry.path, depth + 1);
      });
    } else {
      btn.addEventListener("click", () => void this.openInEditor(entry.path));
    }
    return li;
  }

  private note(text: string, depth: number): HTMLElement {
    const li = document.createElement("li");
    li.className = "tree-note";
    li.style.paddingLeft = `${24 + depth * 12}px`;
    li.textContent = text;
    return li;
  }
}
