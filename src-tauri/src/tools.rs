//! The table of the tools and the rules for the input. src/contract.ts describes the same data.

use std::{
    collections::HashMap,
    fs,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    PasswordRequired,
    WrongPassword,
    DamagedFile,
    UnsupportedFile,
    FileTooLarge,
    InvalidOption,
    CannotWrite,
    MissingProgram,
    /// The ring changed (or the user deleted it) after the app showed it.
    RingChanged,
    /// The file has restrictions, and the tool writes a new encryption: unlock the file first.
    Restricted,
    Cancelled,
    Internal,
}

/// The code goes to the window. The cause goes to the log, so it has no paths and no text of a document.
#[derive(Debug, Deserialize, Serialize)]
pub struct Failure {
    pub code: ErrorCode,
    pub cause: String,
}

impl Failure {
    pub fn new(code: ErrorCode, cause: impl Into<String>) -> Self {
        let cause = cause.into();
        Self { code, cause }
    }
}

impl From<ErrorCode> for Failure {
    fn from(code: ErrorCode) -> Self {
        Self::new(code, "")
    }
}

#[derive(Serialize)]
pub struct Opt {
    pub id: &'static str,
    pub kind: &'static str,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub choices: &'static [&'static str],
    pub required: bool,
}

#[derive(Serialize)]
pub struct Tool {
    pub id: &'static str,
    pub family: &'static str,
    pub joins: bool,
    pub quick: bool,
    pub options: &'static [Opt],
    /// The end of the name of each new file, such as "name-merged.pdf".
    #[serde(skip)]
    pub suffix: &'static str,
    #[serde(skip)]
    accepts: &'static [Kind],
    /// The minimum and the maximum number of files.
    #[serde(skip)]
    count: (usize, usize),
    /// Some(true): only locked files. Some(false): only files that are not locked.
    #[serde(skip)]
    pub locked: Option<bool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Pdf,
    Image,
    Document,
    Unsupported,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    pub path: String,
    pub kind: Kind,
    pub locked: bool,
    /// The file opens without a password, but it has restrictions. unlock removes them, without a password.
    #[serde(skip)]
    pub restricted: bool,
    /// The file opens without a password, and its restrictions do not permit copies. pdf_to_image ignores
    /// this restriction; the user gets a notice. False for a locked file: inspect cannot know.
    pub no_copy: bool,
    /// An image that clean cannot clean: GIF, TIFF or BMP.
    #[serde(skip)]
    pub other_image: bool,
}

#[derive(Debug, Serialize)]
pub struct Inspection {
    pub files: Vec<FileInfo>,
    pub tools: Vec<&'static str>,
    /// The rings that fit all the files, from the same read of the rings as the check.
    pub rings: Vec<Ring>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub tool: String,
    pub options: HashMap<String, String>,
}

/// A saved chain. Its steps never contain a password.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ring {
    pub id: String,
    /// The name for the command line. A file of an earlier build has none: it comes from the name.
    #[serde(default)]
    pub command: String,
    pub name: String,
    pub steps: Vec<Step>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Job {
    pub id: String,
    pub tool: String,
    pub inputs: Vec<String>,
    pub options: HashMap<String, String>,
    pub password: Option<String>,
    pub output_dir: Option<String>,
    /// The next steps of a chain. Each step uses the files of the previous step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub then: Option<Vec<Step>>,
    /// The ID of the ring that the user runs. Its steps must be the current steps of the ring (run() checks it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ring: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    /// Comes one time in a job, in a progress message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<Notice>,
}

/// NoCopy: pdf_to_image opened a file whose restrictions do not permit copies; it converts it anyway.
/// inspect cannot see the restrictions of a locked file, so the worker reports them.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Notice {
    NoCopy,
}

pub const MAX_FILES: usize = 1000;
/// The maximum number of steps in a chain.
pub const MAX_STEPS: usize = 10;
/// The maximum number of characters in the name of a ring.
pub const MAX_NAME: usize = 60;
/// The maximum number of bytes in the value of an option of a ring.
pub const MAX_VALUE: usize = 1000;
/// These tools are only the last step of a chain.
const LAST: [&str; 3] = ["protect", "restrict", "to_markdown"];
/// These tools write a new encryption: the owner password of the input does not stay. A file with
/// restrictions would keep them with an owner password that nobody knows, so these tools refuse it (unlock first).
const NEW_ENCRYPTION: [&str; 3] = ["merge", "protect", "restrict"];
const MAX_BYTES: u64 = 2 << 30;
const MAX_PAGES: usize = 100_000;

