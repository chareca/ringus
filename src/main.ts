import "./style.css";
import { backend } from "./backend";
import type { ErrorCode, Family, FileInfo, Inspection, Option, Ring, Tool } from "./contract";
import { field, h, icon } from "./dom";
import { commandOf, validCommand } from "./commands";
import { fileGrid } from "./files";
import { pageGrid } from "./grid";
import { t } from "./i18n";
import { parsePages } from "./pages";
import { ring } from "./ring";
import { badStep, chain, copyNotice, following, move, normal, secrets, shown } from "./rings";
import { start, toCode, type Failure } from "./run";
import { openSettings } from "./settings";
import { describe, filesLabel, name, whyNot } from "./tools";

document.documentElement.classList.toggle("mac", navigator.userAgent.includes("Mac"));

// My Rings is the last family of the right column. AI is at the left, so that the two columns have almost the same height.
const LEFT: Family[] = ["organize", "optimize", "edit", "ai"];
const RIGHT: Family[] = ["convert", "security"];

const app = document.querySelector<HTMLElement>("#app")!;
const notice = document.querySelector<HTMLElement>("#notice")!;
const passwords = new Map<string, string>(); // Only in memory.
let tools: Tool[] = [];
/** My Rings, in the order of Rust. */
let rings: Ring[] = [];
/** The user opened "Ver más". */
let allRings = false;
let files: string[] = [];
/** What Rust detected in the files, and the tools and rings that fit. */
let found: Inspection = { files: [], tools: [], rings: [] };
/** The open tool or ring. undefined: the home screen. */
type Open = Tool | Ring;
let tool: Open | undefined;
let values: Record<string, string> = {};
let screen: "home" | "tool" | "editor" | "running" | "result" = "home";

const isRing = (open: Open): open is Ring => "steps" in open;
const title = (open: Open) => (isRing(open) ? open.name : t(`tool.${open.id}`));
const toolOf = (id: string) => tools.find((item) => item.id === id);

const button = (text: string, onclick: () => void, className = "") => h("button", { type: "button", className, onclick }, text);
const back = (onclick: () => void) => h("button", { type: "button", className: "link back", onclick }, icon("left"), t("back"));

function show(next: typeof screen, title: string, ...content: Node[]) {
  // The same screen again: keep the focus on the same button, for example "Move a.pdf up".
  const label = next === screen && document.activeElement?.getAttribute("aria-label");
  screen = next;
  if (next === "result") asked = undefined; // A late inspection does not replace a result.
  notice.textContent = "";
  document.title = next === "home" ? "Ringus" : `${title} | Ringus`;
  app.className = next;
  app.replaceChildren(...content);
  const same = [...app.querySelectorAll("button")].find((el) => label && !el.disabled && el.getAttribute("aria-label") === label);
  (same ?? app.querySelector("h1")!).focus();
}
const heading = (text: string) => h("h1", { tabIndex: -1 }, text);

function showTool(next: Open | undefined) {
  if (next !== tool) values = {};
  tool = next;
  if (tool) toolScreen(tool);
  else homeScreen();
}

// Files

/** The selection that Rust inspects now. A result for an older selection is late. */
let asked: string[] | undefined;
/** Files that arrived and did not open. They stay here until an inspection with them opens. */
const waiting = new Set<string>();
/** The mini window sent files during a task. Rust keeps them. */
let handed = false;

// The editor is busy too: new files must not close it and lose the changes.
const busy = () => screen === "running" || screen === "editor" || document.querySelector("dialog.password") !== null;
function sayWait() {
  notice.textContent = t("handoff.wait");
}

const MAX_FILES = 1000; // As in tools.rs. The other files wait.

async function setFiles(paths: string[], next: Open | undefined) {
  const request = (asked = [...new Set(paths)].slice(0, MAX_FILES));
  const before = tool;
  const order = files.join("\n");
  if (request.length) notice.textContent = t("mini.looking");
  const result = request.length
    ? await backend.inspect(request).catch((error: unknown) => {
        if (asked === request) asked = undefined;
        for (const path of request) waiting.delete(path); // If not, the next inspection fails too.
        throw error;
      })
    : { files: [], tools: [], rings: [] };
  if (asked !== request) return;
  asked = undefined;
  if (busy()) return sayWait();
  for (const path of request) waiting.delete(path);
  // If the user changed the order during the inspection, that order stays.
  const ordered = files.join("\n") === order ? request : [...files.filter((path) => request.includes(path)), ...request.filter((path) => !files.includes(path))];
  if (ordered.join("\n") !== files.join("\n")) delete values.pages;
  files = ordered;
  found = result;
  document.querySelector<HTMLDialogElement>("dialog.settings")?.close();
  showTool(tool === before ? next : tool); // The user can open a tool during the inspection.
  if (waiting.size) notice.textContent = t("files.limit", { count: MAX_FILES, waiting: waiting.size });
}

async function addFiles(paths: string[]) {
  if (!paths.length) return;
  for (const path of paths) waiting.add(path);
  if (busy()) return sayWait();
  const old = screen === "result" ? [] : files;
  await setFiles([...(asked ?? old), ...waiting], screen === "result" ? undefined : tool);
}

