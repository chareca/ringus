import { h, shorten } from "./dom";
import type { FileInfo, Tool } from "./contract";
import { lang, t } from "./i18n";

export const name = (path: string) => path.split(/[\\/]/).pop()!;

/** Such as "2 PDF y 3 imágenes". */
export function describe(files: FileInfo[]) {
  const parts = ["pdf", "locked", "image", "document", "unsupported"].flatMap((kind) => {
    const count = files.filter((file) => (file.locked ? "locked" : file.kind) === kind).length;
    return count ? t(`kind.${kind}.${count === 1 ? "one" : "many"}`, { count }) : [];
  });
  return new Intl.ListFormat(lang).format(parts);
}

/** The text for the center of the ring: the name of one file, or what the app detected. */
export function filesLabel(files: FileInfo[]) {
  if (files.length !== 1) return h("p", { className: "big" }, describe(files));
  const full = name(files[0]!.path);
  return h("p", { className: "file", title: full }, h("span", { "aria-hidden": "true" }, shorten(full)), h("span", { className: "only-read" }, full));
}

/** Why no tool fits. Rust decided that: this is only the explanation. */
export const whyNot = (files: FileInfo[]) =>
  t(files.some((file) => file.kind === "unsupported") ? "none.unsupported" : files.some((file) => file.locked) ? "none.locked" : "none.mixed");

export const defaults = (tool: Tool) =>
  Object.fromEntries(tool.options.flatMap((option) => (option.choices ? [[option.id, option.choices[0]!]] : [])));
