import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

const r = (p: string) => fileURLToPath(new URL(p, import.meta.url));

// Builds the local frontend pages (splash, settings, downloader) from
// TypeScript sources in ui/ into the static frontend/ directory served by
// Tauri (frontendDist).
export default defineConfig({
  root: r("./ui"),
  // Tauri serves app pages from a custom origin. Relative asset URLs keep
  // secondary pages such as settings.html working in their own WebViews.
  base: "./",
  clearScreen: false,
  envPrefix: ["VITE_", "TAURI_"],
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