const pick = async () => addFiles(await backend.pickFiles());

async function startAgain() {
  passwords.clear();
  await setFiles([], undefined);
  await resume();
}

/** Opens the files that wait: from the mini window, and from a drop during a task. One call at a time. */
let resuming = Promise.resolve();
const resume = () => (resuming = resuming.then(openWaiting, openWaiting));

async function openWaiting() {
  if (busy()) return;
  handed = false;
  const handoff = await backend.takeHandoff(); // Rust joins the handoffs.
  if (!handoff?.paths.length) return addFiles([...waiting]);
  const only = waiting.size ? undefined : (toolOf(handoff.tool ?? "") ?? rings.find((item) => item.id === handoff.ring));
  for (const path of handoff.paths) waiting.add(path);
  await setFiles([...waiting], only);
}

// Home

function homeScreen() {
  const fits = (item: Tool) => !files.length || found.tools.includes(item.id);
  const rank = (item: Tool) => found.tools.indexOf(item.id);

  function family(id: Family) {
    // The tools that fit come first, in the order of Rust.
    const own = tools.filter((item) => item.family === id).sort((a, b) => (rank(a) < 0 ? 99 : rank(a)) - (rank(b) < 0 ? 99 : rank(b)));
    const list = own.map((item) =>
      h("li", {},
        h("button", { type: "button", className: rank(item) === 0 ? "pick first" : "pick", disabled: !fits(item), "data-rank": rank(item) + 1, onclick: () => showTool(item) }, t(`tool.${item.id}`))));
    const el = h("section", {}, h("h2", {}, t(`family.${id}`)), own.length ? h("ul", {}, ...list) : h("p", { className: "hint" }, t("home.soon")));
    return el;
  }

  function myRings() {
    // With files: the rings that fit, with the definitions that Rust checked.
    const checked = (item: Ring) => found.rings.find((one) => one.id === item.id);
    const active = (item: Ring) => !files.length || checked(item) !== undefined;
    const list = shown(files.length ? rings.map((item) => checked(item) ?? item) : rings, active, allRings).map((item) =>
      h("li", {}, h("button", { type: "button", className: "pick", disabled: !active(item), title: item.steps.map((step) => t(`tool.${step.tool}`)).join(" → "), onclick: () => showTool(item) }, item.name)));
    const more = rings.length > 3 && h("button", {
      type: "button",
      className: "link more",
      "aria-expanded": String(allRings),
      onclick: () => {
        allRings = !allRings;
        homeScreen();
        app.querySelector<HTMLElement>(".more")!.focus();
      },
    }, t(allRings ? "rings.less" : "rings.more", { count: rings.length - 3 }));
    const add = h("button", { type: "button", className: "add-ring", "aria-label": t("rings.new"), title: t("rings.new"), onclick: () => editorScreen(undefined) }, icon("plus"));
    return h("section", { className: "my-rings" },
      h("div", { className: "family-head" }, h("h2", {}, t("family.rings")), add),
      list.length ? h("ul", {}, ...list) : h("p", { className: "hint" }, t("rings.empty")),
      more && h("div", { className: "ring-actions" }, more));
  }

  const best = tools.find((item) => item.id === found.tools[0]);
  const good = found.files.filter((file) => file.kind !== "unsupported").map((file) => file.path);
  const clear = button(t("home.clear"), () => void startAgain(), "link");
  const center = !files.length
    ? [h("p", { className: "big" }, t("home.drop")), button(t("home.choose"), () => void pick(), "cta")]
    : best
      ? [filesLabel(found.files), h("p", {}, t("home.pick_tool")), button(t(`tool.${best.id}`), () => showTool(best), "cta"), clear]
      : [
          h("p", {}, describe(found.files)),
          h("p", { role: "status" }, whyNot(found.files)),
          good.length && good.length < files.length ? button(t("none.keep"), () => void setFiles(good, tool), "link") : clear,
        ];

  show("home", "",
    h("header", {}, heading("Ringus"), h("button", { type: "button", className: "gear-button", "aria-label": t("app.settings"), title: t("app.settings"), onclick: () => openSettings(homeScreen) }, icon("gear"))),
    h("div", { className: "center" }, ring.el, h("div", { className: "drop" }, ...center)),
    h("div", { className: "families left" }, ...LEFT.map(family)),
    h("div", { className: "families right" }, ...RIGHT.map(family), myRings()),
    h("footer", {}, t("app.about"), " ", t("app.license")));
  ring.light();
}

// Tool