const fn choice(id: &'static str, choices: &'static [&'static str]) -> Opt {
    Opt {
        id,
        kind: "choice",
        choices,
        required: false,
    }
}

const fn text(id: &'static str, kind: &'static str, required: bool) -> Opt {
    Opt {
        id,
        kind,
        choices: &[],
        required,
    }
}

const BASE: Tool = Tool {
    id: "",
    family: "organize",
    joins: false,
    quick: false,
    options: &[],
    suffix: "",
    accepts: &[Kind::Pdf],
    count: (1, MAX_FILES),
    locked: None,
};

/// The most probable tool is the first one: inspect() keeps this sequence.
#[rustfmt::skip]
pub static TOOLS: &[Tool] = &[
    Tool { id: "unlock", family: "security", suffix: "unlocked", locked: Some(true), ..BASE },
    Tool { id: "image_to_pdf", family: "convert", joins: true, quick: true, suffix: "converted", accepts: &[Kind::Image],
        options: &[choice("size", &["fit", "a4"]), choice("margin", &["none", "small", "large"])], ..BASE },
    Tool { id: "merge", joins: true, quick: true, suffix: "merged", accepts: &[Kind::Pdf, Kind::Image], count: (2, MAX_FILES), ..BASE },
    Tool { id: "compress", family: "optimize", quick: true, suffix: "compressed", options: &[choice("level", &["medium", "low", "high"])], ..BASE },
    Tool { id: "split", quick: true, suffix: "split", options: &[choice("mode", &["each", "ranges"]), text("pages", "pages", false)], ..BASE },
    Tool { id: "organize", suffix: "organized", options: &[text("pages", "pages", true)], count: (1, 1), ..BASE },
    Tool { id: "to_markdown", family: "convert", quick: true, suffix: "converted", accepts: &[Kind::Pdf, Kind::Document], locked: Some(false), ..BASE },
    Tool { id: "pdf_to_image", family: "convert", quick: true, suffix: "image",
        options: &[choice("mode", &["pages", "images"]), choice("dpi", &["150", "300"])], ..BASE },
    Tool { id: "rotate", suffix: "rotated", options: &[choice("angle", &["90", "180", "270"]), text("pages", "pages", false)], ..BASE },
    Tool { id: "extract", suffix: "extracted", options: &[text("pages", "pages", true)], count: (1, 1), ..BASE },
    Tool { id: "remove", suffix: "pages-removed", options: &[text("pages", "pages", true)], count: (1, 1), ..BASE },
    Tool { id: "protect", family: "security", suffix: "protected", options: &[text("new_password", "password", true)], locked: Some(false), ..BASE },
    Tool { id: "restrict", family: "security", suffix: "restricted", locked: Some(false),
        options: &[choice("print", &["no", "yes"]), choice("copy", &["no", "yes"]), choice("edit", &["no", "yes"]), text("owner_password", "password", true)], ..BASE },
    Tool { id: "repair", family: "optimize", quick: true, suffix: "repaired", ..BASE },
    Tool { id: "clean", family: "security", quick: true, suffix: "cleaned", accepts: &[Kind::Pdf, Kind::Image], ..BASE },
];

pub fn find(id: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.id == id)
}

/// The type of a file, from its content.
pub fn kind(path: &Path) -> Kind {
    // A pipe or a device can block the read, so examine the type of the file first.
    if path.is_absolute() && fs::metadata(path).is_ok_and(|file| file.is_file()) {
        read_kind(path).unwrap_or(Kind::Unsupported)
    } else {
        Kind::Unsupported
    }
}

