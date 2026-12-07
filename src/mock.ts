// Development only: the commands of Rust for a normal browser. The file name selects the result:
// "protegido" needs the password 1234 ("protegido2": 5678), "restringido" has restrictions (inspect does not see them in a
// locked file, as in Rust), "nocopia" has restrictions without copies (noCopy, only when it is not locked), "roto" is damaged, "lectura" cannot write, "lento" takes a long time.
// "tarde" has a slow inspection, a slow start of its task and a slow handoff. "hojas" has a slow page count.
// The address "/?tarde" has a slow list of tools.
// "sinprograma" does not find markitdown. "unavez" has a first preview that fails. A ring with "tarde" in its name saves and deletes slowly. "soloring" gets no tools, only rings (a state of the mini window).
// The rings stay in the localStorage of the browser, so that the two windows see the same rings.
import type { Backend } from "./backend";
import { freeCommand, validCommand } from "./commands";
import { normal } from "./rings";
import type { ErrorCode, FileInfo, Handoff, Option, Ring, Step, Tool } from "./contract";

const choice = (id: string, ...choices: string[]): Option => ({ id, kind: "choice", choices, required: false });
const pages = (required = false): Option => ({ id: "pages", kind: "pages", required });
const tool = (id: string, family: Tool["family"], options: Option[] = [], more: Partial<Tool> = {}): Tool =>
  ({ id, family, joins: false, quick: false, options, ...more });

export const tools: Tool[] = [
  tool("merge", "organize", [], { joins: true, quick: true }),
  tool("split", "organize", [choice("mode", "each", "ranges"), pages()], { quick: true }),
  tool("remove", "organize", [pages(true)]),
  tool("extract", "organize", [pages(true)]),
  tool("organize", "organize", [pages(true)]),
  tool("rotate", "organize", [choice("angle", "90", "180", "270"), pages()]),
  tool("compress", "optimize", [choice("level", "medium", "low", "high")], { quick: true }),
  tool("repair", "optimize", [], { quick: true }),
  tool("image_to_pdf", "convert", [choice("size", "fit", "a4"), choice("margin", "none", "small", "large")], { joins: true, quick: true }),
  tool("pdf_to_image", "convert", [choice("mode", "pages", "images"), choice("dpi", "150", "300")], { quick: true }),
  tool("to_markdown", "convert", [], { quick: true }),
  tool("protect", "security", [{ id: "new_password", kind: "password", required: true }]),
  tool("unlock", "security"),
  tool("clean", "security", [], { quick: true }),
  tool("restrict", "security", [choice("print", "no", "yes"), choice("copy", "no", "yes"), choice("edit", "no", "yes"), { id: "owner_password", kind: "password", required: true }]),
];

const fail = (code: ErrorCode) => Promise.reject(code);
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const cancelled = new Set<string>();
/** "unavez": the first preview fails. */
const failedOnce = new Set<string>();

/** The outputs of unlock: they have no password and no restrictions, also when their name says so. */
const unlocked = new Set<string>();

function check(path: string, password?: string): ErrorCode | undefined {
  if (unlocked.has(path)) return undefined;
  const key = path.includes("protegido2") ? "5678" : "1234";
  if (path.includes("protegido") && password !== key) return password ? "wrong_password" : "password_required";
  return path.includes("roto") ? "damaged_file" : undefined;
}

/** A file of a step. restricted: as State in tools.rs. Rust does not send it. */
type State = FileInfo & { restricted: boolean };

/** seeAll: the file is open (run), so its restrictions are known also when it is locked. */
function info(path: string, seeAll = false): State {
  const type = path.split(".").pop()!.toLowerCase();
  const kind = type === "pdf" ? "pdf" : ["jpg", "png"].includes(type) ? "image" : ["docx", "xlsx", "html"].includes(type) ? "document" : "unsupported";
  if (unlocked.has(path)) return { path, kind, locked: false, noCopy: false, restricted: false };
  const locked = path.includes("protegido");
  const pdf = kind === "pdf";
  const restricted = pdf && (path.includes("restringido") || path.includes("nocopia")) && (seeAll || !locked);
  return { path, kind, locked, noCopy: pdf && path.includes("nocopia") && (seeAll || !locked), restricted };
}

