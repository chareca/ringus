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
  /**
   * The PDF opens without a password, and its restrictions do not permit copies. pdf_to_image ignores this
   * restriction, so the user gets a notice. Always false for a locked file and for other kinds (inspect cannot know).
   */
  noCopy: boolean;
};

/**
 * What the app can do with these files. Rust decides: the frontend has no rules of its own.
 * `tools` has the IDs of the tools that fit the type, the number and the state of ALL the files.
 * The most probable tool is the first one. Examples: 2 PDF files: merge. 25 images: image_to_pdf.
 * 1 PDF file: no merge. A locked PDF file: unlock is the first tool, and the other tools also
 * work with the password (not protect and to_markdown). An unsupported file: an empty list.
 */
export type Inspection = {
  files: FileInfo[];
  tools: string[];
  /** The rings that fit ALL the files, with the definitions that Rust checked, in the order of list_rings(). */
  rings: Ring[];
};

/** One tool of a chain, with its options. */
export type Step = { tool: string; options: Record<string, string> };

/**
 * A saved chain of tools, with a name of the user. The steps never contain a password:
 * the app asks for the "password" options when the user runs the ring.
 */
export type Ring = {
  id: string;
  /** The name that the app shows, free text ("Listo para mandar"). */
  name: string;
  /**
   * The name for the command line: lowercase letters a-z, digits, "-" and "_", 1 to 40 characters, starts with a letter or a digit,
   * unique ("listo-para-mandar"). save_ring with command "" makes it from the name (accents removed, spaces become "-").
   */
  command: string;
  steps: Step[];
};

export type Job = {
  /** A random ID from the frontend, for cancel(): ASCII letters, digits and "-", at most 64 bytes. Rust refuses other IDs (invalid_option). */
  id: string;
  tool: string;
  inputs: string[];
  options: Record<string, string>;
  /** The password that opens a protected input. */
  password?: string;
  /** Default: the folder of the first input. */
  outputDir?: string;
  /**
   * The next tools of a chain. Each one uses the files that the previous tool made. Only the files of the last tool stay.
   * With `then`, Rust runs each tool for all the inputs (one time for each file, or one time for all of them, as `joins` says),
   * and `inputs` can have more than one file for each tool.
   */
  then?: Step[];
  /**
   * The ID of the ring that the user runs. Rust loads the ring and compares its steps (tools and options, not the
   * passwords) with `tool`, `options` and `then`. If the ring changed or does not exist, the job stops before any
   * worker starts: error "ring_changed". Without `ring`, the job runs as it is (single tools and chains).
   */
  ring?: string;
};

/**
 * `notice` comes at most one time in a job. "no_copy": pdf_to_image opened a file whose restrictions do not permit
 * copies; it converts it anyway. It also comes for a locked file, which inspect cannot examine (FileInfo.noCopy is false).
 */
export type Progress = { done: number; total: number; notice?: "no_copy" };

/**
 * The mini window sends the files to the main window. `tool` is null when the user only opens the app, or with `ring`.
 * Rust joins the handoffs as before; a later tool or ring replaces the earlier one.
 */
