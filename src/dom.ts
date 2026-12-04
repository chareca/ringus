type Child = Node | string | false | undefined;

/** Makes an element. Known names become properties (also "onclick"), the others become attributes. */
export function h<K extends keyof HTMLElementTagNameMap>(tag: K, props: Record<string, unknown> = {}, ...children: Child[]) {
  const el = document.createElement(tag);
  for (const [name, value] of Object.entries(props)) {
    if (name in el) Reflect.set(el, name, value);
    else el.setAttribute(name, String(value));
  }
  el.append(...children.filter((c) => c !== false && c !== undefined));
  return el;
}

/** A pixel icon (base.css). The button around it has the accessible name. */
export const icon = (name: string) => h("i", { className: `icon ${name}`, "aria-hidden": "true" });

let fields = 0;

/** A text or password field with its label, hint and error. */
export function field(label: string, hint: string, props: Record<string, unknown>) {
  const id = `field-${++fields}`;
  const input = h("input", { id, spellcheck: false, ...props, "aria-describedby": `${id}-hint ${id}-error` });
  const error = h("p", { id: `${id}-error`, className: "error" });
  return {
    el: h("div", { className: "field" }, h("label", { htmlFor: id }, label), input, h("p", { id: `${id}-hint`, className: "hint" }, hint), error),
    input,
    setError(text: string) {
      error.textContent = text;
      input.setAttribute("aria-invalid", String(text !== ""));
    },
  };
}

/** Removes the middle of a long name and keeps the extension. */
export function shorten(text: string, max = 19) {
  const letters = [...text];
  return letters.length <= max ? text : `${letters.slice(0, max - 9).join("")}…${letters.slice(-8).join("")}`;
}
