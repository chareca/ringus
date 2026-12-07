// The small window of the menu bar. Keep its code small: it must open quickly.
import "./mini.css";
import { backend } from "./backend";
import type { Inspection, Ring, Tool } from "./contract";
import { h } from "./dom";
import { setLang, t } from "./i18n";
import { ring } from "./ring";
import { chain, secrets } from "./rings";
import { start, toCode } from "./run";
import { defaults, describe, filesLabel, name, whyNot } from "./tools";

const main = document.querySelector("main")!;
const notice = document.querySelector<HTMLElement>("#notice")!;
let found: Inspection = { files: [], tools: [], rings: [] };
let busy = false;
/** The selection that Rust inspects now. A result for an older selection is late. */
let asked: string[] | undefined;
/** Files that arrived and did not open. They stay here until an inspection with them opens. */
const waiting = new Set<string>();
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

/**
 * The ring with its text, then the buttons. big: the ring uses the full window.
 * compact: many actions. A small ring with the text at its side, and one scroll area below.
 */
function show(big: boolean | "compact", center: Node[], ...below: Node[]) {
  notice.textContent = "";
  const focus = main.contains(document.activeElement);
  main.ariaLive = busy ? "off" : "polite"; // Do not announce each percent.
  main.className = big === "compact" ? "compact" : big ? "big-ring" : "";
  const top = h("div", { className: "center" }, ring.el, big !== "compact" && h("div", { className: "drop", "data-over": t("mini.over") }, ...center));
  main.replaceChildren(big === "compact" ? h("div", { className: "top" }, top, h("div", { className: "drop info", "data-over": t("mini.over") }, ...center)) : top, ...below);
  if (focus) main.querySelector<HTMLElement>(".cta, .secondary, .link")?.focus();
  ring.light();
}

function empty() {
  found = { files: [], tools: [], rings: [] };
  asked = undefined;
  finished = false;
  state(() => show(true, [h("h1", { className: "big" }, t("home.drop")), button(t("home.choose"), async () => inspect(await backend.pickFiles()), "cta")]));
  void inspect([...waiting]);
}

function sayWait() {
  notice.textContent = t("handoff.wait");
}

async function inspect(added: string[]) {
  if (!added.length) return;
  for (const path of added) waiting.add(path);
  if (busy) return sayWait();
  notice.textContent = t("mini.looking");
  const request = (asked = [...new Set([...(asked ?? (finished ? [] : paths())), ...waiting])]);
  // The rings that fit come with the inspection, with the definitions that Rust checked.
  const result = await backend.inspect(request).catch((error: unknown) => {
    if (asked === request) asked = undefined;
    for (const path of request) waiting.delete(path); // If not, the next inspection fails too.
    notice.textContent = t(`error.${toCode(error)}`);
  });
  if (!result) return;
  if (asked !== request) return; // There are newer files.
  asked = undefined;
  if (busy) return sayWait();
  for (const path of request) waiting.delete(path);
  found = result;
  finished = false;
  const fitting = found.tools.flatMap((id) => tools.find((tool) => tool.id === id) ?? []);
  const fittingRings = found.rings;
  if (!fitting.length && !fittingRings.length) {
    return state(() => show(true, [h("p", {}, describe(found.files)), h("p", {}, whyNot(found.files)), button(t("mini.new"), empty, "link")]));
  }
  state(() => {
    // The most probable first: the 3 best tools, then the rings, then the other tools.
    const toolButton = (tool: Tool, i: number) => button(t(`tool.${tool.id}`), () => void use(tool), i ? "secondary" : "cta");
    const ringButton = (item: Ring, i: number) =>
      button(item.name, () => void use(tools.find((tool) => tool.id === item.steps[0]?.tool)!, item), i || fitting.length ? "secondary" : "cta");
    const group = (key: string, ...items: HTMLElement[]) =>
      h("section", { className: key === "family.rings" ? "set rings" : "set", "aria-labelledby": `${key}-title` }, h("h2", { id: `${key}-title` }, t(key)), ...items);
    const split = fittingRings.length ? 3 : fitting.length;
    const list = h("div", { className: "tools" },
      fitting.length > 0 && h("div", { className: "set" }, ...fitting.slice(0, split).map(toolButton)),
      fittingRings.length > 0 && group("family.rings", ...fittingRings.map(ringButton)),
      fitting.length > split && group("mini.more_tools", ...fitting.slice(split).map((tool, i) => toolButton(tool, i + split))));
    show(fitting.length + fittingRings.length > 3 ? "compact" : false, [filesLabel(found.files), button(t("mini.new"), empty, "link")], list);
  });
}

/** Opens the main window with a tool or a ring. */
async function handoff(open: { tool?: string; ring?: string }, files = paths()) {
  if (busy) return;
  busy = true; // The files that arrive now wait.
  await backend.openMain({ tool: open.tool ?? null, ring: open.ring, paths: files }).finally(() => (busy = false));
  empty();
}

/** saved: the tool is the first step of this ring. */
async function use(tool: Tool, saved?: Ring) {
  if (busy) return;
  const locked = found.files.some((file) => file.locked);
  const target = saved ? { ring: saved.id } : { tool: tool.id };
  // A ring with a password needs the main window: this window does not ask for passwords.
  if (locked || (saved ? secrets(saved, tools).length > 0 : !tool.quick)) return handoff(target);
  const steps = saved && chain(saved, tools, {});
  const label = saved ? saved.name : t(`tool.${tool.id}`);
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
    percent = h("p", { className: "big", role: "progressbar", "aria-label": label });
    const cancel = button(t(stopped ? "run.cancelling" : "cancel"), () => {
      stopped = true;
      job.cancel();
      draw();
    }, "secondary");
    cancel.disabled = stopped;
    show(true, [percent, filesLabel(found.files)], cancel);
    progress(part);
  });
  const job = start({ tool, files: paths(), options: steps ? steps.first.options : defaults(tool), rest: steps?.rest, joins: steps?.joins, ring: saved?.id, progress });
  // This window runs a quick tool without a screen before it, so the notice of "no copy" comes with the result.
  const { outputs, failures, noCopy } = await job.done;
  busy = false;
  finished = true;
  asked = undefined; // A late inspection does not replace a result.

  const [failure] = failures;
  const title = !failure ? "title" : outputs.length ? "partial" : failure.code === "cancelled" ? "cancelled" : "failed";
  state(() => {
    const result = outputs.length === 1 ? filesLabel([{ path: outputs[0]!, kind: "pdf", locked: false, noCopy: false }]) : h("p", {}, t("mini.new_files", { count: outputs.length }));
    show(false, [h("h1", { className: "big" }, t(`done.${title}`)), ...(outputs.length ? [result] : [])],
      ...(outputs.length > 0 && noCopy ? [h("p", { className: "hint" }, t("notice.no_copy"))] : []),
      ...(outputs.length ? [button(t("done.reveal"), () => void backend.reveal(outputs), "cta")] : []),
      ...(failure ? [h("p", { title: failures.flatMap((f) => f.files).map(name).join("\n") }, t(`error.${failure.code}`)), failure.code === "ring_changed"
        // Inspect only the failed files again: the buttons show the new version of the ring. The files that passed do not run again.
        ? button(t("next.ring_changed"), () => void inspect(failures.flatMap((f) => f.files)), "secondary")
        : button(t("mini.main"), () => void handoff(target, failures.flatMap((f) => f.files)), "secondary")] : []),
      button(t(waiting.size ? "handoff.open" : "mini.new"), empty, outputs.length || failure ? "link" : "cta"));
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
