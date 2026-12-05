// Development only: the commands of Rust for a normal browser. The file name selects the result:
// "protegido" needs the password 1234 ("protegido2": 5678), "roto" is damaged, "lectura" cannot write, "lento" takes a long time.
// "tarde" has a slow inspection, a slow start of its task and a slow handoff. "hojas" has a slow page count.
// The address "/?tarde" has a slow list of tools.
// "sinprograma" does not find markitdown. "soloring" gets no tools, only rings (a state of the mini window).
// The rings stay in the localStorage of the browser, so that the two windows see the same rings.
import type { Backend } from "./backend";
import type { ErrorCode, FileInfo, Handoff, Option, Ring, Tool } from "./contract";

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

function check(path: string, password?: string): ErrorCode | undefined {
  const key = path.includes("protegido2") ? "5678" : "1234";
  if (path.includes("protegido") && password !== key) return password ? "wrong_password" : "password_required";
  return path.includes("roto") ? "damaged_file" : undefined;
}

function info(path: string): FileInfo {
  const type = path.split(".").pop()!.toLowerCase();
  return { path, kind: type === "pdf" ? "pdf" : ["jpg", "png"].includes(type) ? "image" : ["docx", "xlsx", "html"].includes(type) ? "document" : "unsupported", locked: path.includes("protegido") };
}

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
const fitting = (files: FileInfo[]) =>
  RULES.filter(({ kinds = ["pdf"], locked, min = 1, max = Infinity }) =>
    files.length >= min && files.length <= max && files.every((file) => kinds.includes(file.kind) && (locked ?? file.locked) === file.locked),
  ).map((rule) => rule.id);

const LAST = ["protect", "restrict", "to_markdown"];

/** The files after a step. A tool that joins makes one PDF. */
function after(files: FileInfo[], step: string): FileInfo[] {
  if (tools.find((item) => item.id === step)?.joins) return [{ path: "joined.pdf", kind: "pdf", locked: false }];
  const kind = step === "pdf_to_image" ? "image" : "pdf";
  return files.map((file) => ({ ...file, kind, locked: false }));
}

/** The command next_tools. Without files (the ring editor) only the rules of the order apply. */
export function nextTools(paths: string[], steps: string[]) {
  if (steps.some((step) => LAST.includes(step))) return [];
  const ids = paths.length ? fitting(steps.reduce(after, paths.map(info))) : RULES.map((rule) => rule.id);
  return ids.filter((id) => !(steps.length && id === "unlock"));
}

// As in src-tauri/src/rings.rs: the default options, and a strong compression for the photos.
const step = (tool: string, options: Record<string, string> = {}) => ({ tool, options });
const PRESETS: Ring[] = [
  { id: "preset1", name: "Listo para mandar|Ready to send", steps: [step("merge"), step("compress")] },
  { id: "preset2", name: "Fotos a PDF liviano|Photos to a light PDF", steps: [step("image_to_pdf"), step("compress", { level: "high" })] },
  { id: "preset3", name: "Compartir sin rastros|Share without traces", steps: [step("clean"), step("compress")] },
  { id: "preset4", name: "Confidencial|Confidential", steps: [step("clean"), step("protect")] },
];

function rings(): Ring[] {
  const saved = localStorage.getItem("rings");
  if (saved) return JSON.parse(saved);
  const es = navigator.language.startsWith("es");
  return PRESETS.map((ring) => ({ ...ring, name: ring.name.split("|")[es ? 0 : 1]! }));
}
const keep = (list: Ring[]) => localStorage.setItem("rings", JSON.stringify(list));

/** The ring fits the files: each step can follow the steps before it. */
const fits = (paths: string[], ring: Ring) => ring.steps.every((one, i) => nextTools(paths, ring.steps.slice(0, i).map((s) => s.tool)).includes(one.tool));

const handoffs = (): Handoff[] => JSON.parse(localStorage.getItem("handoff") ?? "[]");

export const mock: Backend = {
  async listTools() {
    if (location.search === "?tarde") await wait(700);
    return tools;
  },
  async inspect(paths) {
    if (paths.length > 1000) return fail("unsupported_file");
    const files = paths.map(info);
    if (paths.some((path) => path.includes("tarde"))) await wait(700);
    return { files, tools: files.length && !paths.some((path) => path.includes("soloring")) ? fitting(files) : [], rings: files.length ? rings().filter((ring) => fits(paths, ring)).map((ring) => ring.id) : [] };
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
    console.info("run", job.tool, job.inputs.map((path) => path.split("/").pop()).join(" "));
    if (job.inputs[0]!.includes("tarde")) await wait(700);
    const code = job.inputs.map((path) => check(path, job.password)).find(Boolean);
    if (code && job.tool !== "repair") return fail(code);
    const steps = [{ tool: job.tool, options: job.options }, ...(job.then ?? [])];
    for (const one of steps) {
      const options = tools.find((item) => item.id === one.tool)!.options;
      if (Object.keys(one.options).some((id) => !options.some((option) => option.id === id))) return fail("invalid_option");
      if (options.some((option) => option.kind === "password" && option.required && !one.options[option.id])) return fail("invalid_option");
    }
    const last = steps.at(-1)!.tool;
    if (job.inputs[0]!.includes("lectura") && !job.outputDir) return fail("cannot_write");
    if (job.inputs[0]!.includes("sinprograma") && job.tool === "to_markdown") return fail("missing_program");
    const total = job.inputs[0]!.includes("lento") ? 200 : 10;
    for (let done = 0; done <= total; done++) {
      if (cancelled.has(job.id)) return fail("cancelled");
      onProgress({ done, total });
      await wait(50);
    }
    const joined = steps.some((one) => tools.find((item) => item.id === one.tool)!.joins);
    return (joined ? job.inputs.slice(0, 1) : job.inputs).map((input) =>
      (job.outputDir ? `${job.outputDir}/${input.split("/").pop()}` : input).replace(/\.\w+$/, last === "to_markdown" ? ".md" : `-${last}.pdf`));
  },
  nextTools: async (paths, steps) => nextTools(paths, steps),
  listRings: async () => rings(),
  async saveRing(ring) {
    const known = (one: Ring["steps"][number]) => tools.find((item) => item.id === one.tool)?.options.filter((option) => option.kind !== "password");
    const bad = !ring.name.trim() || !ring.steps.length || ring.steps.some((one) => !known(one) || Object.keys(one.options).some((id) => !known(one)!.some((option) => option.id === id)));
    if (bad || !fits([], ring)) return fail("invalid_option");
    const saved = { ...ring, id: ring.id || crypto.randomUUID() };
    const list = rings();
    keep(list.some((one) => one.id === saved.id) ? list.map((one) => (one.id === saved.id ? saved : one)) : [...list, saved]);
    return saved;
  },
  deleteRing: async (id) => keep(rings().filter((one) => one.id !== id)),
  cancel: async (id) => void cancelled.add(id),
  async pageCount(path, password) {
    if (path.includes("hojas")) await wait(700);
    const code = check(path, password);
    return code ? fail(code) : 12;
  },
  async preview(path, page, password) {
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