/** A tool, or a ring: a ring asks only for the passwords of its steps and of the locked files. */
function toolScreen(current: Open) {
  // A ring runs the definition that Rust checked for these files. A ring that does not fit stays as it is, and its screen says why.
  if (isRing(current)) current = found.rings.find((one) => one.id === current.id) ?? current;
  const checks: (() => boolean)[] = []; // Each one shows its error and returns false if the value is not correct.
  const saved = isRing(current) ? current : undefined;
  const label = title(current);
  const problem = h("p", { className: "error", role: "alert" });
  const work = h("div", { className: "work" }, fileList(current));
  const fits = saved ? found.rings.includes(saved) : found.tools.includes(current.id);
  const need = saved ? t("needs.ring") : t(`needs.${current.id}`);
  const blocked = () => (!files.length ? t("files.missing") : fits ? "" : need.startsWith("needs.") ? t("needs.other") : need);
  const submit = h("button", { className: "cta" }, saved ? t("ring.use") : label);
  const lockedFiles = found.files.filter((file) => file.locked);
  // One field for all the locked files. A file with a different password asks for it in the dialog.
  const locked = saved && fits && lockedFiles.length ? [lockedField(lockedFiles)] : [];
  const options = saved ? secrets(saved, tools) : (current as Tool).options;

  const form = h("form", { noValidate: true }, ...locked, ...options.map(option), problem, submit);
  form.onsubmit = (event) => {
    event.preventDefault();
    problem.textContent = blocked();
    if (checks.map((check) => check()).includes(false)) form.querySelector<HTMLElement>("[aria-invalid=true]")?.focus();
    else if (!problem.textContent) void run(current, files);
  };

  /** A ring asks for the password of a locked file at the start. */
  function lockedField(all: FileInfo[]) {
    const label = all.length === 1 ? name(all[0]!.path) : describe(all);
    const { el, input, setError } = field(t("password.label", { name: label }), t("password.hint"), { type: "password", autocomplete: "off", value: passwords.get(all[0]!.path) ?? "" });
    const check = () => {
      if (input.value) for (const { path } of all) passwords.set(path, input.value);
      setError(input.value ? "" : t("password.empty"));
      return input.value !== "";
    };
    input.onchange = check;
    // Remove the error as soon as the field has a value: if not, the button moves away from the pointer at the blur.
    input.oninput = () => input.value && setError("");
    checks.push(check);
    el.append(showPassword(input));
    return el;
  }

  function option(item: Option): HTMLElement {
    if (item.kind === "choice") {
      values[item.id] ??= item.choices![0]!;
      return h("fieldset", {},
        h("legend", {}, t(`option.${item.id}`)),
        ...item.choices!.map((value) =>
          h("label", {},
            h("input", {
              type: "radio",
              name: item.id,
              value,
              checked: values[item.id] === value,
              onchange: () => {
                values[item.id] = value;
                form.dispatchEvent(new Event("choice"));
              },
            }),
            t(`choice.${item.id}.${value}`))));
    }
    return item.kind === "password" ? passwordOption(item) : pagesOption(item);
  }

  function passwordOption({ id }: Option) {
    const { el, input, setError } = field(t(`option.${id}`), t(`option.${id}.hint`), { type: "password", autocomplete: "new-password", value: values[id] ?? "" });
    const check = () => {
      values[id] = input.value;
      setError(input.value ? "" : t(`option.${id}.error`));
      return input.value !== "";
    };
    input.onchange = check;
    // Remove the error as soon as the field has a value: if not, the button moves away from the pointer at the blur.
    input.oninput = () => input.value && setError("");
    checks.push(check);
    el.append(showPassword(input));
    return el;
  }

  function pagesOption({ id, required }: Option) {
    const split = current.id === "split";
    const arrange = current.id === "organize";
    let count: number | undefined;
    let grid: ReturnType<typeof pageGrid> | undefined;
    const hint = split ? "hint_split" : required ? "hint" : "hint_all";
    const { el, input, setError } = field(t("option.pages"), t(`option.pages.${hint}`), { value: values[id] ?? "", autocomplete: "off" });
    if (arrange) for (const part of el.querySelectorAll<HTMLElement>("label, input, .hint")) part.hidden = true;

    const used = () => !split || values.mode === "ranges";
    const check = () => {
      if (!used()) return true;
      const text = (values[id] ?? "").trim();
      const bad = text ? !arrange && !parsePages(text, count) : required || split;
      setError(bad ? t(text ? "option.pages.error" : "option.pages.empty") : "");
      return !bad;
    };
    checks.push(check);
    input.onchange = () => {
      values[id] = input.value.replace(/\s/g, "");
      if (check() || !values[id]) grid?.read(values[id]);
    };

    const toggle = () => {
      el.hidden = !used();
      if (grid) grid.el.hidden = el.hidden;
    };
    // The form does not exist yet.
    queueMicrotask(() => {
      form.addEventListener("choice", toggle);
      toggle();
    });

    const [file] = files;
    if (file && files.length === 1 && fits) {
      const loading = h("p", { className: "hint", role: "status" }, t("grid.loading"));
      work.append(loading);
      withPassword([file], (password) => backend.pageCount(file, password), () => loading.isConnected).then(
        (pages) => {
          if (!loading.isConnected) return; // The user left this screen.
          count = pages;
          grid = pageGrid({
            count,
            arrange,
            all: !required && !split,
            value: values[id] ?? "",
            preview: (page) => backend.preview(file, page, passwords.get(file)),
            change: (value) => {
              values[id] = input.value = value;
              if (value) setError("");
            },
          });
          grid.el.dataset.tool = current.id;
          loading.replaceWith(grid.el);
          toggle();
        },
        (error: unknown) => loading.isConnected && resultScreen(current, [], [{ files: [file], code: toCode(error) }], true),
      );
    }
    return el;
  }

  if (files.length) problem.textContent = blocked();
  const about = saved ? saved.steps.map((step) => t(`tool.${step.tool}`)).join(" → ") : t(`tool.${current.id}.about`);
  const steps = saved ? saved.steps.map((step) => step.tool) : [current.id];
  const notes = [steps[0] === "unlock" && "notice.unlock", copyNotice(found.files, steps) && "notice.no_copy"].flatMap((key) => (key ? [h("p", { className: "hint" }, t(key))] : []));
  show("tool", label,
    h("header", {}, back(() => showTool(undefined)), heading(label), h("p", {}, about), ...notes,
      saved && h("button", { type: "button", className: "link", onclick: () => editorScreen(saved) }, t("ring.edit"))),
    work,
    form);
}

