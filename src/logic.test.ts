import { expect, test, vi } from "vitest";
import cargo from "../src-tauri/Cargo.toml?raw";
import { version } from "../package.json";
import en from "./en.json";
import es from "./es.json";
import cases from "./command-cases.json";
import { commandOf, freeCommand, validCommand } from "./commands";
import type { FileInfo, Ring, Step } from "./contract";
import { mock, nextTools, tools } from "./mock";
import { badStep, chain, copyNotice, move, secrets, shown } from "./rings";
import { arrangement, formatPages, parsePages, togglePage } from "./pages";
import { createFire } from "./fire";
import { shorten } from "./dom";

test("a page list keeps its order and its parts", () => {
  for (const list of ["1-3,5", "5,1-2", "1-3,4-10", "7"]) expect(formatPages(parsePages(list, 10)!)).toBe(list);
  for (const bad of ["", "0", "3-1", "11", "1,,2", "a", "5@45"]) expect(parsePages(bad, 10)).toBeNull();
});

test("a page list has a maximum of 100000 pages, as in Rust", () => {
  expect(parsePages("1-99999,1")).toHaveLength(100_000);
  expect(parsePages("1-99999,1-2")).toBeNull();
});

test("a rotated page is a part of its own", () => {
  expect(formatPages([{ page: 1 }, { page: 2 }, { page: 3, rotation: 90 }, { page: 4 }])).toBe("1-2,3@90,4");
});

test("the cards of the grid keep the order, the rotation and the removed pages", () => {
  const show = (text: string) => arrangement(text, 5).map(({ page, rotation, on }) => `${on ? "" : "-"}${page}${rotation ? `@${rotation}` : ""}`).join(" ");
  expect(show("")).toBe("1 2 3 4 5");
  expect(show("2,1,3@90,5")).toBe("2 1 3@90 -4 5");
  expect(show("3")).toBe("-1 -2 3 -4 -5");
});

test("toggle adds a page in the document order and removes it again", () => {
  const added = togglePage([{ page: 1 }, { page: 3 }], 2);
  expect(formatPages(added)).toBe("1-3");
  expect(formatPages(togglePage(added, 2))).toBe("1,3");
});

test("a long file name keeps its start and its extension", () => {
  expect(shorten("corto.pdf")).toBe("corto.pdf");
  expect(shorten("contrato-alquiler-2026.pdf")).toBe("contrato-a…2026.pdf");
});

// WCAG 2.3.1: a flash is a general or red change on 25 % of 341 x 256 px. A cell has a maximum of 8 x 8 px.
test.each([false, true])("the fire does not flash (files above the window: %s)", (roused) => {
  const limit = (341 * 256 * 0.25) / 64;
  const fire = createFire();
  fire.light(1);
  fire.rouse(roused);
  for (let i = 0; i < 30; i++) fire.step();
  const linear = (value: number) => ((value / 255 + 0.055) / 1.055) ** 2.4;
  const light = (c: number) => 0.2126 * linear(c & 255) + 0.7152 * linear((c >> 8) & 255) + 0.0722 * linear((c >> 16) & 255);
  const red = (c: number) => (c & 255) / ((c & 255) + ((c >> 8) & 255) + ((c >> 16) & 255) || 1) > 0.6;
  let most = 0;
  for (let i = 0; i < 240; i++) {
    const before = fire.pixels.slice();
    fire.step();
    const count = (changed: (old: number, now: number) => boolean) => before.filter((old, at) => old !== fire.pixels[at] && changed(old, fire.pixels[at]!)).length;
    most = Math.max(most, count((old, now) => light(now) - light(old) >= 0.1), count((old, now) => light(old) - light(now) >= 0.1), count((old, now) => red(now) && !red(old)));
  }
  expect(most).toBeLessThan(limit);
});

test("Settings shows the version of the app", () => {
  expect(cargo).toContain(`\nversion = "${version}"\n`);
});

test("the two languages have the same texts, also for each tool and option", () => {
  expect(Object.keys(en)).toEqual(Object.keys(es));
  for (const { id, options } of tools) {
    expect(es).toHaveProperty([`tool.${id}`]);
    for (const option of options) {
      expect(es).toHaveProperty([`option.${option.id}`]);
      for (const choice of option.choices ?? []) expect(es).toHaveProperty([`choice.${option.id}.${choice}`]);
    }
  }
});

