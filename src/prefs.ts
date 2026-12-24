// Preferências da interface (localStorage, prefixo "colmeia."): perder isso
// não quebra nada.
export const prefs = {
  get(key: string): string | null {
    try {
      return localStorage.getItem(`colmeia.${key}`);
    } catch {
      return null;
    }
  },
  set(key: string, value: string): void {
    try {
      localStorage.setItem(`colmeia.${key}`, value);
    } catch {
      /* ignora */
    }
  },
  /** Liga/desliga com padrão "ligado" (só "0" desliga). */
  on(key: string): boolean {
    return this.get(key) !== "0";
  },
};