fn read_kind(path: &Path) -> std::io::Result<Kind> {
    const IMAGES: [&[u8]; 6] = [
        b"\xFF\xD8\xFF",
        b"\x89PNG\r\n\x1A\n",
        b"GIF87a",
        b"GIF89a",
        b"II*\0",
        b"MM\0*",
    ];
    let mut file = fs::File::open(path)?;
    let mut head = Vec::new();
    (&mut file).take(8192).read_to_end(&mut head)?;
    // A text can also start with "BM". The size of the second header of a BMP file is less than 256.
    let bitmap = head.starts_with(b"BM") && head.get(15..18) == Some(&[0; 3]);
    let has = |data: &[u8], text: &[u8]| data.windows(text.len()).any(|part| part == text);

    let document = if head.starts_with(b"PK\x03\x04") {
        // Word, Excel, PowerPoint or EPUB. The list of the files is at the end of a ZIP file.
        let mut tail = Vec::new();
        file.seek(SeekFrom::Start(
            file.metadata()?.len().saturating_sub(65_536),
        ))?;
        file.take(65_536).read_to_end(&mut tail)?;
        has(&head, b"application/epub+zip")
            || has(&head, b"[Content_Types].xml")
            || has(&tail, b"[Content_Types].xml")
    } else if bitmap || IMAGES.iter().any(|magic| head.starts_with(magic)) {
        return Ok(Kind::Image);
    } else if has(&head[..head.len().min(1024)], b"%PDF-") {
        return Ok(Kind::Pdf);
    } else {
        // Old Excel and Outlook files, or text.
        head.starts_with(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1")
            || (!head.contains(&0) && is_html_or_table(&head))
    };
    Ok(if document {
        Kind::Document
    } else {
        Kind::Unsupported
    })
}

fn is_html_or_table(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(head).to_lowercase();
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if ["<!doctype html", "<html", "<?xml"]
        .iter()
        .any(|start| text.starts_with(start))
    {
        return true;
    }
    // CSV: the first two lines have the same number of separators. A separator in quotes is text.
    let columns = |line: &str, separator| {
        line.split('"')
            .step_by(2)
            .map(|part| part.matches(separator).count())
            .sum::<usize>()
    };
    let mut lines = text.lines();
    let (Some(first), Some(second)) = (lines.next(), lines.next()) else {
        return false;
    };
    [',', ';', '\t'].iter().any(|separator| {
        columns(first, *separator) > 0 && columns(first, *separator) == columns(second, *separator)
    })
}

/// JPEG and PNG: the image types that clean cleans.
pub fn cleanable(path: &Path) -> bool {
    let mut head = [0; 4];
    let read = fs::File::open(path).and_then(|mut file| file.read_exact(&mut head));
    read.is_ok() && (head.starts_with(b"\xFF\xD8") || head == *b"\x89PNG")
}

pub fn check_file(path: &str, accepts: &[Kind]) -> Result<(), ErrorCode> {
    let path = Path::new(path);
    if !accepts.contains(&kind(path)) {
        return Err(ErrorCode::UnsupportedFile);
    }
    if fs::metadata(path).is_ok_and(|file| file.len() > MAX_BYTES) {
        return Err(ErrorCode::FileTooLarge);
    }
    Ok(())
}

/// The limit of the PDF format is 127 bytes. A longer password is not the password of a file.
pub fn check_password(password: Option<&str>) -> Result<(), ErrorCode> {
    match password {
        Some(password) if !valid_password(password) => Err(ErrorCode::WrongPassword),
        _ => Ok(()),
    }
}

/// lopdf writes a new password in the form of SASLprep, and MuPDF compares the exact bytes. Thus a new password
/// must already have this form, and it must not become empty.
fn normal_password(password: &str) -> bool {
    stringprep::saslprep(password).is_ok_and(|normal| !normal.is_empty() && normal == password)
}

fn valid_password(password: &str) -> bool {
    password.len() <= 127 && !password.contains('\0')
}

/// The IDs of the tools that fit all the files.
pub fn fitting(files: &[FileInfo]) -> Vec<&'static str> {
    if files.is_empty() {
        return Vec::new();
    }
    next_tools(files, &[] as &[&str]).unwrap_or_default()
}

