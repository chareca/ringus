import "./style.css";
import { backend } from "./backend";
import type { ErrorCode, Family, Handoff, Inspection, Option, Tool } from "./contract";
import { field, h, icon } from "./dom";
import { pageGrid } from "./grid";
import { t } from "./i18n";
import { parsePages } from "./pages";
import { ring } from "./ring";
import { start, toCode, type Failure } from "./run";
import { openSettings } from "./settings";
import { describe, filesLabel, name, whyNot } from "./tools";

document.documentElement.classList.toggle("mac", navigator.userAgent.includes("Mac"));

const LEFT: Family[] = ["organize", "optimize", "edit"];
const RIGHT: Family[] = ["convert", "security", "ai"];

const app = document.querySelector<HTMLElement>("#app")!;
const notice = document.querySelector<HTMLElement>("#notice")!;
const passwords = new Map<string, string>(); // Only in memory.
let tools: Tool[] = [];
let files: string[] = [];
/** What Rust detected in the files, and the tools that fit. */
let found: Inspection = { files: [], tools: [] };
/** The open tool. undefined: the home screen. */
let tool: Tool | undefined;
let values: Record<string, string> = {};
let screen: "home" | "tool" | "running" | "result" = "home";

const button = (text: string, onclick: () => void, className = "") => h("button", { type: "button", className, onclick }, text);
const back = (onclick: () => void) => h("button", { type: "button", className: "link back", onclick }, icon("left"), t("back"));

function show(next: typeof screen, title: string, ...content: Node[]) {
  // The same screen again: keep the focus on the same button, for example "Move a.pdf up".
  const label = next === screen && document.activeElement?.getAttribute("aria-label");
  screen = next;
  notice.textContent = "";
  document.title = next === "home" ? "Ringus" : `${title} | Ringus`;
  app.className = next;
  app.replaceChildren(...content);
  const same = [...app.querySelectorAll("button")].find((el) => label && !el.disabled && el.getAttribute("aria-label") === label);
  (same ?? app.querySelector("h1")!).focus();
}
const heading = (text: string) => h("h1", { tabIndex: -1 }, text);

function showTool(next: Tool | undefined) {
  if (next !== tool) values = {};
  tool = next;
  if (tool) toolScreen(tool);
  else homeScreen();
}

// Files

/** The inspection that is open now, with the files that it will show. */
let asked: { paths: string[] } | undefined;
/** Files that the user dropped during a task or a password dialog. They open after it. */
const dropped: string[] = [];
/** The mini window sent files during a task. Rust keeps them. */
let handed = false;

const busy = () => screen === "running" || document.querySelector("dialog.password") !== null;

function wait(paths: string[] = []) {
  if (paths.length) dropped.push(...paths);
  else handed = true;
  notice.textContent = t("handoff.wait");
}

async function setFiles(paths: string[], next: Tool | undefined) {
  const unique = [...new Set(paths)];
  const request = (asked = { paths: unique });
  const before = tool;
  const from = screen;
  if (unique.length) notice.textContent = t("mini.looking");
  const result = unique.length
    ? await backend.inspect(unique).catch((error: unknown) => {
        if (asked === request) asked = undefined;
        throw error;
      })
    : { files: [], tools: [] };
  if (asked !== request) return; // The user changed the files during the inspection.
  asked = undefined;
  if (busy() || (screen === "result" && from !== "result")) {
    // A task started during the inspection, and it can be complete now.
    const fresh = unique.filter((path) => !files.includes(path));
    if (fresh.length) wait(fresh);
    return;
  }
  if (unique.join("\n") !== files.join("\n")) delete values.pages;
  files = unique;
  found = result;
  document.querySelector<HTMLDialogElement>("dialog.settings")?.close();
  showTool(tool === before ? next : tool); // The user can open a tool during the inspection.
}

async function addFiles(paths: string[]) {
  if (!paths.length) return;
  if (busy()) return wait(paths);
  if (screen === "result" && !asked) await setFiles(paths, undefined);
  else await setFiles([...(asked?.paths ?? files), ...paths], screen === "result" ? undefined : tool);
}

const pick = async () => addFiles(await backend.pickFiles());

async function startAgain() {
  passwords.clear();
  await setFiles([], undefined);
  await resume();
}

/** Opens the files that wait: from the mini window, and from a drop during a task. */
async function resume() {
  if (busy()) return;
  handed = false;
  const own = dropped.splice(0);
  const handoffs: Handoff[] = [];
  for (let next; (next = await backend.takeHandoff()); ) if (next.paths.length) handoffs.push(next);
  if (!handoffs.length) return addFiles(own);
  const only = handoffs.length === 1 && !own.length ? tools.find((item) => item.id === handoffs[0]!.tool) : undefined;
  await setFiles([...own, ...handoffs.flatMap((handoff) => handoff.paths)], only);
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
    h("div", { className: "families right" }, ...RIGHT.map(family)),
    h("footer", {}, t("app.about"), " ", t("app.license")));
  ring.light();
}

// Tool