function fileList(current: Open) {
  const remove = (file: string) => void setFiles((asked ?? files).filter((other) => other !== file), current);
  // The order is important when the files join: then a grid of cards, as in iLovePDF. If not, a simple list.
  const joins = isRing(current) ? chain(current, tools, {}).joins : current.joins;
  const list = !files.length
    ? h("p", {}, t("files.empty"))
    : joins
      ? fileGrid({
          files: files.map((path) => found.files.find((file) => file.path === path) ?? { path, kind: "pdf", locked: false, noCopy: false }),
          password: (path) => passwords.get(path),
          preview: (path, password) => backend.preview(path, 1, password),
          change: (order) => (files = order),
          remove,
        })
      : h("ol", {}, ...files.map((file) =>
          h("li", {},
            h("span", { className: "name", title: file }, name(file)),
            h("button", { type: "button", "aria-label": t("files.remove", { name: name(file) }), title: t("files.remove", { name: name(file) }), onclick: () => remove(file) }, icon("close")))));
  return h("section", { className: files.length ? "files" : "files empty", "aria-label": t("files.list") },
    list,
    button(t(files.length ? "files.add" : "home.choose"), () => void pick(), "secondary"));
}

// Ring editor

/** The draft of the open editor. A save or a delete that ends late closes only its own editor. */
let editing: Ring | undefined;
/** Drafts with a command name of their own: it does not follow the name. A saved ring keeps its command, because scripts use it. */
const ownCommand = new WeakSet<Ring>();
/** Drafts with a pending save. A step change draws the editor again with an enabled button, so a second click is ignored here. */
const saving = new WeakSet<Ring>();
/** The number of the latest inspection of a reload. Only the latest one may change `found`. */
let reloads = 0;
/** The number of the latest read of the list of rings. Only the latest one may change `rings`. */
let listReads = 0;
const samePaths = (a: string[], b: string[]) => JSON.stringify([...a].sort()) === JSON.stringify([...b].sort());
/**
 * A deleted ring leaves the lists at once, also when the reload fails. A ring that changed stays: Rust compares the
 * steps of each ring job with the saved ring (error ring_changed).
 */
function dropDeleted(id: string) {
  rings = rings.filter((one) => one.id !== id);
  found = { ...found, rings: found.rings.filter((one) => one.id !== id) };
}

