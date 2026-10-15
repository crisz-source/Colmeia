// O build UMD do dockview injeta o próprio CSS ao carregar (o ESM não traz
// estilos). Os tipos são os mesmos do pacote.
declare module "dockview-core/dist/dockview-core.js" {
  export * from "dockview-core";
}
