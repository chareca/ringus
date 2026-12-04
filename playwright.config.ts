import { defineConfig } from "@playwright/test";

// Keep the browser in the project. Install: PLAYWRIGHT_BROWSERS_PATH=.tools/playwright node node_modules/@playwright/test/cli.js install chromium --only-shell
process.env.PLAYWRIGHT_BROWSERS_PATH ??= `${import.meta.dirname}/.tools/playwright`;

export default defineConfig({
  testDir: "e2e",
  use: { baseURL: "http://localhost:1421", locale: "es-AR", viewport: { width: 1100, height: 720 } },
  // An own server: a running development server sends old reloads to the first test.
  webServer: { command: "node node_modules/vite/bin/vite.js --port 1421", url: "http://localhost:1421", reuseExistingServer: false },
});