/** from: the ring screen that opened the editor. A new ring has no `from`. */
function editorScreen(from: Ring | undefined, draft: Ring = structuredClone(from ?? { id: "", name: "", command: "", steps: [] })) {
  editing = draft;
  if (from) ownCommand.add(draft);
  const problem = h("p", { className: "error", role: "alert" });
  const { el: nameField, input: nameInput, setError: nameError } = field(t("ring.name"), t("ring.name.hint"), { value: draft.name, maxLength: 60, autocomplete: "off" });
  nameInput.oninput = () => {
    draft.name = nameInput.value;
    if (draft.name.trim()) nameError("");
    if (ownCommand.has(draft)) return;
    draft.command = commandInput.value = commandOf(draft.name);
    showCommand();
  };

  // The command name: `ringus ring <command>`. It follows the name until the user edits it. Rust checks it again.
  const { el: commandField, input: commandInput, setError: commandError } = field(t("ring.command"), "", { className: "command", value: draft.command, maxLength: 40, autocomplete: "off", spellcheck: false });
  const commandHint = commandField.querySelector(".hint")!;
  commandHint.classList.add("code");
  const showCommand = () => (commandHint.textContent = t("ring.command.hint", { command: draft.command || "…" }));
  showCommand();
  commandInput.oninput = () => {
    ownCommand.add(draft);
    draft.command = commandInput.value;
    showCommand();
    if (validCommand(draft.command)) commandError("");
  };
  const checkCommand = () => {
    const taken = rings.some((item) => item.id !== draft.id && item.command === draft.command);
    const error = !validCommand(draft.command) ? t("ring.command.error") : taken ? t("ring.command.taken") : "";
    commandError(error);
    return !error;
  };
  commandInput.onchange = checkCommand;
  const checkName = () => {
    const text = draft.name.trim();
    const same = (other: string) => other.trim().toLocaleLowerCase() === text.toLocaleLowerCase();
    const error = !text ? t("ring.name.error") : rings.some((item) => item.id !== draft.id && same(item.name)) ? t("ring.name.taken") : "";
    nameError(error);
    return !error;
  };
  nameInput.onchange = checkName;
  const checks: (() => boolean)[] = [checkName, checkCommand];
  const orderErrors: HTMLElement[] = [];
  /** Draws the editor again. focus: the step and the button that get the focus (the labels contain the step number). */
  const again = (focus?: { step: number; key: string }) => {
    editorScreen(from, draft);
    if (!focus) return;
    const item = app.querySelectorAll(".step")[focus.step];
    const target = item?.querySelector<HTMLButtonElement>(`.${focus.key}:enabled`) ?? item?.querySelector<HTMLButtonElement>("button:enabled");
    (target ?? app.querySelector<HTMLElement>("#add-step:enabled") ?? app.querySelector("h1"))?.focus();
  };
  const leave = (next: Open | undefined) => {
    editing = undefined;
    screen = "home"; // Not busy now: the files that wait can open.
    showTool(next);
    void resume();
  };

  const stepItem = ({ tool: id, options }: Ring["steps"][number], i: number) => {
    const tool = toolOf(id);
    const toolName = t(`tool.${id}`);
    const n = { n: i + 1, tool: toolName };
    const action = (key: string, image: string, disabled: boolean, change: () => void) =>
      h("button", { type: "button", className: key, disabled, "aria-label": t(`ring.${key}`, n), title: t(`ring.${key}`, n), onclick: change }, icon(image));
    const order = h("p", { className: "error", id: `step-${i}-order` });
    orderErrors.push(order);
    const own = (tool?.options ?? []).flatMap((option): HTMLElement[] => {
      if (option.kind === "choice") {
        options[option.id] ??= option.choices![0]!;
        return [h("fieldset", {},
          h("legend", {}, t(`option.${option.id}`)),
          ...option.choices!.map((value) =>
            h("label", {},
              h("input", { type: "radio", name: `step-${i}-${option.id}`, value, checked: options[option.id] === value, onchange: () => {
                options[option.id] = value;
                pages?.toggle();
              } }),
              t(`choice.${option.id}.${value}`))))];
      }
      if (option.kind === "password") return [h("p", { className: "hint" }, t("ring.password_later", { option: t(`option.${option.id}`) }))];
      return [];
    });
    // Pages: a list without the file, so it is only text.
    const pagesOption = tool?.options.find((option) => option.kind === "pages");
    let pages: { el: HTMLElement; toggle: () => void } | undefined;
    if (pagesOption) {
      const split = id === "split";
      const { el, input, setError } = field(t("option.pages"), t(`option.pages.${split ? "hint_split" : pagesOption.required ? "hint" : "hint_all"}`), { value: options.pages ?? "", autocomplete: "off" });
      const used = () => !split || options.mode === "ranges";
      const check = () => {
        const text = (options.pages ?? "").trim();
        const bad = used() && (text ? !parsePages(text) : pagesOption.required || split);
        setError(bad ? t(text ? "option.pages.error" : "option.pages.empty") : "");
        return !bad;
      };
      input.onchange = () => {
        options.pages = input.value.replace(/\s/g, "");
        if (!options.pages) delete options.pages;
        check();
      };
      checks.push(check);
      pages = { el, toggle: () => (el.hidden = !used()) };
      pages.toggle();
      own.push(el);
    }
    return h("li", { className: "step", "aria-labelledby": `step-${i}` },
      h("div", { className: "step-head" },
        h("h3", { id: `step-${i}` }, t("ring.step", n)),
        action("up", "up", i === 0, () => ((draft.steps = move(draft.steps, i, i - 1)), again({ step: i - 1, key: "up" }))),
        action("down", "down", i === draft.steps.length - 1, () => ((draft.steps = move(draft.steps, i, i + 1)), again({ step: i + 1, key: "down" }))),
        action("remove", "close", false, () => {
          draft.steps.splice(i, 1);
          again({ step: Math.min(i, draft.steps.length - 1), key: "remove" });
        })),
      order,
      ...own);
  };

  // Add a step: Rust gives the tools that can follow. The editor has no files, so only the rules of the order apply.
  const select = h("select", { id: "add-step", disabled: true });
  const addHint = h("p", { className: "hint", id: "add-step-hint", role: "status" }, t("grid.loading"));
  const add = h("button", { type: "button", className: "secondary", disabled: true, onclick: () => {
    const tool = toolOf(select.value);
    if (!tool) return;
    draft.steps.push({ tool: tool.id, options: {} });
    again();
    app.querySelector<HTMLElement>("#add-step")!.focus();
  } }, icon("plus"), t("ring.add_button"));
  select.setAttribute("aria-describedby", "add-step-hint");
  const row = h("div", { className: "add-row" }, select, add);
  const steps = draft.steps.map((step) => step.tool);
  // Rust rejects an order that it does not permit: then no step can follow, and the reason is the order.
  let rejected = false;
  const next = following((before) => backend.nextTools([], before).catch((error: unknown) => {
    rejected = error === "invalid_option";
    throw error;
  }));
  next(steps).then((ids) => {
    if (!select.isConnected) return;
    select.replaceChildren(...ids.flatMap((id) => (toolOf(id) ? [h("option", { value: id }, t(`tool.${id}`))] : [])));
    select.disabled = add.disabled = !select.options.length;
    row.hidden = select.disabled; // Only the reason stays.
    addHint.textContent = select.options.length ? "" : rejected ? t("ring.order_problem") : t("ring.no_more", { tool: t(`tool.${steps.at(-1)}`) });
  }, (error: unknown) => {
    if (select.isConnected) addHint.textContent = t(`error.${toCode(error)}`);
  });

  /** Shows the error of each step that cannot follow the steps before it. Returns the index of the first one, or -1. */
  const checkOrder = async () => {
    const bad = await badStep(draft.steps, (before) => backend.nextTools([], before));
    orderErrors.forEach((el, i) => (el.textContent = i === bad ? t("ring.order") : ""));
    return bad;
  };
  if (draft.steps.length) checkOrder().catch(toCode); // toCode writes the cause to the console.

  const save = h("button", { className: "cta" }, t("ring.save"));
  const form = h("form", { noValidate: true },
    h("section", { className: "steps", "aria-labelledby": "steps-title" },
      h("h2", { id: "steps-title" }, t("ring.steps")),
      draft.steps.length ? h("ol", {}, ...draft.steps.map(stepItem)) : h("p", { className: "hint" }, t("ring.no_steps")),
      h("div", { className: "add" },
        h("label", { htmlFor: "add-step" }, t("ring.add")),
        row,
        addHint)),
    h("div", { className: "ring-panel" },
      nameField,
      commandField,
      problem,
      save,
      from && button(t("ring.delete"), () => void remove(), "secondary")));

  // A step change during a save draws the editor again: the messages go to the elements on the page now.
  const say = (text: string) => editing === draft && (app.querySelector(".ring-panel > .error")!.textContent = text);

  form.onsubmit = async (event) => {
    event.preventDefault();
    problem.textContent = "";
    if (checks.map((check) => check()).includes(false)) return form.querySelector<HTMLElement>("[aria-invalid=true]")?.focus();
    if (!draft.steps.length) return void (problem.textContent = t("ring.no_steps"));
    if (saving.has(draft)) return; // A second save of a new ring would make a copy.
    saving.add(draft);
    save.disabled = true;
    try {
      const bad = await checkOrder();
      if (bad >= 0) {
        say(t("ring.order_problem"));
        return app.querySelector<HTMLElement>(`#step-${bad}`)?.parentElement?.querySelector<HTMLElement>("button:enabled")?.focus();
      }
      // Without the id: the save gives it, and the comparison below looks only for changes of the user.
      const sent = () => JSON.stringify({ ...draft, id: undefined, name: draft.name.trim(), steps: draft.steps.map(normal) });
      const before = sent();
      const ring = await backend.saveRing({ ...JSON.parse(before), id: draft.id });
      // At once, so that a failed reload does not lose them: the next save updates this ring.
      // The saved ring keeps its command, because scripts use it: a name change does not change it now.
      draft.id = ring.id;
      if (!ownCommand.has(draft) && draft.command !== ring.command) {
        // No new drawing: the user can be in the middle of typing, and the focus must stay.
        draft.command = ring.command;
        const input = editing === draft ? app.querySelector<HTMLInputElement>(".ring-panel input.command") : null; // Not the field of a newer editor.
        if (input) {
          input.value = ring.command;
          document.getElementById(`${input.id}-hint`)!.textContent = t("ring.command.hint", { command: ring.command });
        }
      }
      ownCommand.add(draft);
      await reload();
      if (editing !== draft) return redrawHome(); // The user left this editor during the save.
      // The user changed the draft during the save: the editor stays open with the changes.
      if (sent() !== before) return void (notice.textContent = t("ring.saved", { name: ring.name }));
      leave(from ? (rings.find((item) => item.id === ring.id) ?? undefined) : undefined);
      notice.textContent = t("ring.saved", { name: ring.name });
    } catch (error) {
      const code = toCode(error);
      say(code === "invalid_option" ? t("ring.invalid") : t(`error.${code}`));
    } finally {
      saving.delete(draft);
      save.disabled = false;
    }
  };

  async function remove() {
    if (!from || !(await confirmDelete(from))) return;
    try {
      await backend.deleteRing(from.id);
    } catch (error) {
      return void say(t(`error.${toCode(error)}`));
    }
    dropDeleted(from.id);
    // The ring does not exist now: the editor closes also when the reload fails.
    const failed = await reload().then(() => "", (error: unknown) => t(`error.${toCode(error)}`));
    if (editing !== draft) return redrawHome(); // The user left this editor during the delete.
    leave(undefined);
    notice.textContent = `${t("ring.deleted", { name: from.name })} ${failed}`.trim();
  }

  /** The new rings. With files, the rings that fit them change too. */
  async function reload() {
    const turn = ++listReads;
    const list = await backend.listRings();
    if (turn !== listReads) return; // A newer reload runs.
    rings = list;
    const request = files;
    if (!request.length) return;
    const inspection = ++reloads;
    const result = await backend.inspect(request);
    // A newer inspection runs, or other files: the result is late. A new order of the same files keeps it.
    if (inspection === reloads && samePaths(files, request)) found = result;
  }

  const label = t(from ? "ring.title_edit" : "ring.title_new");
  show("editor", label,
    h("header", {}, back(() => leave(from)), heading(label), h("p", {}, t("ring.about"))),
    form);
}

