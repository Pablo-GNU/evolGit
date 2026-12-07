import { defineConfig } from "vite";

export default defineConfig(({ mode }) => ({
  root: ".",
  base: "./",
  define: mode === "mock" ? { "import.meta.env.VITE_IPC": JSON.stringify("mock") } : {},
  build: {
    outDir: "../src-tauri/frontend",
    emptyOutDir: true,
    target: "es2022",
  },
}));