/** These tools write a new encryption, so they refuse a file with restrictions (NEW_ENCRYPTION in tools.rs). */
const NEW_ENCRYPTION = ["merge", "protect", "restrict"];

/** The rules of src-tauri/src/tools.rs, in the same order. */
const RULES: { id: string; kinds?: FileInfo["kind"][]; locked?: boolean; min?: number; max?: number }[] = [
  { id: "unlock", locked: true },
  { id: "image_to_pdf", kinds: ["image"] },
  { id: "merge", kinds: ["pdf", "image"], min: 2 },
  { id: "compress" },
  { id: "split" },
  { id: "organize", max: 1 },
  { id: "to_markdown", kinds: ["pdf", "document"], locked: false },
  { id: "pdf_to_image" },
  { id: "rotate" },
  { id: "extract", max: 1 },
  { id: "remove", max: 1 },
  { id: "protect", locked: false },
  { id: "repair" },
  { id: "clean", kinds: ["pdf", "image"] },
  { id: "restrict", locked: false },
];
const fitting = (files: State[]) =>
  RULES.filter(({ id, kinds = ["pdf"], locked, min = 1, max = Infinity }) =>
    files.length >= min && files.length <= max && files.every((file) =>
      kinds.includes(file.kind)
      // unlock: a locked file, or a file with restrictions.
      && (locked === undefined || (locked ? file.locked || file.restricted : !file.locked))
      && !(file.restricted && NEW_ENCRYPTION.includes(id))),
  ).map((rule) => rule.id);

const LAST = ["protect", "restrict", "to_markdown"];
const MAX_STEPS = 10;

/** The order rules of src-tauri/src/tools.rs (check_order). */
function inOrder(steps: string[]) {
  return steps.length <= MAX_STEPS && steps.every((step, i) => {
    const previous = steps[i - 1];
    const undo = (previous === "image_to_pdf" && step === "pdf_to_image") || (previous === "pdf_to_image" && step === "image_to_pdf");
    return !(i > 0 && step === "unlock") && !(i < steps.length - 1 && LAST.includes(step)) && !undo && !steps.slice(0, i).includes(step);
  });
}

/** The files after a step. A tool that joins makes one PDF. Clean keeps the kind. */
function after(files: State[], step: string): State[] {
  const made = step === "pdf_to_image" ? "image" : step === "to_markdown" ? "unsupported" : "pdf";
  const next = files.map((file): State => {
    const kind = step === "clean" ? file.kind : made;
    const pdf = kind === "pdf" && step !== "unlock";
    return { ...file, kind, locked: (file.locked && pdf) || step === "protect", noCopy: file.noCopy && pdf, restricted: (file.restricted && pdf) || step === "restrict" };
  });
  // A joined file has no restrictions: merge refuses them.
  return tools.find((item) => item.id === step)?.joins ? [{ path: "joined.pdf", kind: made, locked: next.some((file) => file.locked), noCopy: false, restricted: false }] : next;
}

/** The files after the steps, or null: a step does not fit. */
function through(files: State[], steps: string[]) {
  for (const step of steps) {
    if (!fitting(files).includes(step)) return null;
    files = after(files, step);
  }
  return files;
}

/**
 * The command next_tools. null: Rust rejects the steps (invalid_option).
 * Without files (the ring editor): only the rules of the order apply.
 */
export function nextTools(paths: string[], steps: string[]): string[] | null {
  if (!inOrder(steps)) return null;
  const files = paths.length ? through(paths.map((path) => info(path)), steps) : [];
  if (!files) return null;
  if (steps.length >= MAX_STEPS || LAST.includes(steps.at(-1) ?? "")) return [];
  const ids = (paths.length ? fitting(files) : RULES.map((rule) => rule.id)).filter((id) => inOrder([...steps, id]));
  // For a file with restrictions, unlock is possible, but it is not the most probable tool.
  if (paths.length && ids[0] === "unlock" && !paths.some((path) => info(path).locked)) ids.push(ids.shift()!);
  return ids;
}

