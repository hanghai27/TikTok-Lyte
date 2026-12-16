import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

const r = (p: string) => fileURLToPath(new URL(p, import.meta.url));

// Builds the local frontend pages (splash, settings, downloader) from
// TypeScript sources in ui/ into the static frontend/ directory served by
// Tauri (frontendDist).
export default defineConfig({
  // Tauri serves each page from its own app-protocol URL. Relative assets keep
  // Settings and Downloader working when opened as independent WebviewWindows.
  base: "./",
  root: r("./ui"),
  clearScreen: false,
  envPrefix: ["VITE_", "TAURI_"],
  server: {
    host: "0.0.0.0",
    port: 3000,
    allowedHosts: true,
  },
  build: {
    outDir: r("./frontend"),
    emptyOutDir: true,
    target: "es2021",
    minify: !process.env.TAURI_DEBUG ? "esbuild" : false,
    sourcemap: !!process.env.TAURI_DEBUG,
    rollupOptions: {
      input: {
        index: r("./ui/index.html"),
        settings: r("./ui/settings.html"),
        downloader: r("./ui/downloader.html"),
      },
    },
  },
});
