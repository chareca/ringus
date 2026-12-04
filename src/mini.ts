// The small window of the menu bar. Keep its code small: it must open quickly.
import "./mini.css";
import { backend } from "./backend";
import type { Inspection, Tool } from "./contract";
import { h } from "./dom";
import { setLang, t } from "./i18n";
import { ring } from "./ring";
import { start, toCode } from "./run";
import { defaults, describe, filesLabel, name, whyNot } from "./tools";

const main = document.querySelector("main")!;
const notice = document.querySelector<HTMLElement>("#notice")!;
let found: Inspection = { files: [], tools: [] };
let busy = false;
/** The files of the inspection that is open now. */
let asked: string[] | undefined;
/** Files that arrived during a task. They open after it. */
const later: string[] = [];
/** The window shows a result. The next files do not go with the old ones. */
let finished = false;
let draw = () => {};

/** Draws a state. A change of the language draws it again. */
function state(next: () => void) {
  draw = next;
  draw();
}

const paths = () => found.files.map((file) => file.path);
const button = (text: string, onclick: () => void, className: string) => h("button", { type: "button", className, onclick }, text);

/** The ring with its text, then the buttons. big: the ring uses the full window. */
function show(big: boolean, center: Node[], ...below: Node[]) {
  notice.textContent = "";
  const focus = main.contains(document.activeElement);
  main.ariaLive = busy ? "off" : "polite"; // Do not announce each percent.
  main.className = big ? "big-ring" : "";
  main.replaceChildren(h("div", { className: "center" }, ring.el, h("div", { className: "drop", "data-over": t("mini.over") }, ...center)), ...below);
  if (focus) main.querySelector<HTMLElement>(".cta, .secondary, .link")?.focus();
  ring.light();
}

function empty() {
  found = { files: [], tools: [] };
  asked = undefined;
  finished = false;
  state(() => show(true, [h("h1", { className: "big" }, t("home.drop")), button(t("home.choose"), async () => inspect(await backend.pickFiles()), "cta")]));
  void inspect(later.splice(0));
}

function wait(files: string[]) {
  later.push(...files);
  notice.textContent = t("handoff.wait");
}

async function inspect(added: string[]) {
  if (!added.length) return;
  if (busy) return wait(added);
  notice.textContent = t("mini.looking");
  const before = finished;
  const request = (asked = [...new Set([...(asked ?? (finished ? [] : paths())), ...added])]);
  const result = await backend.inspect(request).catch((error: unknown) => {
    if (asked === request) asked = undefined;
    throw error;
  });
  if (asked !== request) return; // There are newer files.
  asked = undefined;
  if (busy || (finished && !before)) return wait(request.filter((path) => !paths().includes(path)));
  found = result;
  finished = false;
  const fitting = found.tools.flatMap((id) => tools.find((tool) => tool.id === id) ?? []);
  if (!fitting.length) {
    return state(() => show(true, [h("p", {}, describe(found.files)), h("p", {}, whyNot(found.files)), button(t("mini.new"), empty, "link")]));
  }
  state(() => show(false, [filesLabel(found.files), button(t("mini.new"), empty, "link")],
    h("div", { className: "tools" }, ...fitting.map((tool, i) => button(t(`tool.${tool.id}`), () => void use(tool), i ? "secondary" : "cta")))));
}

async function handoff(tool: string) {
  await backend.openMain({ tool, paths: paths() });
  if (!busy) empty();
}

async function use(tool: Tool) {
  if (!tool.quick || found.files.some((file) => file.locked)) return handoff(tool.id);
  busy = true;
  let part = 0;
  let stopped = false;
  let percent: HTMLElement;
  const progress = (ratio: number) => {
    part = ratio;
    const value = Math.round(Math.min(1, ratio) * 100);
    percent.textContent = `${value} %`;
    percent.setAttribute("aria-valuenow", String(value));
    ring.light(ratio);
  };
  state(() => {
    percent = h("p", { className: "big", role: "progressbar", "aria-label": t(`tool.${tool.id}`) });
    const cancel = button(t(stopped ? "run.cancelling" : "cancel"), () => {
      stopped = true;
      job.cancel();
      draw();
    }, "secondary");
    cancel.disabled = stopped;
    show(true, [percent, filesLabel(found.files)], cancel);
    progress(part);
  });
  const job = start({ tool, files: paths(), options: defaults(tool), progress });
  const { outputs, failures } = await job.done;
  busy = false;
  finished = true;

  const [failure] = failures;
  const title = !failure ? "title" : outputs.length ? "partial" : failure.code === "cancelled" ? "cancelled" : "failed";
  state(() => {
    const result = outputs.length === 1 ? filesLabel([{ path: outputs[0]!, kind: "pdf", locked: false }]) : h("p", {}, t("mini.new_files", { count: outputs.length }));
    show(false, [h("h1", { className: "big" }, t(`done.${title}`)), ...(outputs.length ? [result] : [])],
      ...(outputs.length ? [button(t("done.reveal"), () => void backend.reveal(outputs), "cta")] : []),
      ...(failure ? [h("p", { title: failures.flatMap((f) => f.files).map(name).join("\n") }, t(`error.${failure.code}`)), button(t("mini.main"), () => void handoff(tool.id), "secondary")] : []),
      button(t(later.length ? "handoff.open" : "mini.new"), empty, outputs.length || failure ? "link" : "cta"));
  });
}

addEventListener("unhandledrejection", ({ reason }) => (notice.textContent = t(`error.${toCode(reason)}`)));

// The settings screen of the main window.
new BroadcastChannel("settings").onmessage = ({ data }: MessageEvent<{ moves: boolean; lang: string; folder: string }>) => {
  if (data.moves !== ring.moves()) ring.move(data.moves);
  setLang(data.lang);
  localStorage.setItem("folder", data.folder);
  draw();
};

const tools = await backend.listTools();
await backend.onFiles((active) => {
  if (busy) return;
  ring.rouse(active);
  document.body.classList.toggle("over", active);
  if (active) notice.textContent = "";
}, (dropped) => void inspect(dropped));
empty();
