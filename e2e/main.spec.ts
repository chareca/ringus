import AxeBuilder from "@axe-core/playwright";
import { expect, test as base, type Page } from "@playwright/test";

// Each test fails if the console shows an error.
const test = base.extend<{ axe: () => Promise<void> }>({
  axe: async ({ page }, use) => {
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(error.message));
    page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
    await use(async () => expect((await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"]).analyze()).violations).toEqual([]));
    expect(errors).toEqual([]);
  },
});

async function choose(page: Page, ...names: string[]) {
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Elegir archivos" }).click();
  await (await chooser).setFiles(names.map((name) => ({ name, mimeType: "application/pdf", buffer: Buffer.from("x") })));
}

/** The events of a real drag of files above the window. */
const drag = (page: Page, type: string, ...names: string[]) =>
  page.evaluate(([event, files]) => {
    const dataTransfer = new DataTransfer();
    for (const file of files as string[]) dataTransfer.items.add(new File(["x"], file));
    document.body.dispatchEvent(new DragEvent(event as string, { dataTransfer, bubbles: true, cancelable: true }));
  }, [type, names] as const);

test("a locked file: unlock is the first tool, then the password and the new file", async ({ page, axe }) => {
  await page.goto("/");
  await axe();
  await choose(page, "protegido.pdf");
  await expect(page.locator(".pick.first")).toHaveText("Desbloquear PDF");
  await expect(page.getByRole("button", { name: "Ordenar páginas" })).toBeEnabled();
  await expect(page.getByRole("button", { name: "Proteger PDF" })).toBeDisabled();
  await axe();
  await page.locator(".drop .cta").click();
  await page.locator("form .cta").click();
  await page.getByLabel(/^Contraseña de/).fill("mal");
  await page.keyboard.press("Enter");
  await expect(page.getByText("Esa contraseña no abre")).toBeVisible();
  await axe();
  await page.getByLabel(/^Contraseña de/).fill("1234");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("progressbar")).toBeVisible();
  await axe();
  await expect(page.getByRole("heading", { name: "Listo" })).toBeFocused();
  await expect(page.getByText("protegido-unlock.pdf")).toBeVisible();
  await axe();
});

test("a page moves with the keyboard and the pointer, and an error has a next step", async ({ page, axe }) => {
  await page.goto("/");
  await choose(page, "lectura.pdf");
  await page.getByRole("button", { name: "Ordenar páginas" }).click();
  await page.getByRole("button", { name: "Página 1", exact: true }).focus();
  for (const key of ["Tab", "Tab", "Tab", "Enter"]) await page.keyboard.press(key);
  await expect(page.getByText("La página 1 ahora es la 2")).toBeVisible();
  await axe();

  const target = (await page.getByRole("button", { name: "Página 4", exact: true }).boundingBox())!;
  await page.getByRole("button", { name: "Página 2", exact: true }).hover();
  await page.mouse.down();
  await page.mouse.move(target.x + 40, target.y + 40, { steps: 8 });
  await page.mouse.up();
  await expect(page.getByText("La página 2 ahora es la 4")).toBeVisible();

  await page.locator("form .cta").click();
  await page.getByRole("button", { name: "Guardar en otra carpeta" }).click();
  await expect(page.getByRole("heading", { name: "Listo" })).toBeVisible();
});

test("the mini window: a quick tool runs there, another tool opens in the main window", async ({ page, axe }) => {
  await page.setViewportSize({ width: 360, height: 440 });
  await page.goto("/mini.html");
  await expect(page.getByRole("heading", { name: "Soltá tus archivos" })).toBeVisible();
  await axe();
  await drag(page, "dragover", "a.jpg");
  await expect(page.locator("body")).toHaveClass("over");
  await drag(page, "drop", "a.jpg", "b.jpg", "c.jpg");
  await expect(page.getByText("3 imágenes")).toBeVisible();
  await axe();
  await page.getByRole("button", { name: "Imagen a PDF" }).click();
  await expect(page.getByRole("button", { name: "Mostrar en la carpeta" })).toBeVisible();
  await axe();

  await page.getByRole("button", { name: "Otros archivos" }).click();
  await drag(page, "drop", "a.pdf");
  await page.getByRole("button", { name: "Extraer páginas" }).click();
  await expect(page.getByRole("heading", { name: "Soltá tus archivos" })).toBeVisible();
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Extraer páginas" })).toBeVisible();
  await expect(page.getByText("0 de 12 páginas")).toBeVisible();
});

test("the settings apply to the two windows, and Escape closes them", async ({ page, context, axe }) => {
  const mini = await context.newPage();
  await mini.goto("/mini.html");
  await page.goto("/");
  const image = (window: Page) => window.locator("canvas").evaluate((canvas: HTMLCanvasElement) => canvas.toDataURL());
  const moving = async (window: Page) => {
    const first = await image(window);
    await window.waitForTimeout(300);
    return first !== (await image(window));
  };
  expect(await moving(page)).toBe(true);
  expect(await moving(mini)).toBe(true);

  await page.getByRole("button", { name: "Ajustes" }).click();
  await axe();
  await page.getByRole("switch", { name: "Animación del fuego" }).uncheck();
  await expect.poll(() => moving(mini)).toBe(false);
  await page.getByRole("button", { name: "Idioma" }).click();
  await axe();
  await page.getByLabel("English").check();
  await expect(page.getByRole("heading", { name: "Settings" })).toBeVisible();
  await expect(page.getByLabel("English")).toBeFocused();
  await expect(mini.getByRole("heading", { name: "Drop your files" })).toBeVisible();

  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Settings" })).toBeFocused();
  expect(await moving(page)).toBe(false);
  await page.reload();
  await expect(page.getByRole("button", { name: "Settings" })).toBeVisible();
  expect(await moving(page)).toBe(false);
});

test("the new files of the two windows go to the folder in the settings", async ({ page, context, axe }) => {
  const mini = await context.newPage();
  await mini.goto("/mini.html");
  await page.goto("/");
  await page.getByRole("button", { name: "Ajustes" }).click();
  await page.getByRole("button", { name: "Archivos", exact: true }).click();
  await page.getByRole("button", { name: "Elegir carpeta" }).click();
  await expect(page.getByText("/demo/otra")).toBeVisible();
  await axe();
  await page.getByRole("button", { name: "Acerca de" }).click();
  await axe();
  await page.getByRole("button", { name: "Cerrar" }).click();
  await expect(page.getByRole("button", { name: "Ajustes" })).toBeFocused();

  await choose(page, "a.pdf");
  await page.locator(".drop .cta").click();
  await page.locator("form .cta").click();
  await expect(page.getByTitle("/demo/otra/a-compress.pdf")).toBeVisible();

  const revealed = mini.waitForEvent("console", (message) => message.text().startsWith("reveal"));
  await choose(mini, "b.pdf");
  await mini.locator(".tools .cta").click();
  await mini.getByRole("button", { name: "Mostrar en la carpeta" }).click();
  expect((await revealed).text()).toContain("/demo/otra/b-compress.pdf");
});

test("files that arrive close the settings", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Ajustes" }).click();
  await drag(page, "drop", "a.pdf");
  await expect(page.locator("dialog")).toHaveCount(0);
  await expect(page.locator(".drop .cta")).toHaveText("Comprimir PDF");
});

