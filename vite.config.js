import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { resolve } from "node:path";

// Two pages: the control panel (index.html) and the subject display
// (subject.html, its own minimal bundle).
export default defineConfig({
  plugins: [svelte()],
  build: {
    rollupOptions: {
      input: {
        index: resolve(import.meta.dirname, "index.html"),
        subject: resolve(import.meta.dirname, "subject.html"),
      },
    },
  },
  test: {
    include: ["src/**/*.test.ts"],
  },
  // Tauri: fixed port for devUrl; never watch the Rust build or the
  // Python/data trees (watching target/ locks files on Windows).
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    watch: {
      ignored: ["**/src-tauri/**", "**/app/**", "**/logs/**", "**/data/**"],
    },
  },
});
