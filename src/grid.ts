import { h, icon } from "./dom";
import { t } from "./i18n";
import { arrangement, formatPages, parsePages, togglePage, type Page } from "./pages";

type Grid = {
  count: number;
  /** true: the user also moves and rotates the pages. The list is then the complete new document. */
  arrange: boolean;
  /** An empty list means all the pages. */
  all: boolean;
  /** The current page list, such as "1-3,5". */
  value: string;
  preview: (page: number) => Promise<ArrayBuffer>;
  change: (value: string) => void;
};

export function pageGrid({ count, arrange, all, value, preview, change }: Grid) {
  const status = h("p", { role: "status", className: "hint" });
  const list = h("div", { className: "grid", role: "group", "aria-label": t("grid.label") });
  const cards = new Map<Element, Page & { on: boolean; draw: () => void }>();
  const inOrder = () => [...list.children].map((el) => cards.get(el)!);

  const images = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      if (!isIntersecting) continue;
      images.unobserve(target);
      const img = target.querySelector("img")!;
      preview(cards.get(target)!.page).then(
        (png) => {
          img.onload = () => URL.revokeObjectURL(img.src);
          img.src = URL.createObjectURL(new Blob([png], { type: "image/png" }));
        },
        (error: unknown) => console.warn("preview", error), // The card keeps its number.
      );
    }
  }, { rootMargin: "300px" });

  function update(message = "") {
    const on = inOrder().filter((card) => card.on);
    if (arrange) value = formatPages(on);
    change(value);
    status.textContent = message || (all && !value ? t("grid.all") : t("grid.count", { on: on.length, count }));
  }

  function move(card: HTMLElement, step: number, button: HTMLElement) {
    const other = step < 0 ? card.previousElementSibling : card.nextElementSibling;
    if (!other) return;
    other[step < 0 ? "before" : "after"](card);
    button.focus();
    moved(card);
  }
  const moved = (card: Element) =>
    update(t("grid.moved", { page: cards.get(card)!.page, position: [...list.children].indexOf(card) + 1 }));

  for (const { page, rotation = 0, on } of arrangement(arrange ? value : "", count)) {
    const img = h("img", { alt: "", draggable: false });
    const thumb = h("button", { type: "button", className: "thumb", "aria-label": t("grid.page", { page }) }, h("span", { className: "sheet" }, img), h("span", {}, String(page)));
    const action = (name: string, image: string, onclick: (event: Event) => void) =>
      h("button", { type: "button", "aria-label": t(`grid.${name}`, { page }), title: t(`grid.${name}`, { page }), onclick }, icon(image));
    const card = h("div", { className: "page" }, thumb);
    const state = {
      page,
      rotation,
      on,
      draw() {
        thumb.setAttribute("aria-pressed", String(state.on));
        img.dataset.rotation = String(state.rotation);
      },
    };
    thumb.onclick = () => {
      if (!arrange) return read(formatPages(togglePage(parsePages(value, count) ?? [], page)));
      state.on = !state.on;
      state.draw();
      update();
    };
    if (arrange) {
      card.append(
        h("div", { className: "actions" },
          action("back", "left", (event) => move(card, -1, event.currentTarget as HTMLElement)),
          action("rotate", "turn", () => {
            state.rotation = (state.rotation + 90) % 360;
            state.draw();
            update(t("grid.rotated", { page, angle: state.rotation }));
          }),
          action("forward", "right", (event) => move(card, 1, event.currentTarget as HTMLElement))),
      );
    }
    cards.set(card, state);
    list.append(card);
    images.observe(card);
  }

  /** Shows a new page list (pick mode). */
  function read(next: string) {
    value = next;
    const on = new Set(parsePages(value, count)?.map((p) => p.page));
    for (const card of cards.values()) {
      card.on = on.has(card.page);
      card.draw();
    }
    update();
  }

  // Only the current card is in the Tab order. The arrow keys go to the other cards.
  function current(card: Element) {
    for (const button of list.querySelectorAll("button")) button.tabIndex = card.contains(button) ? 0 : -1;
  }
  list.addEventListener("focusin", (event) => current((event.target as Element).closest(".page")!));
  list.onkeydown = (event) => {
    const columns = getComputedStyle(list).gridTemplateColumns.split(" ").length;
    const step = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -columns, ArrowDown: columns, Home: -count, End: count }[event.key];
    if (!step) return;
    event.preventDefault();
    const all = [...list.children];
    const card = (event.target as Element).closest(".page")!;
    const next = all[Math.max(0, Math.min(count - 1, all.indexOf(card) + step))]!;
    const index = [...card.querySelectorAll("button")].indexOf(event.target as HTMLButtonElement);
    next.querySelectorAll("button")[index]!.focus();
  };

  // Pointer events, because HTML drag and drop does not work in the Tauri window on Windows.
  let drag: { card: HTMLElement; x: number; y: number; active: boolean } | undefined;
  if (arrange) {
    list.onpointerdown = (event) => {
      const card = (event.target as Element).closest<HTMLElement>(".thumb")?.parentElement;
      drag = card && event.button === 0 && event.pointerType !== "touch" ? { card, x: event.clientX, y: event.clientY, active: false } : undefined;
    };
    list.onpointermove = (event) => {
      if (!drag || (!drag.active && Math.hypot(event.clientX - drag.x, event.clientY - drag.y) < 6)) return;
      if (!drag.active) list.setPointerCapture(event.pointerId);
      drag.active = true;
      drag.card.classList.add("dragged");
      const over = document.elementFromPoint(event.clientX, event.clientY)?.closest(".page");
      if (!over || over === drag.card || !list.contains(over)) return;
      const after = drag.card.compareDocumentPosition(over) & Node.DOCUMENT_POSITION_FOLLOWING;
      over[after ? "after" : "before"](drag.card);
    };
    list.onpointerup = list.onpointercancel = () => {
      if (!drag?.active) return (drag = undefined);
      drag.card.classList.remove("dragged");
      moved(drag.card);
      // The click event comes after this event. Its handler clears the drag.
      setTimeout(() => (drag = undefined));
    };
    list.addEventListener("click", (event) => drag?.active && event.stopPropagation(), true);
  }

  if (arrange) {
    for (const card of cards.values()) card.draw();
    update();
  } else read(value);
  current(list.firstElementChild!);
  return { el: h("div", { className: "pages" }, status, list), read };
}