export type Handoff = { tool: string | null; ring?: string; paths: string[] };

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
  /** The file has restrictions, and the tool writes a new encryption (merge, protect, restrict). Unlock it first. */
  | "restricted"
  /** The ring changed after the app showed it. The app shows the new version; run it again. */
  | "ring_changed"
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
 *   It also accepts an image (page 1 only), for the thumbnails of a file list.
 * open_main({ handoff: Handoff }): void       opens the main window, or shows it
 * set_busy({ busy: boolean, failed: boolean }): void
 *   The window calls it before the first file and after the last file of a task. If the user closes a busy window,
 *   Rust hides it and the task continues. The next click on the icon (or the next opening of the app) shows it again.
 *   When the task ends in a hidden window: Rust destroys the window if all was correct. If not, it stays for the user.
 * take_handoff(): Handoff | null              the main window calls it at its start and on the event "handoff"
 * next_tools({ paths: string[], steps: string[] }): string[]
 *   The tools that can follow these steps for these files, the most probable first. steps [] gives Inspection.tools.
 *   paths [] (the ring editor): the tools that can follow for some type and number of files, with the order rules.
 *   A rejected promise "invalid_option": the steps themselves cannot follow each other (or do not fit these files).
 *   An empty list: the steps are valid, but nothing can follow them (for example after protect, or after 10 steps).
 *   Rules: protect and restrict are only the last step, unlock is only the first step, to_markdown is only the last step.
 *   A tool is at most one time in a chain. A step does not undo the previous step: image_to_pdf and pdf_to_image do not follow each other.
 * list_rings(): Ring[]                        the saved rings, or the presets before the first change. The user can change and delete the presets.
 * save_ring({ ring: Ring }): Ring             a new ring has id "". Rust rejects a password option, an unknown tool or option, and an order that next_tools does not permit.
 * delete_ring({ id: string }): void
 *
 * Windows: "main" loads index.html. "mini" loads mini.html (360 x 440 px, no title bar, always on top).
 * Rust opens and destroys "mini" when the user clicks the icon in the menu bar. It does not close when it loses the focus.
 *
 * The tools of version 0.1 (id: options). * = required. Q = quick.
 * merge Q (2 or more files; PDF files and images together are permitted; not for files with restrictions)
 * split Q: mode(each,ranges) pages | remove: pages* | extract: pages* | organize: pages*   (these 3: exactly 1 file)
 * rotate: angle(90,180,270) pages | compress Q: level(medium,low,high) | repair Q
 * protect: new_password* (not for locked files or files with restrictions) | unlock (locked files: `password` is the open password or the owner password; files with restrictions that open without a password: no password).
 *   unlock removes the password and also the restrictions.
 * image_to_pdf Q: size(fit,a4) margin(none,small,large) | pdf_to_image Q: mode(pages,images) dpi(150,300)
 * to_markdown Q (PDF files and documents). It uses Microsoft markitdown. Error "missing_program": the installation does not include it.
 * Version 0.2 (family "security"):
 * clean Q (PDF files, JPEG and PNG; not GIF, TIFF or BMP): removes the metadata (author, dates, program, XMP, hidden data;
 *   in photos the location and the camera). It is not a tool to redact content. These stay: the content, the attachments
 *   (without their dates), the color profiles of photos, the orientation of a photo, and comments in the tile parts of
 *   JPEG 2000 images. MuPDF writes all the content streams again, and each inline image gets new data from its pixels.
 *   Streams of data (fonts, images, color profiles, functions, embedded files, media, signature data) keep their bytes.
 *   A stream that the file uses in an unknown place is written again as content: it keeps only what MuPDF reads as
 *   content (usually nothing). Appearances that no page shows and hidden pages (/Names /Templates) stay, and their
 *   content is written again too.
 *   An inline image in a color space without a device name (CalRGB, Lab, a separation) gets RGB pixels.
 *   Known limit: an inline image mask keeps its compressed bytes (a mask has no metadata format, but its bytes stay).
 *   clean stops the job (unsupported_file) for: an encrypted file with a /Crypt filter on a stream that is not XMP
 *   (MuPDF would encrypt that stream again, so it gets damaged), an encrypted result in which a stream that is not
 *   an attachment still has a /Crypt filter (also XMP: the last check cannot read it), a JPEG or JPEG 2000 inline
 *   image mask, a dictionary key <inline>,
 *   objects nested more than 256 levels deep, a page outside the page tree with more than one content part, a result with an EXIF, XMP or IPTC marker
 *   that the last check finds, and a stream of the result that MuPDF cannot decode without a warning (also a
 *   warning after all the data, for example a wrong zlib checksum: fail closed).
 *   The last check reads the result: the raw bytes of each stream that is not an attachment, the decoded bytes of
 *   the streams that are not images and have only filters without loss (Flate, LZW, ASCIIHex, ASCII85, RunLength),
 *   and of an image only the JPEG or JPEG 2000 data behind such filters. Its limits: it does not decode the pixels
 *   of images, so it does not search encoded inline images inside a kept data stream, nor the padding bits of raw
 *   images below 8 bits.
 *   A form or an appearance without /Resources that places with different resources share gets one copy for each.
 *   file_too_large:
 *   - An inline image that clean decodes and writes again: over 100 M pixels, or over 400 MB of pixels in total
 *     for the file. Raw inline images in a device color space and inline image masks keep their bytes, so these
 *     two limits do not apply to them.
 *   - The rewrite of the content: more than 1 GB of memory for MuPDF, or more than 256 MB of copied streams.
 *   - The last check: more than 256 MB of memory to read one stream of the result (raw or decoded; MuPDF reserves
 *     3 times the compressed size of Flate), or a compression bomb. This limit applies to each stream that the
 *     check reads, also a large raw image XObject or a content stream with large raw inline images.
 *   Other known limits: an empty marked sequence (/Span <</MCID n>> BDC EMC) goes, because the filter writes a tag
 *   only when content follows; the structure tree then points to a missing MCID. Tags with content stay.
 *   One object under more than 256 different names stops the job (unsupported_file), also in a valid file.
 *   Forms in forms can make the filter run very long; the time limit of the job then stops it.
 * restrict: print(no,yes) copy(no,yes) edit(no,yes) owner_password* (not for locked files or files with restrictions). The file opens without a password. unlock removes the restrictions (no password).
 *   merge, protect and restrict write a new encryption, so the owner password of an input does not stay. They refuse a
 *   file with restrictions (error "restricted"), also a locked file with restrictions, which inspect cannot
 *   examine without its password. inspect does not offer them for a file that it knows has restrictions: unlock
 *   first (a chain unlock -> merge -> restrict works).
 * Presets (names in the language of the system at the first start): "Listo para mandar" merge + compress,
 * "Fotos a PDF liviano" image_to_pdf + compress (level high), "Compartir sin rastros" clean + compress, "Confidencial" clean + protect.
 *
 * The command line uses the same table. One tool: `ringus merge a.pdf b.pdf` (files after the tool, or after -f).
 * A chain: `ringus --chain merge compress --level high clean -f a.pdf b.pdf` (-c is the short form): each tool name starts a step,
 * and an option belongs to the tool before it. A ring: `ringus ring listo-para-mandar -f a.pdf b.pdf`. The list: `ringus rings`.
 * -f / --files starts the list of files. A chain and a ring need -f.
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
  | "take_handoff"
  | "next_tools"
  | "list_rings"
  | "save_ring"
  | "delete_ring";
