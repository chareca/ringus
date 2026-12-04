// The contract between the frontend and the Rust code (src-tauri/src/tools.rs). Change the two sides together.

export type Family = "organize" | "optimize" | "convert" | "edit" | "security" | "ai";

export type Option = {
  id: string;
  /** "pages" is a list such as "1-3,5". The order is important. "5@90" also rotates page 5 by 90 degrees. */
  kind: "choice" | "password" | "pages";
  /** Only for "choice". The first one is the default. */
  choices?: string[];
  required: boolean;
};

export type Tool = {
  id: string;
  family: Family;
  /** true: all the files make one result (merge). false: the app runs the tool one time for each file. */
  joins: boolean;
  /** true: the mini window can run the tool immediately, with the default options. false: it opens the main window. */
  quick: boolean;
  options: Option[];
};

export type FileInfo = {
  path: string;
  /** From the content of the file, not from its extension. "document": a file that only to_markdown accepts (Word, Excel, HTML...). */
  kind: "pdf" | "image" | "document" | "unsupported";
  /** The PDF needs a password to open. */
  locked: boolean;
};

/**
 * What the app can do with these files. Rust decides: the frontend has no rules of its own.
 * `tools` has the IDs of the tools that fit the type, the number and the state of ALL the files.
 * The most probable tool is the first one. Examples: 2 PDF files: merge. 25 images: image_to_pdf.
 * 1 PDF file: no merge. A locked PDF file: unlock is the first tool, and the other tools also
 * work with the password (not protect and to_markdown). An unsupported file: an empty list.
 */
export type Inspection = { files: FileInfo[]; tools: string[] };

export type Job = {
  /** A random ID from the frontend, for cancel(). */
  id: string;
  tool: string;
  inputs: string[];
  options: Record<string, string>;
  /** The password that opens a protected input. */
  password?: string;
  /** Default: the folder of the first input. */
  outputDir?: string;
};

export type Progress = { done: number; total: number };

/** The mini window sends the files to the main window. `tool` is null when the user only opens the app. */
export type Handoff = { tool: string | null; paths: string[] };

/** The text of each error is in es.json and en.json. The Rust code never sends text for the user. */
export type ErrorCode =
  | "password_required"
  | "wrong_password"
  | "damaged_file"
  | "unsupported_file"
  | "file_too_large"
  | "invalid_option"
  | "cannot_write"
  | "missing_program"
  | "cancelled"
  | "internal";

/**
 * Tauri commands. A rejected promise contains an ErrorCode.
 *
 * list_tools(): Tool[]
 * inspect({ paths: string[] }): Inspection
 * run({ job: Job, progress: Channel<Progress> }): string[]          the paths of the new files
 * cancel({ id: string }): void
 * page_count({ path: string, password?: string }): number
 * preview({ path: string, page: number, password?: string }): ArrayBuffer   PNG, page from 1, 240 px wide
 * open_main({ handoff: Handoff }): void       opens the main window, or shows it
 * set_busy({ busy: boolean, failed: boolean }): void
 *   The window calls it before the first file and after the last file of a task. If the user closes a busy window,
 *   Rust hides it and the task continues. The next click on the icon (or the next opening of the app) shows it again.
 *   When the task ends in a hidden window: Rust destroys the window if all was correct. If not, it stays for the user.
 * take_handoff(): Handoff | null              the main window calls it at its start and on the event "handoff"
 *
 * Windows: "main" loads index.html. "mini" loads mini.html (360 x 440 px, no title bar, always on top).
 * Rust opens and destroys "mini" when the user clicks the icon in the menu bar. It does not close when it loses the focus.
 *
 * The tools of version 0.1 (id: options). * = required. Q = quick.
 * merge Q (2 or more files; PDF files and images together are permitted)
 * split Q: mode(each,ranges) pages | remove: pages* | extract: pages* | organize: pages*   (these 3: exactly 1 file)
 * rotate: angle(90,180,270) pages | compress Q: level(medium,low,high) | repair Q
 * protect: new_password* (not for locked files) | unlock (only for locked files)
 * image_to_pdf Q: size(fit,a4) margin(none,small,large) | pdf_to_image Q: mode(pages,images) dpi(150,300)
 * to_markdown Q (PDF files and documents). It uses Microsoft markitdown. Error "missing_program": the installation does not include it.
 *
 * The command line uses the same table: `ringus merge a.pdf b.pdf`.
 */
export type Command =
  | "list_tools"
  | "inspect"
  | "run"
  | "cancel"
  | "page_count"
  | "preview"
  | "open_main"
  | "set_busy"
  | "take_handoff";