for (const [width, height] of [[1000, 730], [1100, 720], [1400, 900], [800, 600]] as const) {
  test(`the ring and the columns are in the center of the window: ${width} x ${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await page.goto("/");
    await choose(page, "contrato-alquiler-2026.pdf");
    await expect(page.locator(".pick.first")).toBeVisible();
    const canvas = (await page.locator(".home canvas").boundingBox())!;
    expect(Math.abs(canvas.y + (canvas.height * 31) / 56 - height / 2)).toBeLessThanOrEqual(2);
    for (const side of [".left", ".right"]) {
      const box = (await page.locator(side).boundingBox())!;
      expect(Math.abs(box.y + box.height / 2 - height / 2)).toBeLessThanOrEqual(2);
      expect(box.y).toBeGreaterThan(50);
    }
    await expect(page.locator(".right .my-rings")).toBeVisible();
  });
}

// Regression tests

/** A message of the mock in the console: an observable end of a slow call. */
const logged = (page: Page, start: string, part = "") =>
  page.waitForEvent("console", (message) => message.text().startsWith(start) && message.text().includes(part));

/**
 * The next call of this command of the mock does its work at once (an inspection reads the rings at the start, a save
 * writes), but its answer waits until the test calls release(). It patches the same module as the app (the mock of Vite).
 */
async function holdNext(page: Page, command: "inspect" | "listRings" | "saveRing" = "inspect") {
  await page.evaluate(async (name) => {
    const url = "/src/mock.ts";
    const { mock } = await import(/* @vite-ignore */ url);
    const call = mock[name];
    const win = window as unknown as Record<string, () => void>;
    mock[name] = async (...args: unknown[]) => {
      const result = await call(...args);
      if (win[`release_${name}`]) return result;
      await new Promise<void>((done) => (win[`release_${name}`] = done));
      setTimeout(() => console.info(`held ${name} returned`)); // After the app used the answer.
      return result;
    };
  }, command);
  return {
    async release() {
      const returned = logged(page, `held ${command} returned`);
      await page.waitForFunction((name) => `release_${name}` in window, command);
      await page.evaluate((name) => (window as unknown as Record<string, () => void>)[`release_${name}`]!(), command);
      await returned;
    },
  };
}

/** The first read of the rings after each write of the rings fails, as a disk that is not available. */
const failNextRingsRead = (page: Page) =>
  page.evaluate(() => {
    const { getItem, setItem } = Storage.prototype;
    let fail = false;
    Storage.prototype.setItem = function (key, value) {
      setItem.call(this, key, value);
      if (key === "rings") fail = true;
    };
    Storage.prototype.getItem = function (key) {
      if (key === "rings" && fail) {
        fail = false;
        throw new Error("The disk is not available");
      }
      return getItem.call(this, key);
    };
  });

/** The calls of set_busy. The mock writes them to the console. */
function busyCalls(page: Page) {
  const calls: string[] = [];
  page.on("console", (message) => message.text().startsWith("set_busy") && calls.push(message.text()));
  return calls;
}

test("the window is busy from the first file to the last file", async ({ page }) => {
  const calls = busyCalls(page);
  await page.goto("/");
  await choose(page, "bien.pdf", "roto.pdf");
  await page.getByRole("button", { name: "Comprimir PDF" }).click();
  await page.locator("form .cta").click();
  await expect(page.getByRole("heading", { name: "Listo, pero faltó algo" })).toBeVisible();
  expect(calls).toEqual(["set_busy true false", "set_busy false true"]);

  calls.length = 0;
  await page.goto("/mini.html");
  await choose(page, "a.pdf", "b.pdf");
  await page.getByRole("button", { name: "Comprimir PDF" }).click();
  await expect(page.getByText("2 archivos nuevos")).toBeVisible();
  expect(calls).toEqual(["set_busy true false", "set_busy false false"]);
});

test("a late page count does not change the options of a different tool", async ({ page }) => {
  await page.goto("/");
  await choose(page, "hojas.pdf");
  const counted = logged(page, "page_count", "hojas.pdf");
  await page.getByRole("button", { name: "Ordenar páginas" }).click();
  await page.getByRole("button", { name: "Volver" }).click();
  await page.locator(".pick", { hasText: "Comprimir PDF" }).click();
  await counted;
  await page.locator("form .cta").click();
  await expect(page.getByRole("heading", { name: "Listo", exact: true })).toBeVisible();
});

for (const path of ["/", "/mini.html"]) {
  test(`${path}: a second drop during an inspection keeps the first files`, async ({ page }) => {
    await page.goto(path);
    await expect(page.getByText("Soltá tus archivos")).toBeVisible();
    await drag(page, "drop", "tarde.pdf");
    await drag(page, "drop", "b.pdf");
    await expect(page.locator(".drop").getByText("2 PDF")).toBeVisible();
  });

  test(`${path}: a late inspection does not replace a task, and its files open later`, async ({ page }) => {
    await page.goto(path);
    await choose(page, "lento.pdf");
    await page.locator(path === "/" ? ".drop .cta" : ".tools .cta").click();
    if (path === "/") {
      await drag(page, "drop", "tarde.pdf");
      await page.locator("form .cta").click();
    } else {
      await page.getByRole("button", { name: "Cancelar" }).click();
      await page.getByRole("button", { name: "Otros archivos" }).click();
      await drag(page, "drop", "lento.pdf");
      await expect(page.locator(".tools .cta")).toBeVisible();
      await drag(page, "drop", "tarde.pdf");
      await page.locator(".tools .cta").click();
    }
    await expect(page.getByText("Llegaron archivos nuevos")).toBeVisible(); // The late inspection ended.
    await expect(page.getByRole("progressbar")).toBeVisible();
    await page.getByRole("button", { name: "Cancelar" }).click();
    await page.getByRole("button", { name: "Abrir los archivos que llegaron" }).click();
    await expect(page.locator(".drop").getByText("tarde.pdf").first()).toBeVisible();
  });

  test(`${path}: a late inspection does not replace a result`, async ({ page }) => {
    await page.goto(path);
    await choose(page, "lectura.pdf"); // This task fails immediately.
    if (path === "/") await page.locator(".drop .cta").click();
    const start = page.locator(path === "/" ? "form .cta" : ".tools .cta");
    await expect(start).toBeVisible();
    const inspected = logged(page, "inspected", "tarde.pdf");
    await drag(page, "drop", "tarde.pdf");
    await start.click();
    const result = page.getByRole("heading", { name: "No se pudo" });
    await expect(result).toBeVisible();
    await inspected;
    await expect(result).toBeVisible();
    await page.getByRole("button", { name: "Abrir los archivos que llegaron" }).click();
    await expect(page.locator(".drop").getByText("tarde.pdf").first()).toBeVisible();
  });
}

for (const [answer, name] of [["Cancelar", "when the dialog closes"], ["Abrir", "after the result"]] as const) {
  test(`files from the mini window during a password dialog open ${name}`, async ({ page, context }) => {
    const mini = await context.newPage();
    await page.goto("/");
    await choose(page, "protegido.pdf");
    await page.locator(".drop .cta").click();
    await page.locator("form .cta").click();
    await page.getByLabel(/^Contraseña de/).fill("1234");
    await mini.goto("/mini.html");
    await choose(mini, "a.pdf");
    await mini.getByRole("button", { name: "Extraer páginas" }).click();
    await expect(mini.getByRole("heading", { name: "Soltá tus archivos" })).toBeVisible();
    await page.locator("dialog").getByRole("button", { name: answer }).click();
    if (answer === "Abrir") {
      await expect(page.getByText("protegido-unlock.pdf")).toBeVisible();
      await page.getByRole("button", { name: "Abrir los archivos que llegaron" }).click();
    }
    await expect(page.getByRole("heading", { name: "Extraer páginas" })).toBeVisible();
  });
}

test("the arranged pages stay after a cancel", async ({ page }) => {
  await page.goto("/");
  await choose(page, "lento.pdf");
  await page.getByRole("button", { name: "Ordenar páginas" }).click();
  await page.getByRole("button", { name: "Mover la página 1 hacia adelante" }).click();
  await page.getByRole("button", { name: "Rotar la página 3" }).click();
  await page.getByRole("button", { name: "Página 5", exact: true }).click();
  await page.locator("form .cta").click();
  await page.getByRole("button", { name: "Cancelar" }).click();
  await page.getByRole("button", { name: "Volver a las opciones" }).click();
  await expect(page.getByText("11 de 12 páginas")).toBeVisible();
  await expect(page.locator(".thumb").first()).toHaveAccessibleName("Página 2");
  await expect(page.locator(".thumb").nth(2).locator("img")).toHaveAttribute("data-rotation", "90");
  await expect(page.locator(".thumb").nth(4)).toHaveAccessibleName("Página 5");
  await expect(page.locator(".thumb").nth(4)).toHaveAttribute("aria-pressed", "false");
});

for (const path of ["/", "/mini.html"]) {
  test(`${path}: files that the user drops during a task open after it`, async ({ page }) => {
    await page.goto(path);
    await choose(page, "lento.pdf");
    await page.locator(path === "/" ? ".drop .cta" : ".tools .cta").click();
    if (path === "/") await page.locator("form .cta").click();
    await expect(page.getByRole("progressbar")).toBeVisible();
    await drag(page, "drop", "b.pdf");
    await drag(page, "drop", "c.pdf");
    await expect(page.getByText("Llegaron archivos nuevos")).toBeVisible();
    await page.getByRole("button", { name: "Cancelar" }).click(); // The notice does not cover the button.
    await page.getByRole("button", { name: "Abrir los archivos que llegaron" }).click();
    await expect(page.locator(".drop").getByText("2 PDF")).toBeVisible();
  });
}

test("two handoffs and a drop during a task are all kept", async ({ page, context }) => {
  const mini = await context.newPage();
  await mini.goto("/mini.html");
  await page.goto("/");
  await choose(page, "lento.pdf");
  await page.locator(".drop .cta").click();
  await page.locator("form .cta").click();
  for (const name of ["a.pdf", "b.pdf"]) {
    await choose(mini, name);
    await mini.getByRole("button", { name: "Extraer páginas" }).click();
    await expect(mini.getByRole("heading", { name: "Soltá tus archivos" })).toBeVisible();
  }
  await drag(page, "drop", "c.pdf");
  await page.getByRole("button", { name: "Cancelar" }).click();
  await page.getByRole("button", { name: "Abrir los archivos que llegaron" }).click();
  await expect(page.locator(".drop").getByText("3 PDF")).toBeVisible();
});

test("a late page count does not ask for a password on a different screen", async ({ page }) => {
  await page.goto("/");
  await choose(page, "hojas-protegido.pdf");
  const counted = logged(page, "page_count", "hojas-protegido.pdf");
  await page.getByRole("button", { name: "Ordenar páginas" }).click();
  await page.getByRole("button", { name: "Volver" }).click();
  await counted;
  await expect(page.locator("dialog")).toHaveCount(0);
});

test("the mini window: a drop after a result does not add the old files", async ({ page }) => {
  await page.goto("/mini.html");
  await choose(page, "a.pdf");
  await page.locator(".tools .cta").click();
  await expect(page.getByRole("heading", { name: "Listo" })).toBeVisible();
  await drag(page, "drop", "b.pdf");
  await expect(page.locator(".drop").getByText("b.pdf").first()).toBeVisible();
});

test("markitdown is not included: the files stay for another tool", async ({ page, axe }) => {
  await page.goto("/");
  await choose(page, "sinprograma.docx");
  await page.locator(".drop .cta").click();
  await page.locator("form .cta").click();
  await page.getByRole("button", { name: "Elegir otra herramienta" }).click();
  await expect(page.locator(".drop")).toContainText("sinprograma");
  await axe();
});

test("a locked file with restrictions: merge fails, the files stay, and the next step opens unlock with the locked file", async ({ page, axe }) => {
  await page.goto("/");
  await choose(page, "protegido-restringido.pdf", "b.pdf");
  await page.getByRole("button", { name: "Unir PDF", exact: true }).click();
  await page.locator("form .cta").click();
  await page.getByLabel(/^Contraseña de/).fill("1234");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Un archivo tiene restricciones. Desbloquealo primero." })).toBeVisible();
  await expect(page.locator(".outcome li")).toHaveText(["protegido-restringido.pdf", "b.pdf"]);
  await axe();
  await page.getByRole("button", { name: "Desbloquearlo" }).click();
  await expect(page.getByRole("heading", { name: "Desbloquear PDF" })).toBeVisible();
  await expect(page.locator(".files .name")).toHaveText(["protegido-restringido.pdf"]);
  await expect(page.getByText("Desbloquear también saca las restricciones (imprimir, copiar, editar).")).toBeVisible();
  await axe();
});

test("a locked file without copies: the result says that PDF to image converted it anyway; a file without a lock gets the notice only before", async ({ page, axe }) => {
  const notice = page.getByText("Un archivo no permite copiar. Ringus lo convierte igual.");
  await page.goto("/");
  await choose(page, "protegido-nocopia.pdf");
  await page.getByRole("button", { name: "PDF a imagen" }).click();
  await expect(page.getByRole("heading", { name: "PDF a imagen" })).toBeVisible();
  await expect(notice).toBeHidden(); // inspect cannot see it.
  await page.locator("form .cta").click();
  await page.getByLabel(/^Contraseña de/).fill("1234");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Listo" })).toBeVisible();
  await expect(notice).toBeVisible();
  await axe();
  await page.goto("/");
  await choose(page, "nocopia.pdf");
  await page.getByRole("button", { name: "PDF a imagen" }).click();
  await expect(notice).toBeVisible();
  await page.locator("form .cta").click();
  await expect(page.getByRole("heading", { name: "Listo" })).toBeVisible();
  await expect(notice).toBeHidden();
  await axe();
});

test("unlock of a file with restrictions that opens without a password asks for no password; a locked file still does", async ({ page, axe }) => {
  await page.goto("/");
  await choose(page, "restringido.pdf");
  await page.getByRole("button", { name: "Desbloquear PDF", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Desbloquear PDF" })).toBeVisible();
  await expect(page.locator("form input")).toHaveCount(0);
  await axe();
  await page.locator("form .cta").click();
  await expect(page.getByRole("heading", { name: "Listo" })).toBeVisible();
  await expect(page.getByText("restringido-unlock.pdf")).toBeVisible();
  await expect(page.locator("dialog.password")).toHaveCount(0);
  // A ring that starts with unlock: a field only for a locked file.
  await page.evaluate(() => localStorage.setItem("rings", JSON.stringify([{ id: "r1", name: "Libre", command: "libre", steps: [{ tool: "unlock", options: {} }, { tool: "compress", options: {} }] }])));
  await page.goto("/");
  await choose(page, "restringido.pdf");
  await page.getByRole("button", { name: "Libre" }).click();
  await expect(page.getByRole("heading", { name: "Libre" })).toBeVisible();
  await expect(page.locator("form input[type=password]")).toHaveCount(0);
  await page.goto("/");
  await choose(page, "protegido.pdf");
  await page.getByRole("button", { name: "Libre" }).click();
  await expect(page.getByLabel("Contraseña de protegido.pdf")).toBeVisible();
  await axe();
});

test("a file without copies: PDF to image says that it converts it anyway, also in a ring and in the mini window", async ({ page, axe }) => {
  const notice = page.getByText("Un archivo no permite copiar. Ringus lo convierte igual.");
  await page.goto("/");
  await choose(page, "nocopia.pdf");
  await page.getByRole("button", { name: "PDF a imagen" }).click();
  await expect(notice).toBeVisible();
  await axe();
  // A file that permits copies: no notice.
  await page.goto("/");
  await choose(page, "b.pdf");
  await page.getByRole("button", { name: "PDF a imagen" }).click();
  await expect(page.getByRole("heading", { name: "PDF a imagen" })).toBeVisible();
  await expect(notice).toBeHidden();
  await page.evaluate(() => localStorage.setItem("rings", JSON.stringify([{ id: "r1", name: "Fotos", command: "fotos", steps: [{ tool: "compress", options: {} }, { tool: "pdf_to_image", options: {} }] }])));
  await page.goto("/");
  await choose(page, "nocopia.pdf");
  await page.getByRole("button", { name: "Fotos" }).click();
  await expect(notice).toBeVisible();
  await page.goto("/mini.html");
  await choose(page, "nocopia.pdf");
  await page.getByRole("button", { name: "PDF a imagen" }).click();
  await expect(page.getByRole("heading", { name: "Listo" })).toBeVisible();
  await expect(notice).toBeVisible();
  await axe();
});

test("a new order of the files stays when a late inspection ends", async ({ page }) => {
  await page.goto("/");
  await choose(page, "a.pdf", "b.pdf");
  await page.locator(".drop .cta").click();
  await drag(page, "drop", "tarde.pdf");
  await page.getByRole("button", { name: "Mover b.pdf antes" }).click();
  await expect(page.locator(".files .name")).toHaveText(["b.pdf", "a.pdf", "tarde.pdf"]);
});

test("a file that the user removes during an inspection does not come back", async ({ page }) => {
  await page.goto("/");
  await choose(page, "a.pdf", "b.pdf");
  await page.locator(".drop .cta").click();
  await drag(page, "drop", "tarde.pdf");
  await page.getByRole("button", { name: "Quitar a.pdf" }).click();
  await expect(page.locator(".files .name")).toHaveText(["b.pdf", "tarde.pdf"]);
});

test("a cancelled task does not ask for a password", async ({ page }) => {
  await page.goto("/");
  await choose(page, "tarde-protegido.pdf");
  await expect(page.locator(".pick.first")).toBeVisible();
  await page.locator(".drop .cta").click();
  await page.locator("form .cta").click();
  await page.getByRole("button", { name: "Cancelar" }).click();
  await expect(page.locator(".result h1")).toBeVisible();
  await expect(page.locator("dialog")).toHaveCount(0);
});

test("an inspection from a result does not replace the result of a retry", async ({ page }) => {
  await page.goto("/");
  await choose(page, "lectura.pdf");
  await page.locator(".drop .cta").click();
  await page.locator("form .cta").click();
  const inspected = logged(page, "inspected", "tarde.pdf");
  await drag(page, "drop", "tarde.pdf");
  await page.getByRole("button", { name: "Guardar en otra carpeta" }).click();
  await expect(page.getByRole("heading", { name: "Listo" })).toBeVisible();
  await inspected;
  await expect(page.getByRole("heading", { name: "Listo" })).toBeVisible();
  await page.getByRole("button", { name: "Abrir los archivos que llegaron" }).click();
  await expect(page.locator(".drop").getByText("tarde.pdf").first()).toBeVisible();
});

for (const path of ["/", "/mini.html"]) {
  test(`${path}: a drop on a result also opens the files that wait`, async ({ page }) => {
    await page.goto(path);
    await choose(page, "lento.pdf");
    await page.locator(path === "/" ? ".drop .cta" : ".tools .cta").click();
    if (path === "/") await page.locator("form .cta").click();
    await expect(page.getByRole("progressbar")).toBeVisible();
    await drag(page, "drop", "b.pdf");
    await page.getByRole("button", { name: "Cancelar" }).click();
    await expect(page.getByRole("button", { name: "Abrir los archivos que llegaron" })).toBeVisible();
    await drag(page, "drop", "c.pdf");
    await expect(page.locator(".drop").getByText("2 PDF")).toBeVisible();
  });
}

test("an error after a handoff does not lose its files", async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem("handoff", JSON.stringify([{ tool: "extract", paths: ["/demo/a.pdf"] }]));
    const read = Storage.prototype.getItem;
    let taken = false;
    Storage.prototype.getItem = function (key) {
      if (key === "handoff" && taken) throw "internal";
      taken ||= key === "handoff";
      return read.call(this, key);
    };
  });
  await page.goto("/");
  await expect(page.locator(".files .name")).toHaveText(["a.pdf"]);
});

test("a handoff before the list of tools keeps its tool", async ({ page, context }) => {
  const mini = await context.newPage();
  await mini.goto("/mini.html");
  await page.goto("/?tarde");
  await page.waitForTimeout(200);
  await mini.evaluate(() => localStorage.setItem("handoff", JSON.stringify([{ tool: "extract", paths: ["/demo/a.pdf"] }])));
  await expect(page.getByRole("heading", { name: "Extraer páginas" })).toBeVisible();
});

test("the mini window keeps the files that arrive during a handoff", async ({ page }) => {
  await page.goto("/mini.html");
  await choose(page, "tarde.pdf");
  await page.getByRole("button", { name: "Extraer páginas" }).click();
  await drag(page, "drop", "b.pdf");
  await expect(page.locator(".drop").getByText("b.pdf").first()).toBeVisible(); // After the handoff.
});

test("the mini window sends only the failed files to the main window", async ({ page }) => {
  await page.goto("/mini.html");
  await choose(page, "bien.pdf", "roto.pdf");
  await page.getByRole("button", { name: "Comprimir PDF" }).click();
  await page.getByRole("button", { name: "Abrir Ringus" }).click();
  await expect(page.getByRole("heading", { name: "Soltá tus archivos" })).toBeVisible();
  await page.goto("/");
  await expect(page.locator(".files .name")).toHaveText(["roto.pdf"]);
});

test("the text above the pages agrees with the page list", async ({ page }) => {
  await page.goto("/");
  await choose(page, "a.pdf");
  await page.getByRole("button", { name: "Rotar PDF" }).click();
  const status = page.locator(".pages [role=status]");
  const list = page.getByLabel("Páginas", { exact: true });
  await expect(status).toHaveText("Todas las páginas");
  await list.fill("1-2");
  await list.blur();
  await expect(status).toHaveText("2 de 12 páginas");

  await page.getByRole("button", { name: "Volver" }).click();
  await page.getByRole("button", { name: "Extraer páginas" }).click();
  await page.getByRole("button", { name: "Página 3", exact: true }).click();
  await expect(status).toHaveText("1 de 12 páginas");
  await list.fill("");
  await list.blur();
  await expect(status).toHaveText("0 de 12 páginas");
  await expect(page.getByText("Elegí al menos una página")).toBeVisible();
});

test("the preview in the settings shows the fire when the animation is off", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/");
  await page.getByRole("button", { name: "Ajustes" }).click();
  const colors = await page.locator(".preview canvas").evaluate((canvas: HTMLCanvasElement) => canvas.getContext("2d")!.getImageData(0, 0, 56, 56).data.some(Boolean));
  expect(colors).toBe(true);
});

test("the mini window: files that the inspection rejects do not stop the next files", async ({ page }) => {
  await page.goto("/mini.html");
  await expect(page.getByText("Soltá tus archivos")).toBeVisible();
  await drag(page, "drop", ...Array.from({ length: 1001 }, (_, i) => `${i}.pdf`));
  await expect(page.locator("#notice")).not.toHaveText(/^(Mirando…)?$/);
  await drag(page, "drop", "b.pdf");
  await expect(page.locator(".drop").getByText("b.pdf").first()).toBeVisible();
});

test("the files of the mini window keep their order and their tool", async ({ page, context }) => {
  const mini = await context.newPage();
  await page.goto("/");
  await choose(page, "a.pdf", "b.pdf");
  await expect(page.locator(".drop")).toContainText("2 PDF");
  await mini.goto("/");
  const send = (tool: string, ...paths: string[]) =>
    mini.evaluate(([tool, paths]) => localStorage.setItem("handoff", JSON.stringify([{ tool, paths }])), [tool, paths] as const);
  await send("merge", "/demo/b.pdf", "/demo/a.pdf");
  await expect(page.getByRole("heading", { name: "Unir PDF" })).toBeVisible();
  await expect(page.locator(".files .name")).toHaveText(["b.pdf", "a.pdf"]);
});

test("more than 1000 files: the first ones open, and the others wait", async ({ page, context }) => {
  const mini = await context.newPage();
  await page.goto("/");
  await expect(page.getByText("Soltá tus archivos")).toBeVisible();
  await mini.goto("/mini.html");
  await mini.evaluate(() => localStorage.setItem("handoff", JSON.stringify([{ tool: null, paths: Array.from({ length: 1200 }, (_, i) => `/demo/${i}.pdf`) }])));
  await expect(page.locator(".drop")).toContainText("1000 PDF");
  await expect(page.locator("#notice")).toContainText("hasta 1000 archivos");
  await page.getByRole("button", { name: "Quitar archivos" }).click();
  await expect(page.locator(".drop")).toContainText("200 PDF");
});

// My Rings

/** Saves a screenshot for the review, at the two design sizes. */
async function shots(page: Page, name: string) {
  for (const [width, height] of [[1100, 720], [800, 600]] as const) {
    await page.setViewportSize({ width, height });
    await page.screenshot({ path: `.review-shots/${name}-${width}x${height}.png` });
  }
  await page.setViewportSize({ width: 1100, height: 720 });
}

const rings = (page: Page) => page.locator(".my-rings");

test("My Rings: exactly 3 rings have no 'Ver más'", async ({ page, axe }) => {
  await page.addInitScript(() => {
    const ring = (id: string) => ({ id, name: `Anillo ${id}`, steps: [{ tool: "compress", options: { level: "medium" } }] });
    localStorage.setItem("rings", JSON.stringify(["a", "b", "c"].map(ring)));
  });
  await page.goto("/");
  await expect(rings(page).locator(".pick")).toHaveText(["Anillo a", "Anillo b", "Anillo c"]);
  await expect(rings(page).getByRole("button", { name: /Ver más/ })).toHaveCount(0);
  await expect(rings(page).getByRole("button", { name: "Nuevo ring" })).toBeVisible();
  await axe();
});

test("My Rings: 3 of 4 rings, 'Ver más' shows all, and with files only the rings that fit", async ({ page, axe }) => {
  await page.goto("/");
  await expect(rings(page).getByRole("heading", { name: "My Rings" })).toBeVisible();
  await expect(rings(page).locator(".pick")).toHaveCount(3);
  const more = rings(page).getByRole("button", { name: "Ver más (1)" });
  await more.click();
  await expect(rings(page).locator(".pick")).toHaveCount(4);
  await expect(rings(page).getByRole("button", { name: "Ver menos" })).toBeFocused();
  await expect(rings(page).getByRole("button", { name: "Ver menos" })).toHaveAttribute("aria-expanded", "true");
  await axe();

  await choose(page, "a.pdf");
  await expect(rings(page).locator(".pick:enabled")).toHaveText(["Compartir sin rastros", "Confidencial"]);
  await expect(rings(page).getByRole("button", { name: "Listo para mandar" })).toBeDisabled();
  await rings(page).getByRole("button", { name: "Ver menos" }).click();
  await expect(rings(page).locator(".pick")).toHaveText(["Compartir sin rastros", "Confidencial", "Listo para mandar"]);
  await axe();
  await shots(page, "home-rings");
});

test("make, edit and delete a ring", async ({ page, axe }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Nuevo ring" }).click();
  await expect(page.getByRole("heading", { name: "Nuevo ring", level: 1 })).toBeFocused();
  await axe();
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await expect(page.getByText("Poné un nombre.")).toBeVisible();
  await expect(page.getByLabel("Nombre", { exact: true })).toBeFocused();
  await page.getByLabel("Nombre", { exact: true }).fill("Facturas");

  const add = async (tool: string) => {
    await page.getByLabel("Agregar un paso").selectOption({ label: tool });
    await page.getByRole("button", { name: "Agregar", exact: true }).click();
  };
  await add("Comprimir PDF");
  await page.getByRole("radio", { name: "Fuerte, archivo más chico" }).check();
  await add("Proteger PDF");
  await expect(page.getByText("Contraseña nueva: te la pedimos")).toBeVisible();
  await expect(page.getByLabel("Agregar un paso")).toBeHidden();
  await expect(page.getByText("Después de Proteger PDF no puede ir otro paso.")).toBeVisible();
  await axe();
  await shots(page, "editor");

  // Protect first: the next step cannot follow it.
  await page.getByRole("button", { name: "Subir el paso 2, Proteger PDF" }).click();
  await expect(page.getByRole("button", { name: "Subir el paso 2, Comprimir PDF" })).toBeVisible();
  // Rust rejects this order in next_tools: the editor marks the step and explains why no step can be added.
  await expect(page.getByText("Este paso no puede ir acá.")).toBeVisible();
  await expect(page.locator("#add-step-hint")).toHaveText("Hay un paso en un lugar que no sirve.");
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await expect(page.getByText("Este paso no puede ir acá.")).toBeVisible();
  await expect(page.getByRole("alert")).toHaveText("Hay un paso en un lugar que no sirve.");
  await page.getByRole("button", { name: "Bajar el paso 1, Proteger PDF" }).click();
  await expect(page.getByRole("radio", { name: "Fuerte, archivo más chico" })).toBeChecked();
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await expect(page.locator("#notice")).toHaveText("Guardaste «Facturas».");
  await rings(page).getByRole("button", { name: "Ver más (2)" }).click();

  await rings(page).getByRole("button", { name: "Facturas" }).click();
  await expect(page.getByText("Comprimir PDF → Proteger PDF")).toBeVisible();
  await page.getByRole("button", { name: "Editar el ring" }).click();
  await expect(page.getByRole("heading", { name: "Editar ring" })).toBeVisible();
  await page.getByLabel("Nombre", { exact: true }).fill("Facturas del mes");
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await expect(page.getByRole("heading", { name: "Facturas del mes", level: 1 })).toBeVisible();

  // A preset can change too.
  await page.getByRole("button", { name: "Volver" }).click();
  await rings(page).getByRole("button", { name: "Confidencial" }).click();
  await page.getByRole("button", { name: "Editar el ring" }).click();
  await page.getByRole("button", { name: "Borrar el ring" }).click();
  await expect(page.getByRole("dialog", { name: "¿Borrar «Confidencial»?" })).toBeVisible();
  await axe();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.getByRole("button", { name: "Borrar el ring" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Borrar", exact: true }).click();
  await expect(page.locator("#notice")).toHaveText("Borraste «Confidencial».");
  await expect(rings(page).getByRole("button", { name: "Confidencial" })).toHaveCount(0);
});

test("run a ring: the app asks for the passwords at the start, and shows only the final files", async ({ page, axe }) => {
  await page.goto("/");
  await choose(page, "lento.pdf");
  await rings(page).getByRole("button", { name: "Confidencial" }).click();
  await expect(page.getByText("Quitar metadatos → Proteger PDF")).toBeVisible();
  await page.getByRole("button", { name: "Usar el ring" }).click();
  await expect(page.getByText("Escribí una contraseña.")).toBeVisible();
  await axe();
  await page.getByLabel("Contraseña nueva").fill("secreta");
  await page.getByRole("button", { name: "Usar el ring" }).click();
  await expect(page.getByRole("progressbar", { name: "Confidencial" })).toBeVisible();
  await axe();
  await shots(page, "ring-running");
  // The slow file is only for the progress: a quick file gives the result.
  await page.getByRole("button", { name: "Cancelar" }).click();
  await page.getByRole("button", { name: "Empezar de nuevo" }).click();
  await choose(page, "a.pdf");
  await rings(page).getByRole("button", { name: "Confidencial" }).click();
  await page.getByLabel("Contraseña nueva").fill("secreta");
  await page.getByRole("button", { name: "Usar el ring" }).click();
  await expect(page.getByRole("heading", { name: "Listo" })).toBeVisible();
  await expect(page.locator(".outcome li")).toHaveText(["a-protect.pdf"]);

  // A locked input: its password is a field of the form.
  await page.getByRole("button", { name: "Empezar de nuevo" }).click();
  await choose(page, "protegido.pdf", "b.pdf");
  await rings(page).getByRole("button", { name: "Ver más (1)" }).click();
  await rings(page).getByRole("button", { name: "Listo para mandar" }).click();
  await page.getByLabel("Contraseña de protegido.pdf").fill("1234");
  await page.getByRole("button", { name: "Usar el ring" }).click();
  await expect(page.locator(".outcome li")).toHaveText(["protegido-compress.pdf"]);
  await expect(page.locator("dialog")).toHaveCount(0);
  await axe();

  // A chain without a ring: the new file goes to the home screen.
  await page.getByRole("button", { name: "Seguir con otra herramienta" }).click();
  await expect(page.locator(".drop")).toContainText("protegido-compress.pdf");
});

test("the mini window: a ring without a password runs there, a ring with a password opens the main window", async ({ page, axe }) => {
  await page.setViewportSize({ width: 360, height: 440 });
  await page.goto("/mini.html");
  await drag(page, "drop", "a.pdf");
  await expect(page.getByRole("heading", { name: "My Rings" })).toBeVisible();
  await axe();
  await page.getByRole("button", { name: "Compartir sin rastros" }).click();
  await expect(page.getByRole("button", { name: "Mostrar en la carpeta" })).toBeVisible();
  await expect(page.locator(".drop")).toContainText("a-compress.pdf");

  await page.getByRole("button", { name: "Otros archivos" }).click();
  await drag(page, "drop", "a.pdf");
  await page.getByRole("button", { name: "Confidencial" }).click();
  await expect(page.getByRole("heading", { name: "Soltá tus archivos" })).toBeVisible();
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Confidencial", level: 1 })).toBeVisible();
  await expect(page.getByLabel("Contraseña nueva")).toBeVisible();
  await expect(page.locator(".files .name")).toHaveText(["a.pdf"]);
});

test("the mini window: the states of its actions are readable, the most probable first", async ({ page, axe }) => {
  await page.setViewportSize({ width: 360, height: 440 });
  const state = async (name: string, files: string[], noRings = false) => {
    await page.evaluate((empty) => (empty ? localStorage.setItem("rings", "[]") : localStorage.removeItem("rings")), noRings);
    await page.goto("/mini.html");
    await drag(page, "drop", ...files);
    await expect(page.locator(".tools button").first()).toBeVisible();
    // One scroll area that starts with a complete row, and the files are still visible.
    const list = (await page.locator(".tools").boundingBox())!;
    const first = (await page.locator(".tools button").first().boundingBox())!;
    expect(first.y).toBeGreaterThanOrEqual(list.y);
    expect(list.y + list.height).toBeLessThanOrEqual(440);
    const ring = (await page.locator("main canvas").boundingBox())!;
    expect(list.y).toBeGreaterThanOrEqual(ring.y + ring.height);
    expect(first.height).toBeGreaterThanOrEqual(44);
    await expect(page.getByRole("button", { name: "Otros archivos" })).toBeInViewport();
    await axe();
    // The full ring burns, also in the small ring. The fire needs some frames to grow after the start of the page.
    const lit = () => page.locator("main canvas").evaluate((canvas: HTMLCanvasElement) => {
      const data = canvas.getContext("2d")!.getImageData(0, 0, 56, 56).data;
      return data.filter((value, i) => i % 4 === 0 && value > 200 && data[i + 1]! > 100).length;
    });
    await expect.poll(lit).toBeGreaterThan(350);
    await page.screenshot({ path: `.review-shots/mini-${name}-360x440.png` });
  };

  await page.goto("/mini.html");
  await state("one-tool", ["informe.docx"]);
  await expect(page.locator(".tools button")).toHaveText(["A Markdown"]);
  await expect(page.locator("main")).not.toHaveClass("compact");

  await state("many-tools", ["a.pdf"], true);
  await expect(page.locator("main")).toHaveClass("compact");
  await expect(page.getByRole("heading", { name: "My Rings" })).toHaveCount(0);

  await state("tools-and-rings", ["a.pdf"]);
  const names = await page.locator(".tools :is(button, h2)").allTextContents();
  expect(names.slice(0, 6)).toEqual(["Comprimir PDF", "Dividir PDF", "Ordenar páginas", "My Rings", "Compartir sin rastros", "Confidencial"]);
  expect(names[6]).toBe("Más herramientas");

  await state("rings-only", ["soloring.pdf"]);
  await expect(page.locator(".tools .cta")).toHaveText("Compartir sin rastros");
});

test("a ring runs each file alone: each locked file has its own password, and a damaged file stops only itself", async ({ page, axe }) => {
  await page.goto("/");
  await choose(page, "protegido.pdf", "protegido2.pdf");
  await rings(page).getByRole("button", { name: "Compartir sin rastros" }).click();
  await page.getByLabel(/^Contraseña de/).fill("1234");
  await page.getByRole("button", { name: "Usar el ring" }).click();
  // The second file has a different password: the app asks for it, one time.
  await expect(page.getByText("Esa contraseña no abre")).toBeVisible();
  await expect(page.getByRole("dialog")).toContainText("protegido2.pdf");
  await axe();
  await page.getByRole("dialog").getByLabel(/^Contraseña de/).fill("5678");
  await page.keyboard.press("Enter");
  await expect(page.locator(".outcome li")).toHaveText(["protegido-compress.pdf", "protegido2-compress.pdf"]);

  await page.getByRole("button", { name: "Empezar de nuevo" }).click();
  await choose(page, "bien.pdf", "roto.pdf");
  await rings(page).getByRole("button", { name: "Compartir sin rastros" }).click();
  await page.getByRole("button", { name: "Usar el ring" }).click();
  await expect(page.getByRole("heading", { name: "Listo, pero faltó algo" })).toBeVisible();
  await expect(page.locator(".outcome li")).toHaveText(["bien-compress.pdf", "roto.pdf"]);
  await axe();
});

test("two locked files with the same password: a ring asks for it one time", async ({ page }) => {
  await page.goto("/");
  await choose(page, "protegido.pdf", "otro-protegido.pdf");
  await rings(page).getByRole("button", { name: "Compartir sin rastros" }).click();
  await expect(page.getByLabel(/^Contraseña de/)).toHaveCount(1);
  await page.getByLabel(/^Contraseña de/).fill("1234");
  await page.getByRole("button", { name: "Usar el ring" }).click();
  await expect(page.locator(".outcome li")).toHaveText(["protegido-compress.pdf", "otro-protegido-compress.pdf"]);
  await expect(page.locator("dialog")).toHaveCount(0);
});

test("no text uses ligatures: in Pixelify Sans, \"fi\" looks like \"A\"", async ({ page }) => {
  for (const path of ["/", "/mini.html"]) {
    await page.goto(path);
    await expect(page.locator(".drop")).toBeVisible();
    const on = await page.evaluate(() => [...document.querySelectorAll("body *")].filter((el) => getComputedStyle(el).fontVariantLigatures !== "none").map((el) => el.tagName));
    expect(on, path).toEqual([]);
  }
});

// The files of a tool that joins them

/** The inputs of each run, in their order. The mock writes them to the console. */
function runs(page: Page) {
  const calls: string[] = [];
  page.on("console", (message) => message.text().startsWith("run ") && calls.push(message.text()));
  return calls;
}

test("merge: the cards keep the order of a drag and of the keyboard, and run() gets that order", async ({ page, axe }) => {
  const calls = runs(page);
  await page.goto("/");
  await choose(page, "a.pdf", "b.pdf", "c.pdf", "d.pdf", "e.pdf");
  await page.locator(".drop .cta").click();
  await expect(page.getByRole("heading", { name: "Unir PDF" })).toBeVisible();
  const names = page.locator(".file-grid .name");
  await expect(names).toHaveText(["a.pdf", "b.pdf", "c.pdf", "d.pdf", "e.pdf"]);
  await expect(page.locator(".file-grid .number")).toHaveText(["1", "2", "3", "4", "5"]);
  await expect(page.locator(".file-grid img")).toHaveCount(5);
  await axe();

  // The pointer: e.pdf goes to the start.
  const target = (await page.locator(".file-grid .thumb").first().boundingBox())!;
  await page.locator(".file-grid .thumb").nth(4).hover();
  await page.mouse.down();
  await page.mouse.move(target.x + 10, target.y + 20, { steps: 10 });
  await page.mouse.up();
  await expect(names).toHaveText(["e.pdf", "a.pdf", "b.pdf", "c.pdf", "d.pdf"]);
  await expect(page.getByText("e.pdf ahora es el 1")).toBeVisible();

  // The keyboard: the arrows go to the next card, Enter moves the file.
  await page.getByRole("button", { name: "Mover a.pdf después" }).focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("button", { name: "Mover b.pdf después" })).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("Enter");
  await expect(names).toHaveText(["e.pdf", "b.pdf", "a.pdf", "c.pdf", "d.pdf"]);
  await expect(page.getByRole("button", { name: "Mover a.pdf después" })).toBeFocused();
  await page.getByRole("button", { name: "Quitar c.pdf" }).click();
  await expect(names).toHaveText(["e.pdf", "b.pdf", "a.pdf", "d.pdf"]);

  await page.locator("form .cta").click();
  await expect(page.getByRole("heading", { name: "Listo" })).toBeVisible();
  expect(calls).toEqual(["run merge e.pdf b.pdf a.pdf d.pdf"]);
});

test("merge: a locked PDF shows a lock, a damaged file a neutral page, and an image its picture", async ({ page, axe }) => {
  await page.goto("/");
  await choose(page, "protegido.pdf", "roto.pdf", "foto.jpg");
  await page.locator(".pick", { hasText: "Unir PDF" }).click();
  const card = (index: number) => page.locator(".file-grid .page").nth(index);
  await expect(card(0).locator(".icon.lock")).toBeVisible();
  await expect(card(1).locator(".blank")).toBeVisible();
  await expect(card(2).locator("img")).toBeVisible();
  await axe();
});

// macOS: the app keeps the area of the three window buttons free. The test is the same on each system.
test.describe("on macOS", () => {
test.use({ userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)" });
// The buttons of macOS: the test sets the platform, so that CI on Linux checks the same layout.
test.describe("macOS", () => {
test.use({ userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)" });
for (const [width, height] of [[1100, 720], [1400, 900]] as const) {
  test(`the tool screen and the ring editor are in the center of the window: ${width} x ${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await page.goto("/");
    await choose(page, ...Array.from({ length: 5 }, (_, i) => `parte-${i + 1}.pdf`));
    await page.locator(".drop .cta").click();
    const centered = async () => {
      const box = (await page.locator("#app").boundingBox())!;
      expect(Math.abs(box.x - (width - box.x - box.width))).toBeLessThanOrEqual(1);
      // The buttons of macOS: the back link is below them.
      expect((await page.getByRole("button", { name: "Volver" }).boundingBox())!.y).toBeGreaterThanOrEqual(28);
    };
    await centered();
    await expect(page.locator(".file-grid img")).toHaveCount(5);
    await page.screenshot({ path: `.review-shots/merge-5-${width}x${height}.png` });
    await page.getByRole("button", { name: "Agregar archivos" }).waitFor();
    await drag(page, "drop", ...Array.from({ length: 7 }, (_, i) => `foto-${i + 1}.jpg`));
    await expect(page.locator(".file-grid .page")).toHaveCount(12);
    await expect(page.locator(".file-grid img").nth(6)).toBeVisible();
    await page.screenshot({ path: `.review-shots/merge-12-${width}x${height}.png` });

    await page.getByRole("button", { name: "Volver" }).click();
    await page.getByRole("button", { name: "Nuevo ring" }).click();
    await page.getByLabel("Agregar un paso").selectOption({ label: "Unir PDF" });
    await page.getByRole("button", { name: "Agregar", exact: true }).click();
    await centered();
    await page.screenshot({ path: `.review-shots/editor-${width}x${height}.png` });
  });
}
});
});

