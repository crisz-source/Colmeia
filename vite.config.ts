import { defineConfig } from "vite";

// Porta fixa porque o tauri.conf.json aponta para ela (devUrl).
export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
});
