import { defineConfig } from "vitest/config";

export default defineConfig(({ mode }) => ({
  root: ".",
  base: "./",
  define: mode === "mock" ? { "import.meta.env.VITE_IPC": JSON.stringify("mock") } : {},
  // Unit tests read themes.css as text to check the board tokens and contrast.
  test: { css: { include: /themes\.css/ } },
  // The mock bundle must open from file:// in Chrome, which blocks module scripts: emit a classic IIFE
  // (scripts/classic-html.mjs rewrites index.html). The production build stays an ES module.
  build: {
    outDir: mode === "mock" ? "dist-mock" : "../src-tauri/frontend",
    emptyOutDir: true,
    target: "es2022",
    ...(mode === "mock" && { rollupOptions: { output: { format: "iife" as const } } }),
  },
}));