// As in src-tauri/src/rings.rs: the default options, and a strong compression for the photos.
const step = (tool: string, options: Record<string, string> = {}) => ({ tool, options });
const PRESETS: Omit<Ring, "command">[] = [
  { id: "preset1", name: "Listo para mandar|Ready to send", steps: [step("merge"), step("compress")] },
  { id: "preset2", name: "Fotos a PDF liviano|Photos to a light PDF", steps: [step("image_to_pdf"), step("compress", { level: "high" })] },
  { id: "preset3", name: "Compartir sin rastros|Share without traces", steps: [step("clean"), step("compress")] },
  { id: "preset4", name: "Confidencial|Confidential", steps: [step("clean"), step("protect")] },
];

/**
 * The saved rings. A ring of a test, or of an older version, without a command gets one from its name, as in Rust:
 * first the explicit commands, then a derived command that no other ring uses.
 */
function rings(): Ring[] {
  const saved: (Omit<Ring, "command"> & { command?: string })[] | null = JSON.parse(localStorage.getItem("rings") ?? "null");
  const es = navigator.language.startsWith("es");
  const list: (Omit<Ring, "command"> & { command?: string })[] = saved ?? PRESETS.map((ring) => ({ ...ring, name: ring.name.split("|")[es ? 0 : 1]! }));
  const used = new Set(list.flatMap((ring) => (ring.command ? [ring.command] : [])));
  return list.map((ring) => {
    if (ring.command) return { ...ring, command: ring.command };
    const command = freeCommand(ring.name, used);
    used.add(command);
    return { ...ring, command };
  });
}
const keep = (list: Ring[]) => localStorage.setItem("rings", JSON.stringify(list));

/** The ring fits the files: each step can follow the steps before it. */
const fits = (paths: string[], ring: Ring) => ring.steps.every((one, i) => nextTools(paths, ring.steps.slice(0, i).map((s) => s.tool))?.includes(one.tool));

/** Step::same_as of tools.rs: the same tool, and the same value of each option that a ring keeps (not the passwords). A missing option has its default. */
function same(one: Step, two: Step) {
  const [a, b] = [normal(one), normal(two)];
  const value = (step: Step, option: Option) => step.options[option.id] ?? option.choices?.[0] ?? "";
  const tool = tools.find((item) => item.id === a.tool);
  return !!tool && a.tool === b.tool && tool.options.filter((option) => option.kind !== "password").every((option) => value(a, option) === value(b, option));
}

const handoffs = (): Handoff[] => JSON.parse(localStorage.getItem("handoff") ?? "[]");

