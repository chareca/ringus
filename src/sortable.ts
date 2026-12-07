/**
 * The keyboard and the pointer for a grid of cards (pages or files).
 * - Only the buttons of the current card are in the Tab order. The arrow keys go to the same button of another card.
 * - drag: the user moves a card with the pointer (its ".thumb"). The buttons of the card are the alternative (WCAG 2.5.7).
 * Pointer events, because HTML drag and drop does not work in the Tauri window on Windows.
 */
export function sortable(list: HTMLElement, card: string, drag: false | ((moved: HTMLElement) => void)) {
  const current = (item: Element | null) => {
    if (!item) return;
    for (const button of list.querySelectorAll("button")) button.tabIndex = item.contains(button) ? 0 : -1;
  };
  list.addEventListener("focusin", (event) => current((event.target as Element).closest(card)));
  list.addEventListener("keydown", (event) => {
    const all = [...list.querySelectorAll(card)];
    const columns = getComputedStyle(list).gridTemplateColumns.split(" ").length;
    const step = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -columns, ArrowDown: columns, Home: -all.length, End: all.length }[event.key];
    const item = (event.target as Element).closest(card);
    if (!step || !item) return;
    event.preventDefault();
    const next = all[Math.max(0, Math.min(all.length - 1, all.indexOf(item) + step))]!;
    const index = [...item.querySelectorAll("button")].indexOf(event.target as HTMLButtonElement);
    const same = next.querySelectorAll("button")[Math.max(0, index)];
    (same?.disabled ? next.querySelector<HTMLElement>("button:enabled") : same)?.focus();
  });
  // After a change of the cards: the first card is the current one.
  const reset = () => current(list.querySelector(card));
  reset();
  if (!drag) return reset;

  let held: { card: HTMLElement; x: number; y: number; active: boolean } | undefined;
  list.onpointerdown = (event) => {
    const item = (event.target as Element).closest(".thumb")?.closest<HTMLElement>(card);
    held = item && event.button === 0 && event.pointerType !== "touch" ? { card: item, x: event.clientX, y: event.clientY, active: false } : undefined;
  };
  list.onpointermove = (event) => {
    if (!held || (!held.active && Math.hypot(event.clientX - held.x, event.clientY - held.y) < 6)) return;
    if (!held.active) list.setPointerCapture(event.pointerId);
    held.active = true;
    held.card.classList.add("dragged");
    const over = document.elementFromPoint(event.clientX, event.clientY)?.closest(card);
    if (!over || over === held.card || !list.contains(over)) return;
    const after = held.card.compareDocumentPosition(over) & Node.DOCUMENT_POSITION_FOLLOWING;
    over[after ? "after" : "before"](held.card);
  };
  list.onpointerup = list.onpointercancel = () => {
    if (!held?.active) return (held = undefined);
    held.card.classList.remove("dragged");
    drag(held.card);
    // The click event comes after this event. Its handler clears the drag.
    setTimeout(() => (held = undefined));
  };
  // The click at the end of a drag is not a click on the card. A click from the keyboard (detail 0) always works.
  list.addEventListener("click", (event) => held?.active && event.detail > 0 && event.stopPropagation(), true);
  return reset;
}
