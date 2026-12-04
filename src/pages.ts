/** start: the page starts a new part, such as the 4 in "1-3,4-10". Split makes one file for each part. */
export type Page = { page: number; rotation?: number; start?: boolean };

const MAX_PAGES = 100_000; // The same as in src-tauri/src/tools.rs.

// ponytail: without a known page count, a list stops at page 99999.
export function parsePages(text: string, last = 99_999): Page[] | null {
  const pages: Page[] = [];
  for (const part of text.split(",")) {
    const match = /^\s*(\d{1,5})\s*(?:-\s*(\d{1,5})\s*)?(?:@(90|180|270)\s*)?$/.exec(part);
    if (!match) return null;
    const from = Number(match[1]);
    const to = Number(match[2] ?? from);
    if (from < 1 || to < from || to > last || pages.length + to - from >= MAX_PAGES) return null;
    for (let page = from; page <= to; page++) pages.push({ page, start: page === from, rotation: Number(match[3] ?? 0) });
  }
  return pages;
}

export function formatPages(pages: Page[]): string {
  const runs: { from: number; to: number; rotation: number }[] = [];
  for (const { page, rotation = 0, start } of pages) {
    const run = runs.at(-1);
    if (run && !start && !rotation && !run.rotation && page === run.to + 1) run.to = page;
    else runs.push({ from: page, to: page, rotation });
  }
  return runs.map((r) => (r.rotation ? `${r.from}@${r.rotation}` : r.from === r.to ? `${r.from}` : `${r.from}-${r.to}`)).join(",");
}

/** All the pages of the document, in the order of the list. A page that is not in the list follows the page before it. */
export function arrangement(text: string, count: number): (Page & { on: boolean })[] {
  const listed = parsePages(text, count);
  const cards = (listed ?? []).map(({ page, rotation }) => ({ page, rotation, on: true }));
  for (let page = 1; page <= count; page++) {
    if (cards.some((card) => card.page === page)) continue;
    cards.splice(cards.findIndex((card) => card.page === page - 1) + 1, 0, { page, rotation: 0, on: !listed });
  }
  return cards;
}

/** Adds the page at its place in the document order, or removes it. */
export function togglePage(pages: Page[], page: number): Page[] {
  if (pages.some((p) => p.page === page)) return pages.filter((p) => p.page !== page);
  const at = pages.findIndex((p) => p.page > page);
  return pages.toSpliced(at < 0 ? pages.length : at, 0, { page });
}
