import { defineConfig } from "vite";

// Porta fixa porque o tauri.conf.json aponta para ela (devUrl).
export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  // O dockview sozinho tem ~530 kB minificado (~120 kB gzip); vai embutido
  // no binário, então não há download a otimizar.
  build: { chunkSizeWarningLimit: 800 },
});