export const mock: Backend = {
  async listTools() {
    if (location.search === "?tarde") await wait(700);
    return tools;
  },
  async inspect(paths) {
    if (paths.length > 1000) return fail("unsupported_file");
    const files = paths.map((path): FileInfo => {
      const { restricted: _, ...file } = info(path);
      return file; // Rust does not send the restrictions.
    });
    if (paths.some((path) => path.includes("tarde"))) await wait(700);
    console.info("inspected", paths.map((path) => path.split("/").pop()).join(" ")); // The tests wait for it.
    return { files, tools: files.length && !paths.some((path) => path.includes("soloring")) ? (nextTools(paths, []) ?? []) : [], rings: files.length ? rings().filter((ring) => fits(paths, ring)) : [] };
  },
  // The two windows are two pages of the same browser.
  async openMain(handoff) {
    if (handoff.paths.some((path) => path.includes("tarde"))) await wait(700);
    localStorage.setItem("handoff", JSON.stringify([...handoffs(), handoff]));
  },
  setBusy: async (busy, failed) => console.info("set_busy", busy, failed),
  async takeHandoff() {
    const all = handoffs();
    localStorage.setItem("handoff", "[]");
    // As in Rust: the last handoff with a tool or a ring selects it.
    const last = all.findLast((one) => one.tool || one.ring);
    return { tool: last?.tool ?? null, ring: last?.ring, paths: all.flatMap((one) => one.paths) };
  },
  async onHandoff(receive) {
    addEventListener("storage", (event) => event.key === "handoff" && receive());
  },
  async run(job, onProgress) {
    const options = Object.keys(job.options).length ? [JSON.stringify(job.options)] : [];
    console.info("run", job.tool, job.inputs.map((path) => path.split("/").pop()).join(" "), ...options);
    if (job.inputs[0]!.includes("tarde")) await wait(700);
    // As check_ring in jobs.rs: a job of a ring has the current steps of the ring. A deleted ring also stops it.
    if (job.ring !== undefined) {
      const ring = rings().find((one) => one.id === job.ring);
      const chain = [{ tool: job.tool, options: job.options }, ...(job.then ?? [])];
      if (!ring || ring.steps.length !== chain.length || !ring.steps.every((step, i) => same(step, chain[i]!))) return fail("ring_changed");
    }
    const code = job.inputs.map((path) => check(path, job.password)).find(Boolean);
    if (code && job.tool !== "repair") return fail(code);
    const steps = [{ tool: job.tool, options: job.options }, ...(job.then ?? [])];
    for (const one of steps) {
      const options = tools.find((item) => item.id === one.tool)!.options;
      if (Object.keys(one.options).some((id) => !options.some((option) => option.id === id))) return fail("invalid_option");
      if (options.some((option) => option.kind === "password" && option.required && !one.options[option.id])) return fail("invalid_option");
    }
    // The worker opens each file, so it also sees the restrictions of a locked file.
    let states = job.inputs.map((path) => info(path, true));
    let noCopy = false; // Progress.notice: pdf_to_image converts a file that does not permit copies.
    for (const one of steps) {
      if (states.some((file) => file.restricted) && NEW_ENCRYPTION.includes(one.tool)) return fail("restricted");
      noCopy ||= one.tool === "pdf_to_image" && states.some((file) => file.noCopy);
      states = after(states, one.tool);
    }
    const last = steps.at(-1)!.tool;
    if (job.inputs[0]!.includes("lectura") && !job.outputDir) return fail("cannot_write");
    if (job.inputs[0]!.includes("sinprograma") && job.tool === "to_markdown") return fail("missing_program");
    const total = job.inputs[0]!.includes("lento") ? 200 : 10;
    for (let done = 0; done <= total; done++) {
      if (cancelled.has(job.id)) return fail("cancelled");
      onProgress(noCopy && done === 0 ? { done, total, notice: "no_copy" } : { done, total });
      await wait(50);
    }
    const joined = steps.some((one) => tools.find((item) => item.id === one.tool)!.joins);
    const outputs = (joined ? job.inputs.slice(0, 1) : job.inputs).map((input) =>
      (job.outputDir ? `${job.outputDir}/${input.split("/").pop()}` : input).replace(/\.\w+$/, last === "to_markdown" ? ".md" : `-${last}.pdf`));
    // ponytail: only unlock is recorded; the other outputs still get their state from the name.
    if (steps.some((one) => one.tool === "unlock") && !steps.some((one) => one.tool === "protect" || one.tool === "restrict")) for (const output of outputs) unlocked.add(output);
    return outputs;
  },
  nextTools: async (paths, steps) => nextTools(paths, steps) ?? fail("invalid_option"),
  listRings: async () => rings(),
  async saveRing(ring) {
    if (ring.name.includes("tarde")) await wait(700);
    const known = (one: Ring["steps"][number]) => tools.find((item) => item.id === one.tool)?.options.filter((option) => option.kind !== "password");
    const bad = !ring.name.trim() || !ring.steps.length || ring.steps.some((one) => !known(one) || Object.keys(one.options).some((id) => !known(one)!.some((option) => option.id === id)));
    const list = rings();
    // The command: "" makes it from the name. The same rule as Rust (src/commands.ts and src/command-cases.json).
    const command = ring.command || freeCommand(ring.name, new Set(list.filter((one) => one.id !== ring.id).map((one) => one.command)));
    const taken = list.some((one) => one.id !== ring.id && one.command === command);
    if (bad || !fits([], ring) || !validCommand(command) || taken) return fail("invalid_option");
    const saved = { ...ring, command, id: ring.id || crypto.randomUUID() };
    keep(list.some((one) => one.id === saved.id) ? list.map((one) => (one.id === saved.id ? saved : one)) : [...list, saved]);
    console.info("save_ring", saved.name);
    return saved;
  },
  async deleteRing(id) {
    const ring = rings().find((one) => one.id === id);
    if (ring?.name.includes("tarde")) await wait(700);
    keep(rings().filter((one) => one.id !== id));
    console.info("delete_ring", ring?.name);
  },
  cancel: async (id) => void cancelled.add(id),
  async pageCount(path, password) {
    if (path.includes("hojas")) await wait(700);
    const code = check(path, password);
    console.info("page_count", path.split("/").pop());
    return code ? fail(code) : 12;
  },
  async preview(path, page, password) {
    if (path.includes("unavez") && !failedOnce.has(path)) return (failedOnce.add(path), fail("internal"));
    const code = check(path, password);
    if (code) return fail(code);
    const photo = info(path).kind === "image";
    const canvas = Object.assign(document.createElement("canvas"), { width: 240, height: photo ? 160 : page % 5 ? 340 : 170 });
    const pen = canvas.getContext("2d")!;
    const hue = [...path].reduce((sum, letter) => sum + letter.charCodeAt(0), 0) % 360;
    if (photo) {
      // A landscape: sky, sun and hills.
      pen.fillStyle = `hsl(${hue} 60% 70%)`;
      pen.fillRect(0, 0, 240, 160);
      pen.fillStyle = "#ffd36b";
      pen.beginPath();
      pen.arc(180, 45, 22, 0, 7);
      pen.fill();
      pen.fillStyle = `hsl(${(hue + 120) % 360} 45% 35%)`;
      pen.beginPath();
      pen.ellipse(70, 170, 140, 70, 0, 0, 7);
      pen.fill();
      return (await new Promise<Blob>((done) => canvas.toBlob((blob) => done(blob!)))).arrayBuffer();
    }
    pen.fillStyle = "#fff";
    pen.fillRect(0, 0, 240, 340);
    pen.fillStyle = `hsl(${hue} 55% 40%)`;
    pen.fillRect(0, 0, 240, 12);
    pen.fillStyle = "#333";
    pen.font = "bold 22px sans-serif";
    pen.fillText(page === 1 ? path.split("/").pop()!.replace(/\.\w+$/, "").slice(0, 14) : `Capítulo ${page}`, 24, 50);
    pen.fillStyle = "#bbb";
    for (let y = 66; y < canvas.height - 24; y += 14) pen.fillRect(24, y, 110 + ((y * page * 7) % 82), 5);
    return (await new Promise<Blob>((done) => canvas.toBlob((blob) => done(blob!)))).arrayBuffer();
  },
  pickFiles: () =>
    new Promise((done) => {
      const input = Object.assign(document.createElement("input"), { type: "file", multiple: true });
      input.onchange = () => done([...input.files!].map((file) => `/demo/${file.name}`));
      input.oncancel = () => done([]);
      input.click();
    }),
  pickFolder: async () => "/demo/otra",
  reveal: async (paths) => console.info("reveal", paths),
  async onFiles(over, drop) {
    addEventListener("dragover", (event) => (event.preventDefault(), over(true)));
    addEventListener("dragleave", () => over(false));
    addEventListener("drop", (event) => {
      event.preventDefault();
      over(false);
      drop([...event.dataTransfer!.files].map((file) => `/demo/${file.name}`));
    });
  },
};