const ring = (id: string, ...steps: string[]): Ring => ({ id, name: id, command: id, steps: steps.map((tool) => ({ tool, options: {} })) });

test("a ring step that cannot follow the steps before it is the bad step", async () => {
  const next = async (before: string[]) => nextTools([], before) ?? [];
  expect(await badStep(ring("a", "merge", "compress", "protect").steps, next)).toBe(-1);
  expect(await badStep(ring("b", "protect", "compress").steps, next)).toBe(1);
  expect(await badStep(ring("c", "compress", "unlock").steps, next)).toBe(1);
});

test("the mock: next_tools follows the files of each step", () => {
  expect(nextTools(["/a.pdf"], [])).not.toContain("merge");
  expect(nextTools(["/a.jpg", "/b.jpg"], ["image_to_pdf"])).toContain("compress");
  expect(nextTools(["/a.pdf"], ["to_markdown"])).toEqual([]);
  // Clean keeps the kind: a photo stays a photo, so compress cannot follow.
  expect(nextTools(["/a.jpg"], ["clean"])).not.toContain("compress");
  expect(nextTools(["/a.pdf"], ["clean"])).toContain("compress");
});

test("the mock: a file with restrictions, as in tools.rs (NEW_ENCRYPTION)", async () => {
  // merge, protect and restrict refuse it. unlock fits it, but it is not the first tool.
  const one = nextTools(["/restringido.pdf"], [])!;
  expect(one).not.toContain("protect");
  expect(one).not.toContain("restrict");
  expect(one).toContain("unlock");
  expect(one[0]).not.toBe("unlock");
  expect(nextTools(["/restringido.pdf", "/b.pdf"], [])).not.toContain("merge");
  expect(nextTools(["/restringido.pdf", "/b.pdf"], ["merge"])).toBeNull();
  // unlock removes the restrictions. A joined file has none.
  expect(nextTools(["/restringido.pdf"], ["unlock"])).toContain("protect");
  // inspect cannot see the restrictions of a locked file: merge stays, and run rejects it.
  expect(nextTools(["/protegido-restringido.pdf", "/b.pdf"], [])).toContain("merge");
  const job = (tool: string, then: string[] = []) => ({
    id: "r", tool, inputs: ["/protegido-restringido.pdf", "/b.pdf"], options: {}, password: "1234",
    // oxlint-disable-next-line unicorn/no-thenable -- The contract names the field "then". It is a list, not a function.
    then: then.map((one) => ({ tool: one, options: {} })),
  });
  await expect(mock.run(job("merge"), () => {})).rejects.toBe("restricted");
  await expect(mock.run(job("compress", ["merge"]), () => {})).rejects.toBe("restricted");
  // The password comes first, as in the worker.
  await expect(mock.run({ ...job("merge"), password: undefined }, () => {})).rejects.toBe("password_required");
  // unlock frees a file with restrictions that opens without a password, without a password. A locked file needs it.
  const unlock = (inputs: string[], password?: string) => mock.run({ id: "u", tool: "unlock", inputs, options: {}, password }, () => {});
  await expect(unlock(["/restringido.pdf"])).resolves.toHaveLength(1);
  await expect(unlock(["/nocopia.pdf"], "otra")).resolves.toHaveLength(1);
  await expect(unlock(["/protegido-restringido.pdf"])).rejects.toBe("password_required");
  // The output of unlock has no restrictions and no password, also when its name says so.
  expect(nextTools(["/restringido-unlock.pdf"], [])).toContain("protect");
  expect(nextTools(["/restringido.pdf"], [])).not.toContain("protect");
  await expect(unlock(["/protegido.pdf"], "1234")).resolves.toEqual(["/protegido-unlock.pdf"]);
  expect(nextTools(["/protegido-unlock.pdf"], [])).toContain("protect");
  await expect(mock.run({ id: "c", tool: "compress", inputs: ["/protegido-unlock.pdf"], options: {} }, () => {})).resolves.toHaveLength(1);
  await expect(mock.run({ ...job("unlock", ["merge"]), inputs: ["/protegido-restringido.pdf", "/protegido.pdf"] }, () => {})).resolves.toHaveLength(1);
});

