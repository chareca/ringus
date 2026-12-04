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
pub struct FileInfo {
    pub path: String,
    pub kind: Kind,
    pub locked: bool,
}

#[derive(Debug, Serialize)]
pub struct Inspection {
    pub files: Vec<FileInfo>,
    pub tools: Vec<&'static str>,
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
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

pub const MAX_FILES: usize = 1000;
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
    Tool { id: "repair", family: "optimize", quick: true, suffix: "repaired", ..BASE },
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

fn valid_password(password: &str) -> bool {
    password.len() <= 127 && !password.contains('\0')
}

/// The IDs of the tools that fit all the files.
pub fn fitting(files: &[FileInfo]) -> Vec<&'static str> {
    let fits = |tool: &&Tool| {
        (tool.count.0..=tool.count.1).contains(&files.len())
            && files.iter().all(|file| {
                tool.accepts.contains(&file.kind)
                    && tool.locked.is_none_or(|locked| locked == file.locked)
            })
    };
    TOOLS.iter().filter(fits).map(|tool| tool.id).collect()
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

impl Job {
    /// The value of an option. The first choice is the default.
    pub fn option(&self, id: &str) -> &str {
        let default = || {
            let options = find(&self.tool).map_or(&[][..], |tool| tool.options);
            options
                .iter()
                .find(|option| option.id == id)?
                .choices
                .first()
                .copied()
        };
        self.options
            .get(id)
            .map(String::as_str)
            .or_else(default)
            .unwrap_or("")
    }

    /// The frontend is not trusted. The worker examines the items that need the content of the PDF.
    pub fn validate(&self) -> Result<&'static Tool, ErrorCode> {
        let tool = find(&self.tool).ok_or(ErrorCode::InvalidOption)?;
        let known = |id: &String| tool.options.iter().any(|option| option.id == id);
        let valid = |option: &Opt| {
            let value = self.option(option.id);
            match option.kind {
                "choice" => option.choices.contains(&value),
                _ if value.is_empty() => !option.required,
                "pages" => parse_pages(value).is_some(),
                _ => valid_password(value),
            }
        };
        if !self.options.keys().all(known)
            || !tool.options.iter().all(valid)
            || (self.option("mode") == "ranges" && self.option("pages").is_empty())
        {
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