test("with files, a new ring that fits is active after the save, and the editor checks the name and keeps the focus", async ({ page }) => {
  await page.goto("/");
  await choose(page, "a.pdf");
  await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
  const name = page.getByLabel("Nombre", { exact: true });
  await name.fill("confidencial");
  await name.blur();
  await expect(name).toHaveAttribute("aria-invalid", "true");
  await expect(page.getByText("Ya tenés un ring con ese nombre.")).toBeVisible();
  await name.fill("Comprimir fuerte");

  const add = async (tool: string) => {
    await page.getByLabel("Agregar un paso").selectOption({ label: tool });
    await page.getByRole("button", { name: "Agregar", exact: true }).click();
  };
  await add("Quitar metadatos");
  await add("Comprimir PDF");
  await add("Reparar PDF");
  // A move keeps the focus on the moved step, at its new place.
  await page.getByRole("button", { name: "Subir el paso 3, Reparar PDF" }).click();
  await expect(page.getByRole("button", { name: "Subir el paso 2, Reparar PDF" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Bajar el paso 1, Reparar PDF" })).toBeFocused();
  // A remove puts the focus on the next step.
  await page.getByRole("button", { name: "Quitar el paso 1, Reparar PDF" }).click();
  await expect(page.getByRole("button", { name: "Quitar el paso 1, Quitar metadatos" })).toBeFocused();

  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await rings(page).getByRole("button", { name: "Ver más (2)" }).click();
  await expect(rings(page).getByRole("button", { name: "Comprimir fuerte" })).toBeEnabled();
  await rings(page).getByRole("button", { name: "Comprimir fuerte" }).click();
  await expect(page.getByText("Este ring no sirve para estos archivos.")).toHaveCount(0);
});

test("a Split step in 'each page' mode never keeps a hidden page list", async ({ page }) => {
  const calls = runs(page);
  await page.addInitScript(() => {
    if (localStorage.getItem("rings")) return;
    // A ring of an older version: "each" mode with a page list.
    localStorage.setItem("rings", JSON.stringify([{ id: "old", name: "Viejo", steps: [{ tool: "split", options: { mode: "each", pages: "2" } }] }]));
  });
  await page.goto("/");
  await choose(page, "a.pdf");
  await rings(page).getByRole("button", { name: "Viejo" }).click();
  await page.getByRole("button", { name: "Usar el ring" }).click();
  await expect(page.getByRole("heading", { name: "Listo" })).toBeVisible();
  expect(calls).toEqual(["run split a.pdf {\"mode\":\"each\"}"]);

  // The editor: ranges with a page list, then back to each page.
  await page.getByRole("button", { name: "Empezar de nuevo" }).click();
  await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
  await page.getByLabel("Nombre", { exact: true }).fill("Partes");
  await page.getByLabel("Agregar un paso").selectOption({ label: "Dividir PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  await page.getByRole("radio", { name: "Las partes que elija" }).check();
  await page.getByLabel("Páginas").fill("2");
  await page.getByLabel("Páginas").blur();
  await page.getByRole("radio", { name: "Un archivo por página" }).check();
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await expect(page.locator("#notice")).toHaveText("Guardaste «Partes».");
  const saved = await page.evaluate(() => JSON.parse(localStorage.getItem("rings")!).find((ring: { name: string }) => ring.name === "Partes"));
  expect(saved.steps).toEqual([{ tool: "split", options: { mode: "each" } }]);
});

test("a late save of a ring refreshes the rings, but does not close a newer editor", async ({ page }) => {
  await page.goto("/");
  await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
  await page.getByLabel("Nombre", { exact: true }).fill("tarde");
  await page.getByLabel("Agregar un paso").selectOption({ label: "Comprimir PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  const saved = logged(page, "save_ring", "tarde");
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await page.getByRole("button", { name: "Volver" }).click();
  await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
  await page.getByLabel("Nombre", { exact: true }).fill("Otro");
  await saved;
  await expect(page.getByRole("heading", { name: "Nuevo ring", level: 1 })).toBeVisible();
  await expect(page.getByLabel("Nombre", { exact: true })).toHaveValue("Otro");
  await page.getByRole("button", { name: "Volver" }).click();
  await rings(page).getByRole("button", { name: /Ver más/ }).click();
  await expect(rings(page).getByRole("button", { name: "tarde" })).toBeVisible();
});

test("a step change during a late save keeps the editor open, and the next save updates the same ring", async ({ page }) => {
  await page.goto("/");
  await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
  await page.getByLabel("Nombre", { exact: true }).fill("tarde");
  for (const tool of ["Comprimir PDF", "Rotar PDF"]) {
    await page.getByLabel("Agregar un paso").selectOption({ label: tool });
    await page.getByRole("button", { name: "Agregar", exact: true }).click();
  }
  const saved = logged(page, "save_ring", "tarde");
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await page.getByRole("button", { name: "Quitar el paso 2, Rotar PDF" }).click();
  await saved;
  await expect(page.getByRole("heading", { name: "Nuevo ring", level: 1 })).toBeVisible();
  await expect(page.locator(".step")).toHaveCount(1);
  const again = logged(page, "save_ring", "tarde");
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await again;
  await expect(page.getByRole("heading", { name: "Ringus" })).toBeVisible();
  const stored = await page.evaluate(() => JSON.parse(localStorage.getItem("rings")!) as { name: string; steps: unknown[] }[]);
  expect(stored.filter((ring) => ring.name === "tarde").map((ring) => ring.steps.length)).toEqual([1]);
});

test("a late inspection after a ring save does not replace the tools of newer files", async ({ page }) => {
  await page.goto("/");
  const first = logged(page, "inspected", "tarde.pdf");
  await choose(page, "tarde.pdf");
  await first;
  await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
  await page.getByLabel("Nombre", { exact: true }).fill("Otro");
  await page.getByLabel("Agregar un paso").selectOption({ label: "Comprimir PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  const late = logged(page, "inspected", "tarde.pdf");
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await page.getByRole("button", { name: "Volver" }).click();
  await page.getByRole("button", { name: "Quitar archivos" }).click();
  await choose(page, "solo.docx");
  await expect(page.getByRole("button", { name: "A Markdown" }).first()).toBeEnabled();
  await late; // The page uses the late result in the same task, before the next check of the test.
  await expect(page.getByRole("button", { name: "Comprimir PDF" })).toBeDisabled();
});

test("the mini window runs the ring that Rust checked; a ring that changed after the inspection stops, and its next step shows the new version", async ({ page }) => {
  await page.goto("/mini.html");
  const ring = (tool: string) => [{ id: "r1", name: "Ring1", command: "ring1", steps: [{ tool, options: {} }] }];
  await page.evaluate((list) => localStorage.setItem("rings", JSON.stringify(list)), ring("image_to_pdf"));
  await choose(page, "tarde.pdf");
  // During the slow inspection: Rust reads this version.
  await page.evaluate((list) => localStorage.setItem("rings", JSON.stringify(list)), ring("compress"));
  await expect(page.getByRole("button", { name: "Ring1" })).toBeVisible();
  await page.evaluate((list) => localStorage.setItem("rings", JSON.stringify(list)), ring("rotate"));
  // The ring changed after the inspection: Rust refuses the old steps, and the next step shows the new version.
  await page.getByRole("button", { name: "Ring1" }).click();
  await expect(page.getByText("Este ring cambió o se borró después de que lo abriste.")).toBeVisible();
  await page.getByRole("button", { name: "Abrirlo de nuevo" }).click();
  const ran = logged(page, "run");
  await page.getByRole("button", { name: "Ring1" }).click();
  expect((await ran).text()).toContain("run rotate");
  await expect(page.getByRole("heading", { name: "Listo" })).toBeVisible();
});

test("the mini window: a ring that changes between two files opens again with only the failed file", async ({ page }) => {
  await page.goto("/mini.html");
  const ring = (tool: string) => [{ id: "r1", name: "Ring1", command: "ring1", steps: [{ tool, options: {} }] }];
  await page.evaluate((list) => localStorage.setItem("rings", JSON.stringify(list)), ring("compress"));
  await choose(page, "a.pdf", "tarde.pdf");
  const second = logged(page, "run", "tarde.pdf"); // The job of the second file waits before its check.
  await page.getByRole("button", { name: "Ring1" }).click();
  await second;
  await page.evaluate((list) => localStorage.setItem("rings", JSON.stringify(list)), ring("rotate"));
  await expect(page.getByText("Este ring cambió o se borró después de que lo abriste.")).toBeVisible();
  await page.getByRole("button", { name: "Abrirlo de nuevo" }).click();
  await expect(page.getByRole("button", { name: "Ring1" })).toBeVisible();
  await expect(page.locator(".drop .file")).toContainText("tarde.pdf");
  await expect(page.locator(".drop .file")).not.toContainText("a.pdf");
});

test("a second click on save during a late save does not make a copy of a new ring", async ({ page }) => {
  await page.goto("/");
  await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
  await page.getByLabel("Nombre", { exact: true }).fill("tarde");
  await page.getByLabel("Agregar un paso").selectOption({ label: "Comprimir PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  const saved = logged(page, "save_ring", "tarde");
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await page.getByLabel("Nombre", { exact: true }).fill("tarde dos");
  // A new step draws the editor again, with an enabled save button.
  await page.getByLabel("Agregar un paso").selectOption({ label: "Rotar PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await saved;
  // The editor stays open with the changes. The saved ring keeps its command, also after the new name.
  await expect(page.getByLabel("Nombre en la terminal")).toHaveValue("tarde");
  // The next save updates the same ring. A second save of the first click would also log "tarde dos", and earlier.
  const updated = logged(page, "save_ring", "tarde dos");
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await updated;
  const stored = await page.evaluate(() => JSON.parse(localStorage.getItem("rings")!) as { name: string; command: string }[]);
  expect(stored.filter((ring) => ring.name.startsWith("tarde")).map((ring) => [ring.name, ring.command])).toEqual([["tarde dos", "tarde"]]);
});

test("typing in the name during a late save: the focus and the text stay, and the command stays", async ({ page }) => {
  await page.goto("/");
  await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
  const name = page.getByLabel("Nombre", { exact: true });
  await name.fill("tarde");
  await page.getByLabel("Agregar un paso").selectOption({ label: "Comprimir PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  const saved = logged(page, "save_ring", "tarde");
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await name.focus();
  await page.keyboard.type(" dos");
  await saved;
  await expect(page.getByLabel("Nombre en la terminal")).toHaveValue("tarde");
  await expect(name).toBeFocused();
  await page.keyboard.type(" tres");
  await expect(name).toHaveValue("tarde dos tres");
});

test("a save that fails after a step change shows its error on the editor of the page", async ({ page }) => {
  await page.goto("/");
  await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
  await page.getByLabel("Nombre", { exact: true }).fill("tarde");
  await page.getByLabel("Agregar un paso").selectOption({ label: "Comprimir PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  // Another window saves a ring with the same command: the app does not know it yet, Rust refuses the save.
  await page.evaluate(() => localStorage.setItem("rings", JSON.stringify([{ id: "x", name: "Otro", command: "tarde", steps: [{ tool: "compress", options: {} }] }])));
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await page.getByLabel("Agregar un paso").selectOption({ label: "Rotar PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  await expect(page.locator(".ring-panel > .error")).toHaveText("No se pudo guardar. Revisá el orden de los pasos y las opciones.");
});

test("a new order of the file cards during the refresh after a save keeps the refreshed rings", async ({ page }) => {
  await page.goto("/");
  const first = logged(page, "inspected", "tarde.pdf");
  await choose(page, "tarde.pdf", "b.pdf");
  await first;
  await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
  await page.getByLabel("Nombre", { exact: true }).fill("Otro");
  await page.getByLabel("Agregar un paso").selectOption({ label: "Comprimir PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  const refreshed = logged(page, "inspected", "tarde.pdf");
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await page.getByRole("button", { name: "Volver" }).click();
  await page.getByRole("button", { name: "Unir PDF", exact: true }).click();
  await page.getByRole("button", { name: "Mover b.pdf antes" }).click();
  await refreshed; // The page uses the result in the same task, before the next check of the test.
  await page.getByRole("button", { name: "Volver" }).click();
  await rings(page).getByRole("button", { name: /Ver más/ }).click();
  await expect(rings(page).getByRole("button", { name: "Otro" })).toBeEnabled();
});

test("a save that works and a refresh that fails: the next save updates the same ring", async ({ page }) => {
  await page.goto("/");
  // The first read of the rings after each save fails.
  await failNextRingsRead(page);
  await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
  await page.getByLabel("Nombre", { exact: true }).fill("tarde");
  await page.getByLabel("Agregar un paso").selectOption({ label: "Comprimir PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await expect(page.locator(".ring-panel > .error")).not.toBeEmpty();
  await page.getByLabel("Nombre", { exact: true }).fill("tarde dos");
  const saved = logged(page, "save_ring", "tarde dos");
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await saved;
  const stored = await page.evaluate(() => JSON.parse(localStorage.getItem("rings")!) as { name: string; command: string }[]);
  expect(stored.filter((ring) => ring.name.startsWith("tarde")).map((ring) => [ring.name, ring.command])).toEqual([["tarde dos", "tarde"]]);
});

test("two reloads of the rings overlap: the earlier one that ends last does not replace the newer result", async ({ page }) => {
  await page.goto("/");
  await choose(page, "b.pdf");
  await expect(page.locator(".drop")).toContainText("b.pdf");
  const held = await holdNext(page);
  const newRing = async (name: string) => {
    await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
    await page.getByLabel("Nombre", { exact: true }).fill(name);
    await page.getByLabel("Agregar un paso").selectOption({ label: "Comprimir PDF" });
    await page.getByRole("button", { name: "Agregar", exact: true }).click();
    await page.getByRole("button", { name: "Guardar el ring" }).click();
  };
  await newRing("Uno"); // Its reload waits.
  await page.getByRole("button", { name: "Volver" }).click();
  await newRing("Dos");
  await expect(page.getByRole("heading", { name: "Ringus" })).toBeVisible();
  await held.release();
  await rings(page).getByRole("button", { name: /Ver más/ }).click();
  await expect(rings(page).getByRole("button", { name: "Dos" })).toBeEnabled();
});

test("a saved ring with a new step and a refresh that fails: the old definition stops with ring_changed, and the next step opens the new one", async ({ page }) => {
  await page.goto("/");
  await choose(page, "b.pdf");
  await rings(page).getByRole("button", { name: "Compartir sin rastros" }).click();
  await page.getByRole("button", { name: "Editar el ring" }).click();
  await page.getByLabel("Agregar un paso").selectOption({ label: "Rotar PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  await failNextRingsRead(page);
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await expect(page.locator(".ring-panel > .error")).not.toBeEmpty();
  await page.getByRole("button", { name: "Volver" }).click();
  await page.getByRole("button", { name: "Usar el ring" }).click();
  await expect(page.getByRole("heading", { name: "Este ring cambió o se borró después de que lo abriste." })).toBeVisible();
  await page.getByRole("button", { name: "Abrirlo de nuevo" }).click();
  await expect(page.getByText("Quitar metadatos → Comprimir PDF → Rotar PDF", { exact: true })).toBeVisible();
});
test("a deleted ring with a refresh that fails: the editor closes, and the ring does not run", async ({ page }) => {
  await page.goto("/");
  await choose(page, "b.pdf");
  await rings(page).getByRole("button", { name: "Compartir sin rastros" }).click();
  await page.getByRole("button", { name: "Editar el ring" }).click();
  await failNextRingsRead(page);
  await page.getByRole("button", { name: "Borrar el ring" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Borrar", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Ringus" })).toBeVisible();
  await expect(page.locator("#notice")).toContainText("Borraste «Compartir sin rastros».");
  await expect(rings(page).getByRole("button", { name: "Compartir sin rastros" })).toHaveCount(0);
});

test("an open ring screen during a save: the old steps stop with ring_changed, and the next step opens the new version", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("rings", JSON.stringify([{ id: "t", name: "tarde x", command: "tarde-x", steps: [{ tool: "compress", options: {} }] }])));
  await page.goto("/");
  await choose(page, "b.pdf");
  await rings(page).getByRole("button", { name: "tarde x" }).click();
  await page.getByRole("button", { name: "Editar el ring" }).click();
  await page.getByLabel("Agregar un paso").selectOption({ label: "Rotar PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  const saved = logged(page, "save_ring", "tarde x");
  await page.getByRole("button", { name: "Guardar el ring" }).click(); // A slow save.
  await page.getByRole("button", { name: "Volver" }).click(); // The ring screen with the old steps.
  await expect(page.getByText("Comprimir PDF", { exact: true })).toBeVisible();
  await saved;
  await page.getByRole("button", { name: "Usar el ring" }).click();
  await expect(page.getByRole("heading", { name: "Este ring cambió o se borró después de que lo abriste." })).toBeVisible();
  await page.getByRole("button", { name: "Abrirlo de nuevo" }).click();
  await expect(page.getByText("Comprimir PDF → Rotar PDF", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Usar el ring" }).click();
  await expect(page.getByRole("heading", { name: "Listo" })).toBeVisible();
});

test("a failed delete of a ring shows its error on the editor of the page, and the editor stays", async ({ page }) => {
  await page.goto("/");
  // The next delete waits, then fails (the same module as the app: the mock of Vite).
  await page.evaluate(async () => {
    const url = "/src/mock.ts";
    const { mock } = await import(/* @vite-ignore */ url);
    const win = window as unknown as Record<string, () => void>;
    mock.deleteRing = () => new Promise<void>((_, fail) => (win.fail_delete = () => fail("internal")));
  });
  await rings(page).getByRole("button", { name: "Compartir sin rastros" }).click();
  await page.getByRole("button", { name: "Editar el ring" }).click();
  await page.getByRole("button", { name: "Borrar el ring" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Borrar", exact: true }).click();
  // During the delete, a step change draws the editor again.
  await page.getByLabel("Agregar un paso").selectOption({ label: "Rotar PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  await page.waitForFunction(() => "fail_delete" in window);
  await page.evaluate(() => (window as unknown as Record<string, () => void>).fail_delete!());
  await expect(page.locator(".ring-panel > .error")).toHaveText("Algo falló en la aplicación. Tus archivos originales no cambiaron.");
  await expect(page.getByRole("heading", { name: "Editar ring", level: 1 })).toBeVisible();
});

test("two reloads of the list of rings overlap: the earlier list that ends last does not replace the newer one", async ({ page }) => {
  await page.goto("/");
  const list = await holdNext(page, "listRings");
  const newRing = async (name: string) => {
    await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
    await page.getByLabel("Nombre", { exact: true }).fill(name);
    await page.getByLabel("Agregar un paso").selectOption({ label: "Comprimir PDF" });
    await page.getByRole("button", { name: "Agregar", exact: true }).click();
    await page.getByRole("button", { name: "Guardar el ring" }).click();
  };
  await newRing("Uno"); // Its list waits, without "Dos".
  await page.getByRole("button", { name: "Volver" }).click();
  await newRing("Dos");
  await expect(page.getByRole("heading", { name: "Ringus" })).toBeVisible();
  await list.release();
  await rings(page).getByRole("button", { name: /Ver más/ }).click();
  await expect(rings(page).getByRole("button", { name: "Dos" })).toBeVisible();
});
test("file cards: the focus stays on an enabled button after a move to the edge", async ({ page }) => {
  await page.goto("/");
  await choose(page, "a.pdf", "b.pdf", "c.pdf");
  await page.locator(".drop .cta").click();
  await page.getByRole("button", { name: "Mover b.pdf después" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.locator(".file-grid .name")).toHaveText(["a.pdf", "c.pdf", "b.pdf"]);
  await expect(page.getByRole("button", { name: "Mover b.pdf antes" })).toBeFocused();
  // End goes to the last card. Its forward button is disabled, so another button gets the focus.
  await page.getByRole("button", { name: "Mover a.pdf después" }).focus();
  await page.keyboard.press("End");
  await expect(page.getByRole("button", { name: "Mover b.pdf antes" })).toBeFocused();
});

test("file cards: a preview that failed one time is asked again", async ({ page }) => {
  await page.goto("/");
  await choose(page, "unavez.pdf", "b.pdf");
  await page.locator(".drop .cta").click();
  await expect(page.locator(".file-grid .page").first().locator(".blank")).toBeVisible();
  await page.getByRole("button", { name: "Volver" }).click();
  await page.locator(".drop .cta").click();
  await expect(page.locator(".file-grid .page").first().locator("img")).toBeVisible();
});

test("the command name of a ring follows the name until the user edits it", async ({ page, axe }) => {
  await page.goto("/");
  await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
  const name = page.getByLabel("Nombre", { exact: true });
  const command = page.getByLabel("Nombre en la terminal");
  await name.fill("Año 2026: Facturas");
  await expect(command).toHaveValue("ano-2026-facturas");
  await expect(page.getByText("ringus ring ano-2026-facturas")).toBeVisible();
  await axe();

  await command.fill("Mal nombre");
  await command.blur();
  await expect(command).toHaveAttribute("aria-invalid", "true");
  await expect(page.getByText("Usá minúsculas sin acentos")).toBeVisible();
  await command.fill("listo-para-mandar");
  await command.blur();
  await expect(page.getByText("Otro ring ya usa ese nombre en la terminal.")).toBeVisible();
  await command.fill("facturas");
  await command.blur();
  await expect(command).toHaveAttribute("aria-invalid", "false");
  // Edited: a new name does not change it.
  await name.fill("Facturas del mes");
  await expect(command).toHaveValue("facturas");

  await page.getByLabel("Agregar un paso").selectOption({ label: "Comprimir PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  await expect(command).toHaveValue("facturas");
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await expect(page.locator("#notice")).toHaveText("Guardaste «Facturas del mes».");
  const saved = await page.evaluate(() => JSON.parse(localStorage.getItem("rings")!).find((ring: { name: string }) => ring.name === "Facturas del mes"));
  expect(saved.command).toBe("facturas");

  // A saved ring keeps its command when the user changes its name: scripts can use it.
  await rings(page).getByRole("button", { name: /Ver más/ }).click();
  await rings(page).getByRole("button", { name: "Confidencial" }).click();
  await page.getByRole("button", { name: "Editar el ring" }).click();
  await expect(command).toHaveValue("confidencial");
  await name.fill("Secreto");
  await expect(command).toHaveValue("confidencial");
});

test("a late save or delete of a ring shows the new list on the home screen, and the focus stays", async ({ page }) => {
  await page.goto("/");
  await rings(page).getByRole("button", { name: "Nuevo ring" }).click();
  await page.getByLabel("Nombre", { exact: true }).fill("tarde");
  await page.getByLabel("Agregar un paso").selectOption({ label: "Comprimir PDF" });
  await page.getByRole("button", { name: "Agregar", exact: true }).click();
  const saved = logged(page, "save_ring", "tarde");
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await page.getByRole("button", { name: "Volver" }).click();
  await expect(rings(page).getByRole("button", { name: "Ver más (1)" })).toBeVisible();
  await rings(page).getByRole("button", { name: "Nuevo ring" }).focus();
  await saved;
  await expect(rings(page).getByRole("button", { name: "Ver más (2)" })).toBeVisible();
  await expect(rings(page).getByRole("button", { name: "Nuevo ring" })).toBeFocused();

  await rings(page).getByRole("button", { name: "Ver más (2)" }).click();
  await rings(page).getByRole("button", { name: "tarde" }).click();
  await page.getByRole("button", { name: "Editar el ring" }).click();
  await page.getByRole("button", { name: "Borrar el ring" }).click();
  const deleted = logged(page, "delete_ring", "tarde");
  await page.getByRole("dialog").getByRole("button", { name: "Borrar", exact: true }).click();
  await page.getByRole("button", { name: "Volver" }).click();
  await page.getByRole("button", { name: "Volver" }).click();
  await expect(page.getByRole("heading", { name: "Ringus" })).toBeVisible();
  await deleted;
  await expect(rings(page).getByRole("button", { name: "tarde" })).toHaveCount(0);
});

test("stored rings without a command get commands that differ", async ({ page }) => {
  await page.addInitScript(() => {
    const ring = (id: string, name: string) => ({ id, name, steps: [{ tool: "compress", options: {} }] });
    if (!localStorage.getItem("rings")) localStorage.setItem("rings", JSON.stringify([ring("x", "A B"), ring("y", "A-B")]));
  });
  await page.goto("/");
  await rings(page).getByRole("button", { name: "A-B" }).click();
  await page.getByRole("button", { name: "Editar el ring" }).click();
  await expect(page.getByLabel("Nombre en la terminal")).toHaveValue("a-b-2");
  await page.getByRole("button", { name: "Guardar el ring" }).click();
  await expect(page.locator("#notice")).toHaveText("Guardaste «A-B».");
});