/// The tools that can follow these steps. Without files (the editor of a ring): the tools that can follow
/// for some files. None: the steps do not fit the files, or their order is not permitted.
pub fn next_tools(files: &[FileInfo], steps: &[impl AsRef<str>]) -> Option<Vec<&'static str>> {
    let starts = if files.is_empty() {
        Files::starts()
    } else {
        vec![Files::of(files)]
    };
    let after: Vec<_> = starts
        .into_iter()
        .filter_map(|files| files.after(steps))
        .collect();
    if after.is_empty() {
        return None;
    }
    if steps.len() >= MAX_STEPS
        || steps
            .last()
            .is_some_and(|step| LAST.contains(&step.as_ref()))
    {
        return Some(Vec::new());
    }
    let tools = TOOLS
        .iter()
        .filter(|tool| after.iter().any(|files| files.fits(tool)));
    let names: Vec<&str> = steps.iter().map(AsRef::as_ref).collect();
    let tools = tools.filter(|tool| in_order(&[&names[..], &[tool.id]].concat()));
    let mut tools: Vec<_> = tools.map(|tool| tool.id).collect();
    // For a file with restrictions, unlock is possible, but it is not the most probable tool.
    if !files.iter().any(|file| file.locked)
        && tools.first() == Some(&"unlock")
        && !files.is_empty()
    {
        tools.rotate_left(1);
    }
    Some(tools)
}

/// True if the steps of the ring can follow each other for these files.
/// The app runs a ring for all the files together if a step joins them, and for each file if not.
pub fn ring_fits(files: &[FileInfo], ring: &Ring) -> bool {
    let steps: Vec<_> = ring.steps.iter().map(|step| step.tool.as_str()).collect();
    let options: Vec<_> = ring.steps.iter().map(|step| &step.options).collect();
    let fits = |files: &[FileInfo]| Files::of(files).after_with(&steps, &options).is_some();
    let joins = steps
        .iter()
        .any(|step| find(step).is_some_and(|tool| tool.joins));
    match joins {
        true => fits(files),
        false => !files.is_empty() && files.iter().all(|file| fits(std::slice::from_ref(file))),
    }
}

fn in_order(steps: &[impl AsRef<str>]) -> bool {
    check_order(steps).is_ok()
}

/// The order rules of a chain. The error is a text for the command line.
/// - unlock is only the first step. protect, restrict and to_markdown are only the last step.
/// - A tool is at most one time in a chain.
/// - A step does not undo the previous step: image_to_pdf and pdf_to_image do not follow each other.
pub fn check_order(steps: &[impl AsRef<str>]) -> Result<(), String> {
    if steps.len() > MAX_STEPS {
        return Err(format!("A chain has a maximum of {MAX_STEPS} steps."));
    }
    let steps: Vec<&str> = steps.iter().map(AsRef::as_ref).collect();
    for (index, step) in steps.iter().enumerate() {
        let previous = index.checked_sub(1).map(|index| steps[index]);
        if index > 0 && *step == "unlock" {
            return Err("unlock can only be the first step.".into());
        }
        if index + 1 < steps.len() && LAST.contains(step) {
            return Err(format!("{step} can only be the last step."));
        }
        let undo = matches!(
            (previous, *step),
            (Some("image_to_pdf"), "pdf_to_image") | (Some("pdf_to_image"), "image_to_pdf")
        );
        if previous == Some(*step) || undo {
            return Err(format!(
                "{step} cannot follow {}.",
                previous.unwrap_or_default()
            ));
        }
        if steps[..index].contains(step) {
            return Err(format!("{step} can be only one time in a chain."));
        }
    }
    Ok(())
}

/// One file of a step of a chain.
#[derive(Clone, Copy)]
struct State {
    kind: Kind,
    locked: bool,
    restricted: bool,
    other_image: bool,
}

impl State {
    const fn new(kind: Kind, locked: bool) -> Self {
        Self {
            kind,
            locked,
            restricted: false,
            other_image: false,
        }
    }

    fn fits(&self, tool: &Tool) -> bool {
        let lock = match tool.locked {
            None => true,
            // unlock: a locked file, or a file with restrictions.
            Some(true) => self.locked || self.restricted,
            Some(false) => !self.locked,
        };
        tool.accepts.contains(&self.kind)
            && lock
            && !(self.restricted && NEW_ENCRYPTION.contains(&tool.id))
            && !(tool.id == "clean" && self.other_image)
    }
}

/// The files of one step of a chain, and their minimum and maximum number.
struct Files {
    kinds: Vec<State>,
    count: (usize, usize),
}

