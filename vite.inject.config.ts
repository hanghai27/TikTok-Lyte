import { defineConfig } from "vite";

// Builds the webview page-injection bundle (adblock + shortcuts) injected
// into https://www.tiktok.com as a single self-contained IIFE at
// src-tauri/inject.js
export default defineConfig({
  build: {
    outDir: "src-tauri",
    emptyOutDir: false,
    lib: {
      entry: "src/inject.ts",
      formats: ["iife"],
      name: "TikTokLyteInject",
      fileName: () => "inject.js",
    },
  },
});
