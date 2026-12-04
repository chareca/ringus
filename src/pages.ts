/** start: the page starts a new part, such as the 4 in "1-3,4-10". Split makes one file for each part. */
export type Page = { page: number; rotation?: number; start?: boolean };

// ponytail: without a known page count, a list stops at page 99999.
export function parsePages(text: string, last = 99_999): Page[] | null {
  const pages: Page[] = [];
  for (const part of text.split(",")) {
    const match = /^\s*(\d{1,5})\s*(?:-\s*(\d{1,5})\s*)?$/.exec(part);
    if (!match) return null;
    const from = Number(match[1]);
    const to = Number(match[2] ?? from);
    if (from < 1 || to < from || to > last) return null;
    for (let page = from; page <= to; page++) pages.push({ page, start: page === from });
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

/** Adds the page at its place in the document order, or removes it. */
export function togglePage(pages: Page[], page: number): Page[] {
  if (pages.some((p) => p.page === page)) return pages.filter((p) => p.page !== page);
  const at = pages.findIndex((p) => p.page > page);
  return pages.toSpliced(at < 0 ? pages.length : at, 0, { page });
}
