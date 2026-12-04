import { defineConfig } from "vitest/config";

export default defineConfig({
  clearScreen: false,
  build: { rolldownOptions: { input: ["index.html", "mini.html"] } },
  // Tauri expects this port (devUrl).
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**", "**/.tools/**", "**/.review-shots/**"] } },
  test: { include: ["src/**/*.test.ts"] },
});