test("the mock: noCopy only for a PDF without a password that does not permit copies, as in Rust", async () => {
  vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => {} }); // The rings of inspect.
  const { files } = await mock.inspect(["/nocopia.pdf", "/protegido-nocopia.pdf", "/b.pdf", "/nocopia.jpg"]);
  expect(files.map((file) => file.noCopy)).toEqual([true, false, false, false]);
  // A file without copies has restrictions.
  expect(nextTools(["/nocopia.pdf"], [])).not.toContain("protect");
  // The rings that fit come with their definitions.
  const { rings: fit } = await mock.inspect(["/a.pdf", "/b.pdf"]);
  expect(fit.map((ring) => ring.steps.map((step) => step.tool))).toContainEqual(["merge", "compress"]);
  vi.unstubAllGlobals();
  // Progress.notice: one time, for a locked file too, and not after unlock.
  const notices = async (tool: string, inputs: string[], then: string[] = []) => {
    const seen: (string | undefined)[] = [];
    // oxlint-disable-next-line unicorn/no-thenable -- The contract names the field "then". It is a list, not a function.
    await mock.run({ id: "n", tool, inputs, options: {}, password: "1234", then: then.map((one) => ({ tool: one, options: {} })) }, (p) => p.notice && seen.push(p.notice));
    return seen;
  };
  expect(await notices("pdf_to_image", ["/protegido-nocopia.pdf"])).toEqual(["no_copy"]);
  expect(await notices("pdf_to_image", ["/nocopia.pdf"])).toEqual(["no_copy"]);
  expect(await notices("pdf_to_image", ["/b.pdf"])).toEqual([]);
  expect(await notices("compress", ["/nocopia.pdf"])).toEqual([]);
  expect(await notices("unlock", ["/protegido-nocopia.pdf"], ["pdf_to_image"])).toEqual([]);
});

test("the notice of PDF to image: a file without copies, and pdf_to_image after a step that is not unlock", () => {
  const file = (noCopy: boolean): FileInfo => ({ path: "/a.pdf", kind: "pdf", locked: false, noCopy });
  expect(copyNotice([file(false), file(true)], ["pdf_to_image"])).toBe(true);
  expect(copyNotice([file(true)], ["compress", "pdf_to_image"])).toBe(true);
  expect(copyNotice([file(false)], ["pdf_to_image"])).toBe(false);
  expect(copyNotice([file(true)], ["compress"])).toBe(false);
  // unlock removes the restrictions.
  expect(copyNotice([file(true)], ["unlock", "pdf_to_image"])).toBe(false);
});

test("the mock: a job of a ring with other steps than the saved ring stops with ring_changed, as check_ring in jobs.rs", async () => {
  const saved = [{ id: "r", name: "R", command: "r", steps: [{ tool: "compress", options: {} }, { tool: "protect", options: {} }] }];
  vi.stubGlobal("localStorage", { getItem: () => JSON.stringify(saved), setItem: () => {} });
  // oxlint-disable-next-line unicorn/no-thenable -- The contract names the field "then". It is a list, not a function.
  const job = (then: Step[], ring = "r") => mock.run({ id: "j", tool: "compress", inputs: ["/a.pdf"], options: { level: "medium" }, ring, then }, () => {});
  // The default value counts as the missing option. The password is not compared.
  await expect(job([{ tool: "protect", options: { new_password: "x" } }])).resolves.toHaveLength(1);
  await expect(job([{ tool: "protect", options: { new_password: "x" } }, { tool: "rotate", options: {} }])).rejects.toBe("ring_changed");
  await expect(job([{ tool: "restrict", options: { owner_password: "x" } }])).rejects.toBe("ring_changed");
  await expect(job([{ tool: "protect", options: { new_password: "x" } }], "deleted")).rejects.toBe("ring_changed");
  vi.unstubAllGlobals();
});