impl Files {
    /// The files that a ring can get: PDF files, locked PDF files, images, documents, or PDF files and images.
    fn starts() -> Vec<Self> {
        let kinds = [
            vec![State::new(Kind::Pdf, false)],
            vec![State::new(Kind::Pdf, true)],
            vec![State::new(Kind::Image, false)],
            vec![State::new(Kind::Document, false)],
            vec![State::new(Kind::Pdf, false), State::new(Kind::Image, false)],
        ];
        kinds
            .into_iter()
            .map(|kinds| Self {
                kinds,
                count: (1, MAX_FILES),
            })
            .collect()
    }

    fn of(files: &[FileInfo]) -> Self {
        let kinds = files
            .iter()
            .map(|file| State {
                kind: file.kind,
                locked: file.locked,
                restricted: file.restricted,
                other_image: file.other_image,
            })
            .collect();
        Self {
            kinds,
            count: (files.len(), files.len()),
        }
    }

    fn fits(&self, tool: &Tool) -> bool {
        tool.count.0 <= self.count.1
            && self.count.0 <= tool.count.1
            && self.kinds.iter().all(|file| file.fits(tool))
    }

    /// The files after these steps. None: a step does not fit.
    fn after(self, steps: &[impl AsRef<str>]) -> Option<Self> {
        self.after_with(steps, &[])
    }

    /// `options`: the saved options of the steps, if they are known. split with ranges then gives a known
    /// number of files.
    fn after_with(
        mut self,
        steps: &[impl AsRef<str>],
        options: &[&HashMap<String, String>],
    ) -> Option<Self> {
        if steps.len() > MAX_STEPS || !in_order(steps) {
            return None;
        }
        for (index, step) in steps.iter().enumerate() {
            let tool = find(step.as_ref()).filter(|tool| self.fits(tool))?;
            let made = match tool.id {
                "pdf_to_image" => Kind::Image,
                "to_markdown" => Kind::Unsupported,
                _ => Kind::Pdf,
            };
            let mut kinds: Vec<_> = self
                .kinds
                .iter()
                .map(|file| {
                    let kind = if tool.id == "clean" { file.kind } else { made };
                    let pdf = kind == Kind::Pdf && tool.id != "unlock";
                    State {
                        kind,
                        locked: (file.locked && pdf) || tool.id == "protect",
                        restricted: (file.restricted && pdf) || tool.id == "restrict",
                        other_image: file.other_image && tool.id == "clean",
                    }
                })
                .collect();
            self.count = match tool.id {
                _ if tool.joins => {
                    // A joined file has no restrictions: merge refuses them.
                    kinds = vec![State::new(made, kinds.iter().any(|file| file.locked))];
                    (1, 1)
                }
                "split" => match options.get(index) {
                    // Each part of the list ("1-2,3") is one file. The mode "each" has no list (normalize).
                    Some(options) => {
                        let pages = parse_pages(value("split", options, "pages"));
                        let parts = match (value("split", options, "mode"), pages) {
                            ("ranges", Some(groups)) => Some(groups.len()),
                            _ => None,
                        };
                        match parts {
                            // MAX_FILES + 1: more files than a later step accepts, so that step does not fit.
                            Some(parts) => (
                                (self.count.0.saturating_mul(parts)).min(MAX_FILES + 1),
                                (self.count.1.saturating_mul(parts)).min(MAX_FILES + 1),
                            ),
                            None => (self.count.0, MAX_FILES),
                        }
                    }
                    None => (self.count.0, MAX_FILES),
                },
                "pdf_to_image" => (self.count.0, MAX_FILES),
                _ => self.count,
            };
            self.kinds = kinds;
        }
        Some(self)
    }
}

/// The maximum number of characters in the command of a ring.
pub const MAX_COMMAND: usize = 40;

/// a-z, digits, "-" and "_". The first character is a letter or a digit.
pub fn valid_command(command: &str) -> bool {
    (1..=MAX_COMMAND).contains(&command.len())
        && command.starts_with(|first: char| first.is_ascii_lowercase() || first.is_ascii_digit())
        && command
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_".contains(&byte))
}

