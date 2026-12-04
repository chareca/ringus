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
  });
}

// Regression tests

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
  await page.getByRole("button", { name: "Ordenar páginas" }).click();
  await page.getByRole("button", { name: "Volver" }).click();
  await page.locator(".pick", { hasText: "Comprimir PDF" }).click();
  await page.waitForTimeout(900);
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
    await page.waitForTimeout(1000);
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
    await drag(page, "drop", "tarde.pdf");
    await start.click();
    const result = page.getByRole("heading", { name: "No se pudo" });
    await expect(result).toBeVisible();
    await page.waitForTimeout(1000);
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
  await page.getByRole("button", { name: "Ordenar páginas" }).click();
  await page.getByRole("button", { name: "Volver" }).click();
  await page.waitForTimeout(900);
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

test("a new order of the files stays when a late inspection ends", async ({ page }) => {
  await page.goto("/");
  await choose(page, "a.pdf", "b.pdf");
  await page.locator(".drop .cta").click();
  await drag(page, "drop", "tarde.pdf");
  await page.getByRole("button", { name: "Subir b.pdf" }).click();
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
  await drag(page, "drop", "tarde.pdf");
  await page.getByRole("button", { name: "Guardar en otra carpeta" }).click();
  await expect(page.getByRole("heading", { name: "Listo" })).toBeVisible();
  await page.waitForTimeout(1000);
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
  await page.waitForTimeout(1000);
  await expect(page.locator(".drop").getByText("b.pdf").first()).toBeVisible();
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