/** A late change of the rings: the home screen shows the new list. The focus stays on the control with the same text. */
function redrawHome() {
  if (screen !== "home") return;
  const text = app.contains(document.activeElement) ? document.activeElement?.textContent : undefined;
  homeScreen();
  if (text) [...app.querySelectorAll("button")].find((el) => el.textContent === text && !el.disabled)?.focus();
}

function confirmDelete(saved: Ring) {
  return new Promise<boolean>((done) => {
    const dialog = h("dialog", { className: "confirm", "aria-labelledby": "confirm-title", "aria-describedby": "confirm-about" },
      h("form", { method: "dialog" },
        h("h2", { id: "confirm-title" }, t("ring.confirm", { name: saved.name })),
        h("p", { id: "confirm-about" }, t("ring.confirm_about")),
        h("div", { className: "buttons" }, h("button", { className: "cta", value: "delete" }, t("ring.delete_yes")), h("button", { className: "secondary", value: "" , autofocus: true }, t("cancel")))));
    dialog.onclose = () => {
      dialog.remove();
      done(dialog.returnValue === "delete");
    };
    document.body.append(dialog);
    dialog.showModal();
  });
}

const infos = (paths: string[]) => found.files.filter((file) => paths.includes(file.path));

// Passwords

function showPassword(input: HTMLInputElement) {
  return h("label", { className: "show" }, h("input", { type: "checkbox", onchange: () => (input.type = input.type === "password" ? "text" : "password") }), t("show"));
}

