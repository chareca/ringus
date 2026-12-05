// Make the GIF and the images of README.md from the interface with its test data (src/mock.ts).
// Usage: node scripts/readme-media.mjs   (needs Playwright with Chromium, and ffmpeg)
import { chromium } from "@playwright/test";
import { spawn, execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const out = "docs/images";
const port = 1422;
const url = `http://localhost:${port}`;
mkdirSync(out, { recursive: true });

const server = spawn(process.execPath, ["node_modules/vite/bin/vite.js", "--port", String(port), "--strictPort"], { stdio: "ignore" });
let browser;
try {
  browser = await chromium.launch();
  for (let i = 0; i < 50; i++) {
    if (await fetch(url).then(() => true, () => false)) break;
    await new Promise((done) => setTimeout(done, 200));
  }
  const page = async (width, height, path = "/", video) => {
    const context = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: video ? 1 : 2, locale: "en-US", recordVideo: video && { dir: video, size: { width, height } } });
    const tab = await context.newPage();
    await tab.goto(url + path);
    await tab.waitForSelector(".drop");
    return tab;
  };
  // A drag of files above the window, then the drop (the mock reads the names).
  const drag = (tab, type, ...names) =>
    tab.evaluate(([event, files]) => {
      const data = new DataTransfer();
      for (const file of files) data.items.add(new File(["x"], file));
      document.body.dispatchEvent(new DragEvent(event, { dataTransfer: data, bubbles: true, cancelable: true }));
    }, [type, names]);
  const files = ["contract.pdf", "annex.pdf", "invoice.pdf", "photo-1.jpg", "photo-2.jpg"];

  // The GIF: files go into the ring, Ringus proposes "Merge PDF", the fire shows the progress.
  const video = mkdtempSync(join(tmpdir(), "ringus-video-"));
  const tab = await page(1100, 720, "/", video);
  await tab.waitForTimeout(1500);
  await drag(tab, "dragover", ...files);
  await tab.waitForTimeout(1200);
  await drag(tab, "drop", ...files);
  await tab.waitForTimeout(1500);
  await tab.locator(".drop .cta").click();
  await tab.waitForTimeout(2000);
  await tab.locator("form .cta").click();
  await tab.getByRole("heading", { name: "Done", exact: true }).waitFor();
  await tab.waitForTimeout(1800);
  await tab.context().close();
  const [webm] = readdirSync(video);
  execFileSync("ffmpeg", ["-y", "-loglevel", "error", "-i", join(video, webm), "-vf",
    "fps=12,scale=720:-1:flags=neighbor,split[a][b];[a]palettegen=max_colors=96[p];[b][p]paletteuse=dither=none", join(out, "ringus.gif")]);
  rmSync(video, { recursive: true });

  // My Rings and the ring editor.
  const rings = await page(1100, 720);
  await drag(rings, "drop", "contract.pdf", "annex.pdf");
  await rings.waitForTimeout(700);
  await rings.screenshot({ path: join(out, "home.png") });
  await rings.getByRole("button", { name: "New ring" }).click();
  await rings.getByLabel("Name", { exact: true }).fill("Monthly invoices");
  for (const tool of ["Merge PDF", "Compress PDF", "Remove metadata"]) {
    await rings.locator("select").selectOption({ label: tool });
    await rings.getByRole("button", { name: "Add", exact: true }).click();
  }
  await rings.locator("select").selectOption({ label: "Protect PDF" });
  await rings.screenshot({ path: join(out, "ring-editor.png") });
  await rings.context().close();

  // The order of the files before a merge.
  const grid = await page(1100, 720);
  await drag(grid, "drop", "part-1.pdf", "part-2.pdf", "part-3.pdf", "photo-1.jpg", "photo-2.jpg", "photo-3.jpg", "part-4.pdf");
  await grid.locator(".drop .cta").click();
  await grid.waitForTimeout(1200);
  await grid.screenshot({ path: join(out, "merge.png") });
  await grid.context().close();

  // The small window of the menu bar.
  const mini = await page(360, 440, "/mini.html");
  await drag(mini, "drop", "contract.pdf", "annex.pdf");
  await mini.waitForTimeout(900);
  await mini.screenshot({ path: join(out, "mini.png") });
  await mini.context().close();
} finally {
  await browser?.close();
  server.kill();
}