test("the mock: the order rules of Rust", () => {
  // Each tool one time, no undo of the previous step, unlock only first, protect only last, a maximum of 10 steps.
  expect(nextTools([], ["compress"])).not.toContain("compress");
  expect(nextTools([], ["compress", "clean"])).not.toContain("compress");
  expect(nextTools([], ["image_to_pdf"])).not.toContain("pdf_to_image");
  expect(nextTools([], ["pdf_to_image"])).not.toContain("image_to_pdf");
  expect(nextTools([], ["compress"])).not.toContain("unlock");
  expect(nextTools([], ["protect"])).toEqual([]);
  // An order that Rust rejects: null, the command rejects it with invalid_option.
  expect(nextTools([], ["protect", "compress"])).toBeNull();
  expect(nextTools([], ["compress", "compress"])).toBeNull();
  expect(nextTools(["/a.jpg"], ["compress"])).toBeNull();
  const ten = ["merge", "compress", "clean", "rotate", "repair", "split", "remove", "extract", "organize", "pdf_to_image"];
  expect(nextTools([], ten)).toEqual([]);
});

test("a prefix that next_tools rejects permits no tools: its next step is the bad step", async () => {
  const next = async (before: string[]) => nextTools([], before) ?? Promise.reject("invalid_option");
  expect(await badStep(ring("a", "protect", "compress", "clean").steps, next)).toBe(1);
  await expect(badStep(ring("b", "clean").steps, () => Promise.reject("internal"))).rejects.toBe("internal");
});

test("a ring asks for its passwords, and each step gets only its own", () => {
  const secret = { id: "secret", name: "S", command: "s", steps: [{ tool: "clean", options: {} }, { tool: "protect", options: {} }] };
  expect(secrets(secret, tools).map((option) => option.id)).toEqual(["new_password"]);
  expect(chain(secret, tools, { new_password: "x" })).toEqual({ first: { tool: "clean", options: {} }, rest: [{ tool: "protect", options: { new_password: "x" } }], joins: false });
});

test("a ring joins the files if one of its steps joins: if not, each file runs alone", () => {
  expect(chain(ring("a", "clean", "compress"), tools, {}).joins).toBe(false);
  expect(chain(ring("b", "compress", "merge"), tools, {}).joins).toBe(true);
});

test("My Rings shows 3 rings, the rings that fit first, and all of them on request", () => {
  const list = ["a", "b", "c", "d", "e"].map((id) => ring(id));
  const active = (one: Ring) => ["d", "e"].includes(one.id);
  expect(shown(list, active, false).map((one) => one.id)).toEqual(["d", "e", "a"]);
  expect(shown(list, active, true)).toHaveLength(5);
  expect(move(["a", "b", "c"], 0, 2)).toEqual(["b", "c", "a"]);
});

test("Split keeps its page list only in 'ranges' mode, also in a ring", () => {
  const split = (options: Record<string, string>) => ({ id: "s", name: "S", command: "s", steps: [{ tool: "split", options }] });
  expect(chain(split({ mode: "each", pages: "2" }), tools, {}).first.options).toEqual({ mode: "each" });
  expect(chain(split({ pages: "2" }), tools, {}).first.options).toEqual({});
  expect(chain(split({ mode: "ranges", pages: "2" }), tools, {}).first.options).toEqual({ mode: "ranges", pages: "2" });
});

test("the command name of a ring follows the shared cases of Rust and TypeScript", () => {
  for (const [name, command] of cases.fromName) expect(commandOf(name!)).toBe(command);
  for (const command of cases.valid) expect(validCommand(command)).toBe(true);
  for (const command of cases.invalid) expect(validCommand(command)).toBe(false);
});

test("a derived command that is in use gets a suffix, as in Rust", () => {
  expect(freeCommand("A B", new Set())).toBe("a-b");
  expect(freeCommand("A-B", new Set(["a-b"]))).toBe("a-b-2");
  expect(freeCommand("A B", new Set(["a-b", "a-b-2"]))).toBe("a-b-3");
  expect(freeCommand("日本", new Set())).toBe("ring");
  const long = "a".repeat(40);
  expect(freeCommand(long, new Set([long]))).toBe(`${"a".repeat(38)}-2`);
});