/// A command from a name: "Ñandú más rápido" gives "nandu-mas-rapido". If it is in use: "nandu-mas-rapido-2".
pub fn command_from(name: &str, used: &std::collections::HashSet<String>) -> String {
    use unicode_normalization::UnicodeNormalization;
    // The same steps as src/commands.ts (src/command-cases.json tests the two): NFD without the accents, lowercase,
    // and each group of other characters becomes one "-".
    let plain = name
        .nfd()
        .filter(|letter| !('\u{300}'..='\u{36f}').contains(letter))
        .collect::<String>()
        .to_lowercase();
    let mut base = String::new();
    for letter in plain.chars() {
        if letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '_' {
            base.push(letter);
        } else if !base.ends_with('-') {
            base.push('-');
        }
    }
    let trim = |text: &str, size: usize| {
        let text = text.trim_start_matches(['-', '_']);
        let text: String = text.chars().take(size).collect();
        text.trim_end_matches('-').to_owned()
    };
    let base = Some(trim(&base, MAX_COMMAND)).filter(|base| !base.is_empty());
    let base = base.unwrap_or_else(|| "ring".into());
    (1..)
        .map(|number| match number {
            1 => base.clone(),
            _ => {
                let suffix = format!("-{number}");
                trim(&base, MAX_COMMAND - suffix.len()) + &suffix
            }
        })
        .find(|command| !used.contains(command))
        .unwrap_or_default()
}

impl Ring {
    /// The frontend is not trusted, and a person can change the file of the rings.
    pub fn check(&self) -> Result<(), ErrorCode> {
        let name = &self.name;
        let valid_name = !name.trim().is_empty()
            && name.chars().count() <= MAX_NAME
            && !name.chars().any(char::is_control);
        let command = self.command.is_empty() || valid_command(&self.command);
        if !valid_name || !command || self.steps.is_empty() || self.steps.len() > MAX_STEPS {
            return Err(ErrorCode::InvalidOption);
        }
        for step in &self.steps {
            check_options(&step.tool, &step.options, true)?;
        }
        let steps: Vec<_> = self.steps.iter().map(|step| step.tool.as_str()).collect();
        match next_tools(&[], &steps) {
            Some(_) => Ok(()),
            None => Err(ErrorCode::InvalidOption),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Page {
    /// From 1.
    pub number: usize,
    pub rotation: i32,
}

/// "1-3,5@90" gives one group for each part between the commas.
pub fn parse_pages(text: &str) -> Option<Vec<Vec<Page>>> {
    let number = |text: &str| {
        let text = text.trim();
        (text.len() <= 5 && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse().ok().filter(|number| *number > 0))?
    };
    let mut total = 0;
    text.split(',')
        .map(|part| {
            let (pages, rotation) = match part.split_once('@') {
                None => (part, 0),
                Some((page, angle)) => (
                    page,
                    angle
                        .trim()
                        .parse()
                        .ok()
                        .filter(|angle| [90, 180, 270].contains(angle))?,
                ),
            };
            let (from, to): (usize, usize) = match pages.split_once('-') {
                None => (number(pages)?, number(pages)?),
                Some((from, to)) => (number(from)?, number(to)?),
            };
            total += to.checked_sub(from)? + 1;
            (total <= MAX_PAGES).then(|| {
                (from..=to)
                    .map(|number| Page { number, rotation })
                    .collect()
            })
        })
        .collect()
}

/// The value of an option. The first choice is the default.
fn value<'a>(tool: &str, options: &'a HashMap<String, String>, id: &str) -> &'a str {
    let default = || {
        let options = find(tool).map_or(&[][..], |tool| tool.options);
        options
            .iter()
            .find(|option| option.id == id)?
            .choices
            .first()
            .copied()
    };
    options
        .get(id)
        .map(String::as_str)
        .or_else(default)
        .unwrap_or("")
}

/// An option that has no effect: the page list of split in the mode "each". A job and a new ring with it
/// are not valid, because the user expects an effect. Only a file of an earlier build loses it (normalize).
fn without_effect(tool: &str, options: &HashMap<String, String>) -> bool {
    tool == "split"
        && value(tool, options, "mode") == "each"
        && options.get("pages").is_some_and(|pages| !pages.is_empty())
}

impl Step {
    /// Removes an option without effect. True if there was one.
    pub fn normalize(&mut self) -> bool {
        let found = without_effect(&self.tool, &self.options);
        if found {
            self.options.remove("pages");
        }
        found
    }