/** Runs the call. If the files need a password, asks the user and runs it again. open: the screen of the call is still open. */
async function withPassword<T>(group: string[], call: (password?: string) => Promise<T>, open = () => true): Promise<T> {
  let password = group.map((file) => passwords.get(file)).find(Boolean);
  for (;;) {
    try {
      return await call(password);
    } catch (error) {
      if (error !== "password_required" && error !== "wrong_password") throw error;
      if (!open()) throw error;
      password = await askPassword(group, error === "wrong_password");
      if (!password) throw error;
      for (const file of group) passwords.set(file, password);
    }
  }
}

function askPassword(group: string[], wrong: boolean) {
  return new Promise<string | undefined>((done) => {
    const { el, input, setError } = field(
      t("password.label", { name: group.length === 1 ? name(group[0]!) : describe(infos(group)) }),
      t(group.length === 1 ? "password.hint" : "password.hint_many"),
      { type: "password", autocomplete: "off", required: true, autofocus: true });
    if (wrong) setError(t("password.wrong"));
    const dialog = h("dialog", { className: "password", "aria-labelledby": "password-title" },
      h("form", { method: "dialog" },
        h("h2", { id: "password-title" }, t("password.title")),
        el,
        showPassword(input),
        h("div", { className: "buttons" }, h("button", { className: "cta", value: "open" }, t("password.open")), button(t("cancel"), () => dialog.close(), "secondary"))));
    dialog.onclose = () => {
      dialog.remove();
      void resume();
      done(dialog.returnValue === "open" ? input.value : undefined);
    };
    document.body.append(dialog);
    dialog.showModal();
  });
}

// Run

async function run(current: Open, inputs: string[], outputDir?: string) {
  // A ring: one job with the first step, and the next steps in `then`.
  const steps = isRing(current) ? chain(current, tools, values) : undefined;
  const first = steps ? toolOf(steps.first.tool)! : (current as Tool);
  const options = steps ? steps.first.options : { ...values };
  if (current.id === "split" && options.mode !== "ranges") delete options.pages;

  const percent = h("p", { className: "big", role: "progressbar", "aria-label": title(current) });
  const file = h("div", {});
  let shown: string[] | undefined;
  const cancel = button(t("cancel"), () => {
    cancel.disabled = true;
    cancel.textContent = t("run.cancelling");
    job.cancel();
  }, "secondary");
  show("running", t("run.title"), heading(t("run.title")), h("div", { className: "center" }, ring.el, h("div", { className: "drop" }, percent, file)), cancel);

  const job = start({
    tool: first,
    files: inputs,
    options,
    rest: steps?.rest,
    joins: steps?.joins,
    ring: isRing(current) ? current.id : undefined,
    outputDir,
    open: withPassword,
    progress(ratio, group) {
      const value = Math.round(Math.min(1, ratio) * 100);
      percent.textContent = `${value} %`;
      percent.setAttribute("aria-valuenow", String(value));
      ring.light(ratio);
      if (shown !== group) file.replaceChildren(filesLabel(infos((shown = group))));
    },
  });
  const before = copyNotice(infos(inputs), isRing(current) ? current.steps.map((step) => step.tool) : [current.id]);
  const { outputs, failures, noCopy } = await job.done;
  resultScreen(current, outputs, failures, false, noCopy && !before); // The tool screen showed the notice before the run.
  // The user closed the password dialog: there is no result to read.
  if ((handed || waiting.size) && !outputs.length && failures.every(({ code }) => code === "password_required" || code === "wrong_password")) await resume();
}