function toolScreen(current: Tool) {
  const checks: (() => boolean)[] = []; // Each one shows its error and returns false if the value is not correct.
  const label = t(`tool.${current.id}`);
  const problem = h("p", { className: "error", role: "alert" });
  const work = h("div", { className: "work" }, fileList(current));
  const fits = found.tools.includes(current.id);
  const need = t(`needs.${current.id}`);
  const blocked = () => (!files.length ? t("files.missing") : fits ? "" : need.startsWith("needs.") ? t("needs.other") : need);
  const submit = h("button", { className: "cta" }, label);

  const form = h("form", { noValidate: true }, ...current.options.map(option), problem, submit);
  form.onsubmit = (event) => {
    event.preventDefault();
    problem.textContent = blocked();
    if (checks.map((check) => check()).includes(false)) form.querySelector<HTMLElement>("[aria-invalid=true]")?.focus();
    else if (!problem.textContent) void run(current, files);
  };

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
      if (check()) grid?.read(values[id]);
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
  show("tool", label,
    h("header", {}, back(() => showTool(undefined)), heading(label), h("p", {}, t(`tool.${current.id}.about`))),
    work,
    form);
}

function fileList(current: Tool) {
  const action = (key: string, image: string, file: string, disabled: boolean, change: () => void) =>
    h("button", { type: "button", disabled, "aria-label": t(`files.${key}`, { name: name(file) }), title: t(`files.${key}`, { name: name(file) }), onclick: change }, icon(image));
  const swap = (a: number, b: number) => {
    [files[a], files[b]] = [files[b]!, files[a]!];
    toolScreen(current);
  };
  const rows = files.map((file, i) =>
    h("li", {},
      h("span", { className: "name", title: file }, name(file)),
      current.joins && files.length > 1 && action("up", "up", file, i === 0, () => swap(i, i - 1)),
      current.joins && files.length > 1 && action("down", "down", file, i === files.length - 1, () => swap(i, i + 1)),
      action("remove", "close", file, false, () => void setFiles((asked?.paths ?? files).filter((other) => other !== file), current))));
  return h("section", { className: files.length ? "files" : "files empty", "aria-label": t("files.list") },
    files.length ? h("ol", {}, ...rows) : h("p", {}, t("files.empty")),
    button(t(files.length ? "files.add" : "home.choose"), () => void pick(), "secondary"));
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

async function run(current: Tool, inputs: string[], outputDir?: string) {
  const options = { ...values };
  if (current.id === "split" && options.mode !== "ranges") delete options.pages;

  const percent = h("p", { className: "big", role: "progressbar", "aria-label": t(`tool.${current.id}`) });
  const file = h("div", {});
  let shown: string[] | undefined;
  const cancel = button(t("cancel"), () => {
    cancel.disabled = true;
    cancel.textContent = t("run.cancelling");
    job.cancel();
  }, "secondary");
  show("running", t("run.title"), heading(t("run.title")), h("div", { className: "center" }, ring.el, h("div", { className: "drop" }, percent, file)), cancel);

  const job = start({
    tool: current,
    files: inputs,
    options,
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
  const { outputs, failures } = await job.done;
  resultScreen(current, outputs, failures);
  // The user closed the password dialog: there is no result to read.
  if ((handed || dropped.length) && !outputs.length && failures.every(({ code }) => code === "password_required" || code === "wrong_password")) await resume();
}

// Result

/** opening: the failure occurred before the user started the tool, so "try again" opens the tool. */
function resultScreen(current: Tool, outputs: string[], failures: Failure[], opening = false) {
  const codes = [...new Set(failures.map((failure) => failure.code))];
  const title = !codes.length ? "title" : outputs.length ? "partial" : codes.every((code) => code === "cancelled") ? "cancelled" : "failed";

  const next = async (code: ErrorCode, failed: string[]) => {
    const repair = tools.find((item) => item.id === "repair");
    if (code === "cannot_write") {
      const folder = await backend.pickFolder();
      if (folder) void run(current, failed, folder);
    } else if (code === "missing_program") await setFiles(failed, undefined);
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
        button(t("done.reveal"), () => void backend.reveal(outputs), "cta")),
      ...codes.map((code, i) => {
        const failed = failures.filter((failure) => failure.code === code).flatMap((failure) => failure.files);
        const key = code === "damaged_file" && current.id === "repair" ? "unsupported_file" : code;
        return h("section", {},
          h("h2", {}, t(`error.${code}`)),
          h("ul", {}, ...failed.map((file) => h("li", { title: file }, name(file)))),
          button(t(`next.${key}`), () => void next(code, failed), outputs.length || i ? "secondary" : "cta"));
      }),
      button(t(handed || dropped.length ? "handoff.open" : "done.again"), () => void startAgain(), "link")));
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
await backend.onHandoff(() => (busy() ? wait() : void resume()));
tools = await backend.listTools().catch((error: unknown) => {
  app.textContent = t(`error.${toCode(error)}`);
  throw error;
});
homeScreen();
await resume();
