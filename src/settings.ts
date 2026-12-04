import { version } from "../package.json";
import { backend } from "./backend";
import { h, icon } from "./dom";
import { setLang, t } from "./i18n";
import { ring } from "./ring";

const SECTIONS = { look: "flame", lang: "speech", files: "folder", about: "info" };
const others = new BroadcastChannel("settings"); // The mini window applies the settings too.

/** A panel above the home screen. redraw: draws the home screen again, in the new language. */
export function openSettings(redraw: () => void) {
  let section = "look";
  const stored = (key: string) => localStorage.getItem(key) ?? "";
  const tell = () => others.postMessage({ moves: ring.moves(), lang: stored("lang"), folder: stored("folder") });
  const focus = (selector: string) => dialog.querySelector<HTMLElement>(selector)!.focus();

  /** The name and its explanation at the left, the control at the right. */
  function row(tag: "label" | "div", key: string, control: Node, about = t(`settings.${key}.about`), title = t(`settings.${key}`)) {
    const id = `settings-${key}`;
    if (tag === "label") (control as HTMLElement).setAttribute("aria-label", title);
    if (about) (control as HTMLElement).setAttribute("aria-describedby", id);
    return h(tag, { className: "row" }, h("span", {}, h("b", {}, title), about !== "" && h("small", { id }, about)), control);
  }

  const content: Record<string, () => Node[]> = {
    look() {
      const fire = h("input", { type: "checkbox", role: "switch", checked: ring.moves(), onchange: () => (ring.move(fire.checked), tell()) });
      const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
      return [h("div", { className: "preview" }, ring.copy()), row("label", "fire", fire, t(still ? "settings.reduced" : "settings.fire.about"))];
    },
    lang() {
      const language = (value: string, key: string, title: string) =>
        row("label", key, h("input", {
          type: "radio",
          name: "lang",
          value,
          checked: stored("lang") === value,
          onchange: () => {
            setLang(value);
            tell();
            redraw();
            draw();
            focus(":checked");
          },
        }), value ? "" : t("settings.system.about"), title);
      return [language("", "system", t("settings.system")), language("es", "es", "Español"), language("en", "en", "English")];
    },
    files() {
      const folder = stored("folder");
      const save = (next: string | null) => {
        if (next === null) return; // The user closed the folder dialog.
        localStorage.setItem("folder", next);
        tell();
        draw();
        focus(".content button");
      };
      const used = () => h("span", { className: "used" }, t("settings.used"));
      const button = (key: string, onclick: () => void) => h("button", { type: "button", className: "secondary", onclick }, t(key));
      const choose = button(folder ? "settings.change" : "settings.choose", async () => save(await backend.pickFolder()));
      return [
        row("div", "beside", folder ? button("settings.use", () => save("")) : used()),
        row("div", "folder", h("span", { className: "controls" }, folder !== "" && used(), choose), folder || undefined),
      ];
    },
    about() {
      const source = h("input", { readOnly: true, value: "github.com/chareca/ringus", "aria-label": t("settings.source"), onfocus: () => source.select() });
      return [
        h("div", { className: "brand" }, h("img", { src: "/icon.svg", alt: "", width: 88, height: 88 }), h("p", { className: "big" }, "Ringus"), h("small", {}, t("settings.version", { version }))),
        row("div", "privacy", h("span", {}), t("app.about")),
        row("div", "license", h("span", { className: "value" }, "GPL-3.0")),
        row("div", "source", source),
      ];
    },
  };

  const dialog = h("dialog", {
    className: "settings",
    "aria-labelledby": "settings-title",
    onclick(event: Event) {
      if (event.target === dialog) dialog.close(); // Outside the panel. No return value: false cancels the click.
    },
    onclose: () => {
      dialog.remove();
      document.querySelector<HTMLElement>(".gear-button")?.focus();
    },
  });

  function draw() {
    dialog.replaceChildren(h("div", { className: "panel" },
      h("header", { "data-tauri-drag-region": "" },
        h("h2", { id: "settings-title" }, t("app.settings")),
        h("button", { type: "button", "aria-label": t("settings.close"), title: t("settings.close"), onclick: () => dialog.close() }, icon("exit"))),
      h("nav", { "aria-label": t("app.settings") },
        ...Object.entries(SECTIONS).map(([id, image]) =>
          h("button", { type: "button", "aria-current": String(id === section), onclick: () => {
            section = id;
            draw();
            focus("[aria-current=true]");
          } }, icon(image), t(`settings.${id}`)))),
      h("section", { className: "content", "aria-labelledby": "settings-section" }, h("h3", { id: "settings-section" }, t(`settings.${section}`)), ...content[section]!())));
    ring.light();
  }

  document.body.append(dialog);
  draw(); // The fire only draws in the document.
  dialog.showModal();
  focus("[aria-current=true]");
}