// Result

/**
 * opening: the failure occurred before the user started the tool, so "try again" opens the tool.
 * noCopy: Rust converted a file that does not permit copies, and the screen before did not say it.
 */
function resultScreen(current: Open, outputs: string[], failures: Failure[], opening = false, noCopy = false) {
  const codes = [...new Set(failures.map((failure) => failure.code))];
  const title = !codes.length ? "title" : outputs.length ? "partial" : codes.every((code) => code === "cancelled") ? "cancelled" : "failed";

  const next = async (code: ErrorCode, failed: string[]) => {
    const repair = toolOf("repair");
    if (code === "cannot_write") {
      const folder = await backend.pickFolder();
      if (folder) void run(current, failed, folder);
    } else if (code === "missing_program") await setFiles(failed, undefined);
    // Inspect the files again: the screen of the ring opens with its new version.
    else if (code === "ring_changed") await setFiles(failed, current);
    // Unlock removes the restrictions. Only a locked file can have restrictions here: inspect sees them in the other files.
    else if (code === "restricted") {
      const locked = failed.filter((path) => found.files.some((file) => file.path === path && file.locked));
      await setFiles(locked.length ? locked : failed, toolOf("unlock"));
    }
    else if (code === "damaged_file" && repair && repair !== current) await setFiles(failed, repair);
    else if (["damaged_file", "unsupported_file", "file_too_large"].includes(code)) await setFiles([], current);
    else if (opening || code === "invalid_option" || code === "cancelled") await setFiles(failed, current);
    else void run(current, failed);
  };

  show("result", t(`done.${title}`),
    h("div", { className: "center" }, ring.el, h("div", { className: "drop" }, heading(t(`done.${title}`)))),
    h("div", { className: "outcome" },
      outputs.length > 0 && h("section", {},
        h("h2", {}, t("done.files")),
        h("ul", {}, ...outputs.map((file) => h("li", { title: file }, name(file)))),
        noCopy && h("p", { className: "hint" }, t("notice.no_copy")),
        h("div", { className: "buttons" },
          button(t("done.reveal"), () => void backend.reveal(outputs), "cta"),
          // A chain without a saved ring: the new files go to the home screen, with the tools that fit them.
          button(t("done.chain"), () => void setFiles(outputs, undefined), "secondary"))),
      ...codes.map((code, i) => {
        const failed = failures.filter((failure) => failure.code === code).flatMap((failure) => failure.files);
        const key = code === "damaged_file" && current === toolOf("repair") ? "unsupported_file" : code;
        return h("section", {},
          h("h2", {}, t(`error.${code}`)),
          h("ul", {}, ...failed.map((file) => h("li", { title: file }, name(file)))),
          button(t(`next.${key}`), () => void next(code, failed), outputs.length || i ? "secondary" : "cta"));
      }),
      button(t(handed || waiting.size ? "handoff.open" : "done.again"), () => void startAgain(), "link")));
  ring.light();
}

// The primary button follows the pointer by a maximum of 8 px.
addEventListener("pointermove", ({ target, clientX, clientY, pointerType }) => {
  const cta = target instanceof Element && pointerType === "mouse" ? target.closest<HTMLElement>(".cta") : null;
  if (!cta) return;
  const box = cta.getBoundingClientRect();
  cta.style.translate = `${((clientX - box.left) / box.width - 0.5) * 16}px ${((clientY - box.top) / box.height - 0.5) * 8}px`;
  cta.onpointerleave = () => (cta.style.translate = "");
});

addEventListener("unhandledrejection", ({ reason }) => (notice.textContent = t(`error.${toCode(reason)}`)));

await backend.onFiles((active) => {
  document.body.classList.toggle("over", active);
  ring.rouse(active);
}, (paths) => void addFiles(paths));
tools = await backend.listTools().catch((error: unknown) => {
  app.textContent = t(`error.${toCode(error)}`);
  throw error;
});
rings = await backend.listRings().catch((error: unknown) => {
  notice.textContent = t(`error.${toCode(error)}`); // The tools still work.
  return [];
});
await backend.onHandoff(() => {
  handed = busy();
  if (handed) sayWait();
  else void resume();
});
homeScreen();
await resume();
