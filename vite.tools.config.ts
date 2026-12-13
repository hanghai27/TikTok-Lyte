import { defineConfig } from "vite";

// Builds the TikTok-page injection engine (ui/src/tools.ts) as a single
// self-contained IIFE at frontend/tiktok-tools.js — the file Tauri embeds via
// include_str! and injects into https://www.tiktok.com.
export default defineConfig({
  build: {
    outDir: "frontend",
    emptyOutDir: false,
    lib: {
      entry: "ui/src/tools.ts",
      formats: ["iife"],
      name: "TikTokTools",
      fileName: () => "tiktok-tools.js",
    },
  },
});
