// The files of a tool that joins them: a grid of cards with a thumbnail, the position and the name, as in iLovePDF.
import type { FileInfo } from "./contract";
import { h, icon, shorten } from "./dom";
import { t } from "./i18n";
import { sortable } from "./sortable";
import { name } from "./tools";

/** The URL of the thumbnail of each file. One preview for each path: 1000 files do not ask Rust again at each change. */
const thumbs = new Map<string, Promise<string>>();
// ponytail: the cache keeps all the URLs until the window closes (about 20 KB each). Revoke them if the memory is a problem.

type Grid = {
  files: FileInfo[];
  /** The password of a locked file, if the user gave it. */
  password: (path: string) => string | undefined;
  preview: (path: string, password?: string) => Promise<ArrayBuffer>;
  /** The new order, after a move. */
  change: (paths: string[]) => void;
  remove: (path: string) => void;
};

export function fileGrid({ files, password, preview, change, remove }: Grid) {
  const status = h("p", { role: "status", className: "hint" });
  const list = h("ol", { className: "grid file-grid", "aria-label": t("files.grid") });
  const paths = new Map<Element, string>();
  const order = () => [...list.children].map((card) => paths.get(card)!);

  const images = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      if (!isIntersecting) continue;
      images.unobserve(target);
      const path = paths.get(target)!;
      let url = thumbs.get(path);
      if (!url) thumbs.set(path, (url = preview(path, password(path)).then((png) => URL.createObjectURL(new Blob([png], { type: "image/png" })))));
      const sheet = target.querySelector(".sheet")!;
      url.then(
        (src) => sheet.replaceChildren(h("img", { src, alt: "", draggable: false })),
        (error: unknown) => {
          console.warn("preview", error); // The card keeps the name, with a neutral page.
          thumbs.delete(path); // The next grid asks again: the failure can be temporary.
          sheet.replaceChildren(h("span", { className: "blank" }));
        },
      );
    }
  }, { rootMargin: "300px" });

  function moved(card: Element, button?: HTMLButtonElement) {
    number();
    // At the edge, the button is now disabled: another button of the card gets the focus.
    (button?.disabled ? card.querySelector<HTMLElement>("button:enabled") : button)?.focus();
    status.textContent = t("files.moved", { name: name(paths.get(card)!), position: order().indexOf(paths.get(card)!) + 1 });
    change(order());
  }
  /** The position of each card, and the buttons that cannot move it. */
  function number() {
    const all = [...list.children];
    all.forEach((card, i) => {
      card.querySelector(".number")!.textContent = String(i + 1);
      card.querySelector<HTMLButtonElement>(".back")!.disabled = i === 0;
      card.querySelector<HTMLButtonElement>(".forward")!.disabled = i === all.length - 1;
    });
  }

  for (const file of files) {
    const full = name(file.path);
    const action = (key: string, image: string, onclick: (event: Event) => void) =>
      h("button", { type: "button", className: key, "aria-label": t(`files.${key}`, { name: full }), title: t(`files.${key}`, { name: full }), onclick }, icon(image));
    // A locked PDF without its password: a lock. Its preview needs the password.
    const lockedNow = file.locked && !password(file.path);
    const card = h("li", { className: "page" },
      h("div", { className: "thumb", title: full },
        h("span", { className: "sheet" }, lockedNow && icon("lock")),
        h("span", { className: "label" }, h("span", { className: "number" }), h("span", { className: "name", "aria-hidden": "true" }, shorten(full, 16)), h("span", { className: "only-read" }, full))),
      h("div", { className: "actions" },
        action("back", "left", (event) => {
          card.previousElementSibling?.before(card);
          moved(card, event.currentTarget as HTMLButtonElement);
        }),
        action("remove", "close", () => remove(file.path)),
        action("forward", "right", (event) => {
          card.nextElementSibling?.after(card);
          moved(card, event.currentTarget as HTMLButtonElement);
        })));
    paths.set(card, file.path);
    list.append(card);
    if (!lockedNow) images.observe(card);
  }
  number();
  sortable(list, ".page", (card) => moved(card));
  return h("div", { className: "pages" }, status, list);
}