    /// True if the two steps do the same: the same tool, and the same value of each option that a ring keeps
    /// (not the passwords), after normalize. A missing option has its default value.
    pub fn same_as(&self, other: &Step) -> bool {
        let (mut one, mut two) = (self.clone(), other.clone());
        one.normalize();
        two.normalize();
        let Some(tool) = find(&one.tool).filter(|_| one.tool == two.tool) else {
            return false;
        };
        tool.options
            .iter()
            .filter(|option| option.kind != "password")
            .all(|option| {
                value(&one.tool, &one.options, option.id)
                    == value(&two.tool, &two.options, option.id)
            })
    }

    /// The text for the command line, if the step has an option without effect.
    pub fn option_without_effect(&self) -> Option<&'static str> {
        without_effect(&self.tool, &self.options)
            .then_some("--pages works only with --mode ranges.")
    }
}

/// The options of one step. A ring has no passwords: the app asks for them when the user runs it.
fn check_options(
    tool: &str,
    options: &HashMap<String, String>,
    ring: bool,
) -> Result<&'static Tool, ErrorCode> {
    let tool = find(tool).ok_or(ErrorCode::InvalidOption)?;
    let known = |id: &String| {
        let option = tool.options.iter().find(|option| option.id == id);
        option.is_some_and(|option| !ring || option.kind != "password")
    };
    let valid = |option: &Opt| {
        let value = value(tool.id, options, option.id);
        match option.kind {
            "choice" => option.choices.contains(&value),
            _ if value.is_empty() => !option.required || (ring && option.kind == "password"),
            "pages" => parse_pages(value).is_some(),
            _ => valid_password(value) && normal_password(value),
        }
    };
    let ranges = value(tool.id, options, "mode") == "ranges";
    let short = |value: &String| !ring || value.len() <= MAX_VALUE;
    if !options.keys().all(known)
        || without_effect(tool.id, options)
        || !options.values().all(short)
        || !tool.options.iter().all(valid)
        || (ranges && value(tool.id, options, "pages").is_empty())
    {
        return Err(ErrorCode::InvalidOption);
    }
    Ok(tool)
}

impl Job {
    pub fn option(&self, id: &str) -> &str {
        value(&self.tool, &self.options, id)
    }

    /// The tool IDs of all the steps.
    pub fn tools(&self) -> Vec<&str> {
        let then = self.then.iter().flatten().map(|step| step.tool.as_str());
        std::iter::once(self.tool.as_str()).chain(then).collect()
    }

    /// All the steps of the chain: the first tool with its options, then the next steps.
    pub fn chain(&self) -> Vec<Step> {
        let first = Step {
            tool: self.tool.clone(),
            options: self.options.clone(),
        };
        std::iter::once(first)
            .chain(self.then.iter().flatten().cloned())
            .collect()
    }

    /// One job for each step. The next steps get their inputs when the previous step is complete.
    pub fn steps(&self) -> Vec<Job> {
        let first = Job {
            then: None,
            ..self.clone()
        };
        let then = self.then.iter().flatten().map(|step| Job {
            tool: step.tool.clone(),
            inputs: Vec::new(),
            options: step.options.clone(),
            output_dir: None,
            ..first.clone()
        });
        std::iter::once(first.clone()).chain(then).collect()
    }

    /// The frontend is not trusted. The worker examines the items that need the content of the PDF.
    pub fn validate(&self) -> Result<&'static Tool, ErrorCode> {
        // The ID goes into the log: ASCII letters, digits and "-", at most 64. The command line uses "".
        let id = self
            .id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        // The ring ID is only compared with saved IDs, which are at most 64 bytes.
        if !id || self.id.len() > 64 || self.ring.as_ref().is_some_and(|ring| ring.len() > 64) {
            return Err(ErrorCode::InvalidOption);
        }
        let tool = check_options(&self.tool, &self.options, false)?;
        for step in self.then.iter().flatten() {
            check_options(&step.tool, &step.options, false)?;
        }
        let tools = self.tools();
        if tools.len() > MAX_STEPS || !in_order(&tools) {
            return Err(ErrorCode::InvalidOption);
        }
        if !(tool.count.0..=tool.count.1).contains(&self.inputs.len()) {
            return Err(ErrorCode::UnsupportedFile);
        }
        if self
            .output_dir
            .as_ref()
            .is_some_and(|folder| !Path::new(folder).is_absolute())
        {
            return Err(ErrorCode::CannotWrite);
        }
        check_password(self.password.as_deref())?;
        for path in &self.inputs {
            check_file(path, tool.accepts)?;
        }
        Ok(tool)
    }
}
