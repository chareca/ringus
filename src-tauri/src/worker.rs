//! The worker process: it reads one request from stdin, does the work with MuPDF and exits.

use std::{
    cell::RefCell,
    collections::HashSet,
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    rc::Rc,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use lopdf::{
    EncryptionState, EncryptionVersion, LoadOptions, Permissions,
    encryption::crypt_filters::{Aes256CryptFilter, CryptFilter},
};
use mupdf::{
    ColorParams, Colorspace, Device, Document, DocumentWriter, Image, ImageFormat, Matrix, Outline,
    Page as AnyPage, Pixmap, Rect,
    device::NativeDevice,
    pdf::{Encryption, PdfDocument, PdfObject, PdfWriteOptions, Permission},
};
use serde_json::{Value, json};

use crate::{
    clean,
    copy::Source,
    inline,
    jobs::{Reply, Request},
    tools::{self, ErrorCode, Failure, Job, Kind, Notice, Page, Progress, parse_pages},
};

pub type Result<T> = std::result::Result<T, Failure>;

const A4: (f32, f32) = (595.0, 842.0);
/// Stops a page with a very large size before it uses all the memory.
const MAX_PIXELS: f32 = 100_000_000.0;

/// The folder of the new files, until the job is complete.
static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);
/// The program that the worker runs (markitdown).
static PROGRAM: Mutex<Option<Child>> = Mutex::new(None);

pub fn main() {
    let mut line = String::new();
    let reply = match io::stdin()
        .read_line(&mut line)
        .map(|_| serde_json::from_str(&line))
    {
        Ok(Ok(request)) => {
            if let Request::Run { folder, .. } = &request {
                *FOLDER.lock().unwrap() = Some(folder.clone());
            }
            thread::spawn(stop_with_app);
            answer(request).map_or_else(Reply::Error, |value| {
                FOLDER.lock().unwrap().take();
                Reply::Done(value)
            })
        }
        _ => Reply::Error(Failure::new(ErrorCode::Internal, "request")),
    };
    send(&reply);
}

fn send(reply: &Reply) {
    println!("{}", serde_json::to_string(reply).unwrap());
}

/// The app closes stdin when the user cancels. The system closes it when the app stops.
fn stop_with_app() {
    let _ = io::copy(&mut io::stdin(), &mut io::sink());
    // The lock stays until the end, so no new program starts.
    let mut program = PROGRAM.lock().unwrap();
    if let Some(program) = program.as_mut() {
        let _ = program.kill();
        let _ = program.wait();
    }
    if let Some(folder) = FOLDER.lock().unwrap().take() {
        // The other thread can still write a new file, so one attempt is not always sufficient.
        for _ in 0..50 {
            if fs::remove_dir_all(&folder).is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
    std::process::exit(1);
}

/// The limit of the decoded data of the inline images of one file. The tests can make it smaller.
fn inline_budget() -> u64 {
    #[cfg(debug_assertions)]
    if let Some(budget) = env::var("RINGUS_INLINE_BUDGET")
        .ok()
        .and_then(|budget| budget.parse().ok())
    {
        return budget;
    }
    inline::MAX_INLINE_BYTES
}

/// Microsoft markitdown, from the resources of the app. An old one from PATH can have security errors.
fn markitdown() -> Option<PathBuf> {
    // Only for the tests. A release build does not have it.
    #[cfg(debug_assertions)]
    if let Some(program) = env::var_os("RINGUS_MARKITDOWN") {
        return Some(program.into());
    }
    let resources = if cfg!(target_os = "macos") {
        "../Resources/markitdown"
    } else if cfg!(windows) {
        "markitdown"
    } else {
        "../lib/Ringus/markitdown"
    };
    let program = env::current_exe().ok()?.parent()?.join(resources);
    Some(program.join(format!("markitdown{}", env::consts::EXE_SUFFIX)))
        .filter(|file| file.is_file())
}

/// Some steps are long and give no progress. This asks the app for 10 more seconds for each page of the input.
fn ask_more_time(pages: usize) {
    send(&Reply::MoreTime(10 * pages as u64));
}

fn answer(request: Request) -> Result<Value> {
    Ok(match request {
        Request::Run { job, folder } => {
            let mut run = Run {
                job: &job,
                folder,
                names: Vec::new(),
                noticed: false,
            };
            run.all()?;
            json!(run.names)
        }
        Request::Locked { paths } => {
            // Locked, restricted (it opens without a password, but it has restrictions), and no copy.
            let state = |path: &String| {
                let pdf = PdfDocument::open(path)?;
                let locked = pdf.needs_password()?;
                let permissions = pdf.permissions();
                Ok::<_, mupdf::Error>((
                    locked,
                    !locked && !permissions.is_all(),
                    !locked && !permissions.contains(Permission::COPY),
                ))
            };
            json!(
                paths
                    .iter()
                    .map(|path| state(path).unwrap_or((false, false, false)))
                    .collect::<Vec<_>>()
            )
        }
        Request::PageCount { path, password } => {
            json!(open(&path, password.as_deref())?.0.page_count()?)
        }
        Request::Preview {
            path,
            page,
            password,
        } => {
            // MuPDF shows an image as a document with one page, with the orientation of the photo.
            let (image, pdf);
            let document: &Document = if tools::kind(Path::new(&path)) == Kind::Image {
                image = Document::open(&path).map_err(damaged)?;
                &image
            } else {
                pdf = open(&path, password.as_deref())?.0;
                &pdf
            };
            if !(1..=count(document)?).contains(&page) {
                return Err(ErrorCode::InvalidOption.into());
            }
            let page = document.load_page(page as i32 - 1)?;
            let mut png = Vec::new();
            draw(&page, 240.0 / page.bounds()?.width())?.write_to(&mut png, ImageFormat::PNG)?;
            json!(png)
        }
    })
}

impl From<mupdf::Error> for Failure {
    fn from(error: mupdf::Error) -> Self {
        // The text of an error can contain a path or a part of the document. The log gets only the class.
        let (code, class) = match &error {
            mupdf::Error::MuPdf(error) => match error.code {
                // A file operation or the memory. Examples: a full disk, a removed disk.
                2 => (ErrorCode::CannotWrite, "system".into()),
                3 => (ErrorCode::DamagedFile, "library".into()),
                4 => (ErrorCode::DamagedFile, "argument".into()),
                5 => (ErrorCode::DamagedFile, "limit".into()),
                6 => (ErrorCode::DamagedFile, "unsupported".into()),
                7 => (ErrorCode::DamagedFile, "format".into()),
                8 => (ErrorCode::DamagedFile, "syntax".into()),
                code => (ErrorCode::DamagedFile, format!("error {code}")),
            },
            mupdf::Error::Io(error) => (ErrorCode::CannotWrite, format!("{:?}", error.kind())),
            error => {
                let name = format!("{error:?}");
                let name = name.split('(').next().unwrap_or_default();
                (ErrorCode::DamagedFile, name.to_owned())
            }
        };
        Self::new(code, format!("MuPDF {class}"))
    }
}

/// The file exists, so each error is in its content.
fn damaged(error: mupdf::Error) -> Failure {
    Failure {
        code: ErrorCode::DamagedFile,
        ..error.into()
    }
}

/// The document, and true if it needed the password.
fn open(path: &str, password: Option<&str>) -> Result<(PdfDocument, bool)> {
    let mut pdf = PdfDocument::open(path).map_err(damaged)?;
    let locked = pdf.needs_password()?;
    if locked && !pdf.authenticate(password.ok_or(ErrorCode::PasswordRequired)?)? {
        return Err(ErrorCode::WrongPassword.into());
    }
    if count(&pdf)? == 0 {
        return Err(Failure::new(ErrorCode::DamagedFile, "no pages"));
    }
    Ok((pdf, locked))
}

/// Opens a document to change it. MuPDF repairs a file when it reads the first damaged object, and the repair
/// deletes all the changes. So this reads all the objects before the first change.
fn open_to_change(path: &str, password: Option<&str>) -> Result<(PdfDocument, bool)> {
    let (pdf, locked) = open(path, password)?;
    for number in 1..pdf.count_objects()? as i32 {
        let _ = pdf.new_indirect(number, 0)?.resolve();
    }
    if count(&pdf)? == 0 {
        return Err(Failure::new(ErrorCode::DamagedFile, "no pages"));
    }
    Ok((pdf, locked))
}

pub fn count(pdf: &Document) -> Result<usize> {
    Ok(pdf.page_count()?.max(0) as usize)
}

fn draw(page: &AnyPage, scale: f32) -> Result<Pixmap> {
    let size = page.bounds()?;
    let scale = scale.min((MAX_PIXELS / (size.width() * size.height())).sqrt());
    Ok(page.to_pixmap(
        &Matrix::new_scale(scale, scale),
        &Colorspace::device_rgb(),
        false,
        true,
    )?)
}

/// Examines the numbers of a page list. An empty list means all the pages.
fn groups(text: &str, count: usize) -> Result<Vec<Vec<Page>>> {
    if text.is_empty() {
        return Ok((1..=count)
            .map(|number| {
                vec![Page {
                    number,
                    rotation: 0,
                }]
            })
            .collect());
    }
    parse_pages(text)
        .filter(|groups| groups.iter().flatten().all(|page| page.number <= count))
        .ok_or(ErrorCode::InvalidOption.into())
}

/// merge, protect and restrict write a new encryption, so the owner password of the input does not stay.
/// An input with restrictions would keep them with an owner password that nobody knows: the user must
/// unlock it first (unlock removes the restrictions).
fn refuse_restrictions(pdf: &PdfDocument) -> Result<()> {
    if pdf.permissions().is_all() {
        Ok(())
    } else {
        Err(Failure::new(
            ErrorCode::Restricted,
            "restrictions of the input",
        ))
    }
}

/// An empty PDF with the passwords and the restrictions of the input, if it has them.
fn empty(pdf: &PdfDocument, path: &str, password: Option<&str>) -> Result<Option<Vec<u8>>> {
    if pdf.trailer()?.get_dict("Encrypt")?.is_none() {
        return Ok(None);
    }
    let mut pdf = open_to_change(path, password)?.0;
    let pages = pdf.new_object_from_str("<</Type/Pages/Kids[]/Count 0>>")?;
    let mut catalog = pdf.new_object_from_str("<</Type/Catalog>>")?;
    catalog.dict_put("Pages", pdf.add_object(&pages)?)?;
    pdf.catalog()?.write_object(&catalog)?;
    pdf.trailer()?.dict_delete("Info")?;
    let mut options = PdfWriteOptions::default();
    options
        .set_garbage_level(2)
        .set_encryption(Encryption::Keep);
    let mut empty = Vec::new();
    pdf.write_to_with_options(&mut empty, options)?;
    Ok(Some(empty))
}

/// Encrypts a PDF with a new key. MuPDF before 1.28.5 makes weak keys, so lopdf does it.
/// Without an owner password, the owner password is the password, or a random one if there are restrictions.
/// ponytail: this needs approximately 4 times the size of the file in memory. MuPDF 1.28.5 does not need it.
fn encrypt(
    plain: Vec<u8>,
    path: &str,
    password: &str,
    owner_password: Option<&str>,
    permissions: Permission,
) -> Result<()> {
    let failed = |_| Failure::new(ErrorCode::Internal, "encryption");
    // Strict: an object that lopdf cannot read is an error. If not, the new file does not have it.
    let options = LoadOptions {
        strict: true,
        ..Default::default()
    };
    let mut pdf = lopdf::Document::load_mem_with_options(&plain, options).map_err(failed)?;
    drop(plain);

    let (mut key, mut owner, mut id) = ([0; 32], [0; 16], [0; 16]);
    for random in [&mut key[..], &mut owner, &mut id] {
        getrandom::fill(random).map_err(|_| Failure::new(ErrorCode::Internal, "random"))?;
    }
    // Other PDF programs ask for the owner password to change the restrictions. If the user did not select it,
    // nobody knows it.
    let owner = format!("{:032x}", u128::from_ne_bytes(owner));
    let owner = owner_password.unwrap_or(if permissions.is_all() {
        password
    } else {
        &owner
    });
    let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
    let state = EncryptionState::try_from(EncryptionVersion::V5 {
        encrypt_metadata: true,
        crypt_filters: [(b"StdCF".to_vec(), filter)].into(),
        file_encryption_key: &key,
        stream_filter: b"StdCF".to_vec(),
        string_filter: b"StdCF".to_vec(),
        owner_password: owner,
        user_password: password,
        permissions: Permissions::from_bits_truncate(permissions.bits().into()),
    })
    .map_err(|_| Failure::new(ErrorCode::InvalidOption, "password"))?;
    pdf.encrypt(&state).map_err(failed)?;
    let id = lopdf::Object::string_literal(id);
    pdf.trailer.set("ID", vec![id.clone(), id]);
    pdf.save(path)?;
    Ok(())
}

fn set_outlines(pdf: &mut PdfDocument, outlines: &[Outline]) -> Result<()> {
    pdf.set_outlines(outlines)?;
    let first = pdf
        .catalog()?
        .get_dict("Outlines")?
        .map(|list| list.get_dict("First"));
    first
        .transpose()?
        .flatten()
        .map_or(Ok(()), |first| repair_web_links(pdf, first))
}

/// mupdf-rs writes the address of a web link as the name of a page.
fn repair_web_links(pdf: &PdfDocument, first: PdfObject) -> Result<()> {
    let mut next = Some(first);
    while let Some(mut item) = next {
        if let Some(address) = item
            .get_dict("Dest")?
            .filter(|dest| dest.is_string().unwrap_or(false))
        {
            let mut action = pdf.new_dict()?;
            action.dict_put("S", PdfObject::new_name("URI")?)?;
            action.dict_put("URI", address)?;
            item.dict_put("A", action)?;
            item.dict_delete("Dest")?;
        }
        if let Some(down) = item.get_dict("First")? {
            repair_web_links(pdf, down)?;
        }
        next = item.get_dict("Next")?;
    }
    Ok(())
}

/// Writes one page for each image. MuPDF obeys the orientation in the data of a photo.
fn write_images(
    images: &[String],
    target: &str,
    a4: bool,
    margin: f32,
    step: impl Fn(usize),
) -> Result<()> {
    let mut writer = DocumentWriter::new(target, "pdf", "compress")?;
    for (index, path) in images.iter().enumerate() {
        step(index);
        let image = Document::open(path).map_err(damaged)?;
        for page in image.pages()? {
            let page = page?;
            let size = page.bounds()?;
            let (mut width, mut height) =
                (size.width() + 2.0 * margin, size.height() + 2.0 * margin);
            if a4 {
                (width, height) = if size.width() > size.height() {
                    (A4.1, A4.0)
                } else {
                    A4
                };
            }
            let scale = ((width - 2.0 * margin) / size.width())
                .min((height - 2.0 * margin) / size.height());
            let (x, y) = (
                (width - size.width() * scale) / 2.0,
                (height - size.height() * scale) / 2.0,
            );
            let out = writer.begin_page(Rect::new(0.0, 0.0, width, height))?;
            page.run(&out, &Matrix::new(scale, 0.0, 0.0, scale, x, y))?;
            out.end()?;
        }
    }
    Ok(writer.close()?)
}

/// Saves the images that a page draws. It keeps only one image in memory.
#[derive(Default)]
struct Album {
    /// The files get the names "0", "1"...
    folder: PathBuf,
    /// A logo is on each page. One copy is sufficient.
    known: HashSet<[u8; 16]>,
    error: Option<mupdf::Error>,
}

struct Photos(Rc<RefCell<Album>>);

impl NativeDevice for Photos {
    fn fill_image(&mut self, image: &Image, _: Matrix, _: f32, color: ColorParams) {
        let mut album = self.0.borrow_mut();
        let (width, height) = (image.width(), image.height());
        // Very small images are lines and colors, not photos.
        if width.min(height) < 16
            || width as f32 * height as f32 > MAX_PIXELS
            || album.error.is_some()
        {
            return;
        }
        // An image that MuPDF cannot read does not stop the others.
        let Ok(photo) = draw_photo(image, color) else {
            return;
        };
        let path = album.folder.join(album.known.len().to_string());
        if photo
            .digest()
            .is_ok_and(|digest| album.known.insert(*digest.as_bytes()))
        {
            album.error = photo.save_as_jpeg(&path.to_string_lossy(), 90).err();
        }
    }
}

fn draw_photo(image: &Image, color: ColorParams) -> std::result::Result<Pixmap, mupdf::Error> {
    let (width, height) = (image.width() as i32, image.height() as i32);
    let mut photo = Pixmap::new_with_w_h(&Colorspace::device_rgb(), width, height, false)?;
    photo.clear_with(255)?;
    let size = Matrix::new_scale(width as f32, height as f32);
    Device::from_pixmap(&photo)?.fill_image(image, &size, 1.0, color)?;
    Ok(photo)
}

/// The type of a Python exception, without its message. The message can contain text of the document.
fn exception(errors: &str) -> String {
    let last = errors
        .rsplit("Traceback (most recent call last):")
        .next()
        .unwrap_or_default();
    let line = last
        .lines()
        .find(|line| !line.is_empty() && !line.starts_with(' '))
        .unwrap_or_default();
    let name = line
        .split(':')
        .next()
        .unwrap_or_default()
        .rsplit('.')
        .next()
        .unwrap_or_default();
    let valid = name.len() < 60
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    if valid { name.into() } else { String::new() }
}

struct Run<'a> {
    job: &'a Job,
    folder: PathBuf,
    names: Vec<String>,
    /// The job sent its notice (one time for each job).
    noticed: bool,
}

impl Run<'_> {
    /// The path for a new file.
    fn create(&mut self, input: &str, part: Option<usize>, extension: &str) -> Result<String> {
        let path = self.folder.join(self.names.len().to_string());
        let stem = Path::new(input)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        let suffix = tools::find(&self.job.tool).map_or("", |tool| tool.suffix);
        let part = part.map(|part| format!("-{part}")).unwrap_or_default();
        self.names
            .push(format!("{stem}-{suffix}{part}.{extension}"));
        path.into_os_string()
            .into_string()
            .map_err(|_| ErrorCode::CannotWrite.into())
    }

    /// `part` goes from 0 to 1 in each input.
    fn step(&self, input: usize, part: f32) {
        self.progress(input, part, None);
    }

    fn progress(&self, input: usize, part: f32, notice: Option<Notice>) {
        let done = ((input as f32 + part) * 100.0) as usize;
        send(&Reply::Progress(Progress {
            done,
            total: self.job.inputs.len() * 100,
            notice,
        }));
    }

    /// Saves the PDF and opens it again to examine it. Keep: the passwords and the restrictions of the input stay.
    /// A new encryption gets `permissions` and `owner`.
    /// ponytail: MuPDF does not decrypt a stream with the Identity crypt filter, and encrypts it again at each
    /// save, so the tools other than clean can damage such a stream (known before; clean refuses these files).
    fn save(
        &self,
        pdf: &PdfDocument,
        path: &str,
        encryption: Encryption,
        password: Option<&str>,
        (permissions, owner): (Permission, Option<&str>),
    ) -> Result<()> {
        let mut options = PdfWriteOptions::default();
        // Level 2 removes the objects that the file does not use. Higher levels are very slow in large files.
        options.set_garbage_level(2).set_compress(true);
        options.set_compress_images(true).set_compress_fonts(true);
        let pages = count(pdf)?;
        if encryption == Encryption::Aes256 {
            let mut plain = Vec::new();
            options.set_encryption(Encryption::None);
            pdf.write_to_with_options(&mut plain, options)?;
            // lopdf needs approximately 4 times this size of memory.
            if plain.len() > 500_000_000 {
                return Err(ErrorCode::FileTooLarge.into());
            }
            encrypt(
                plain,
                path,
                password.unwrap_or_default(),
                owner,
                permissions,
            )?;
        } else {
            options.set_encryption(encryption);
            pdf.save_with_options(path, options)?;
        }
        // MuPDF and lopdf do not write the characters of some passwords in the same way.
        let different = || Failure::new(ErrorCode::InvalidOption, "password");
        let (mut result, locked) = open(path, password).map_err(|error| match error.code {
            ErrorCode::WrongPassword => different(),
            _ => error,
        })?;
        if count(&result)? != pages || locked != password.is_some() {
            return Err(Failure::new(ErrorCode::Internal, "check of the result"));
        }
        if let Some(owner) = owner
            && !result.authenticate(owner)?
        {
            return Err(different());
        }
        Ok(())
    }

    fn all(&mut self) -> Result<()> {
        let job = self.job;
        match job.tool.as_str() {
            "merge" => self.merge()?,
            "image_to_pdf" => {
                ask_more_time(job.inputs.len());
                let target = self.create(&job.inputs[0], None, "pdf")?;
                let margin = match job.option("margin") {
                    "small" => 20.0,
                    "large" => 40.0,
                    _ => 0.0,
                };
                let step = |index| self.step(index, 0.0);
                write_images(
                    &job.inputs,
                    &target,
                    job.option("size") == "a4",
                    margin,
                    step,
                )?;
                open(&target, None)?;
            }
            _ => {
                for (index, input) in job.inputs.iter().enumerate() {
                    self.step(index, 0.0);
                    self.one(index, input)?;
                }
            }
        }
        // Example: "only the photos" of a PDF without photos.
        if self.names.is_empty() {
            Err(Failure::new(ErrorCode::UnsupportedFile, "no images"))
        } else {
            Ok(())
        }
    }

    fn merge(&mut self) -> Result<()> {
        let mut result = PdfDocument::new();
        let mut protected = false;
        let mut outlines = Vec::new();
        let images = self.folder.join("image").to_string_lossy().into_owned();
        for (index, input) in self.job.inputs.iter().enumerate() {
            self.step(index, 0.0);
            let (pdf, locked) = if tools::kind(Path::new(input)) == Kind::Image {
                write_images(std::slice::from_ref(input), &images, true, 0.0, |_| {})?;
                open_to_change(&images, None)?
            } else {
                open_to_change(input, self.job.password.as_deref())?
            };
            protected |= locked;
            refuse_restrictions(&pdf)?;
            let pages = groups("", count(&pdf)?)?.concat();
            let mut source = Source::new(pdf)?;
            outlines.extend(source.copy(&mut result, &pages)?);
            source.copy_files(&result)?;
        }
        ask_more_time(count(&result)?);
        set_outlines(&mut result, &outlines)?;
        let target = self.create(&self.job.inputs[0], None, "pdf")?;
        let password = self.job.password.as_deref().filter(|_| protected);
        let encryption = if protected {
            Encryption::Aes256
        } else {
            Encryption::None
        };
        self.save(
            &result,
            &target,
            encryption,
            password,
            (Permission::all(), None),
        )
    }

    fn one(&mut self, index: usize, input: &str) -> Result<()> {
        let job = self.job;
        if tools::kind(Path::new(input)) == Kind::Image && job.tool == "clean" {
            return self.clean_image(input);
        }
        if tools::kind(Path::new(input)) == Kind::Document {
            // There are no pages before the conversion. 100 KB of an Office file are as slow as a page, or faster.
            ask_more_time(fs::metadata(input)?.len() as usize / 100_000);
            return self.markdown(input);
        }
        let need = tools::find(&job.tool).and_then(|tool| tool.locked);
        let (mut pdf, locked) =
            open_to_change(input, job.password.as_deref()).map_err(|error| match error.code {
                ErrorCode::PasswordRequired if need == Some(false) => {
                    ErrorCode::UnsupportedFile.into()
                }
                _ => error,
            })?;
        if job.tool == "clean" {
            // The rewrite of a large file gives no progress.
            ask_more_time(count(&pdf)?);
            pdf = self.rewrite_content(&mut pdf, job.password.as_deref().filter(|_| locked))?;
        }
        if job.tool == "unlock" && !locked {
            // A file with restrictions that opens without a password: unlock needs no password (a decision of
            // the user), and it ignores a password of the job. The result has no encryption.
            if pdf.permissions().is_all() {
                return Err(ErrorCode::UnsupportedFile.into());
            }
        } else if need.is_some_and(|need| need != locked) {
            return Err(ErrorCode::UnsupportedFile.into());
        }
        let total = count(&pdf)?;
        ask_more_time(total);
        let mut encryption = Encryption::Keep;
        let mut password = job.password.as_deref().filter(|_| locked);
        let mut owner = None;
        let mut permissions = pdf.permissions();
        let pages = job.option("pages");

        match job.tool.as_str() {
            "split" | "remove" | "extract" | "organize" => {
                let mut parts = groups(pages, total)?;
                match job.tool.as_str() {
                    "split" if job.option("mode") == "each" => {
                        parts = parts.concat().into_iter().map(|page| vec![page]).collect();
                    }
                    "split" => {}
                    "remove" => {
                        let removed: HashSet<_> =
                            parts.iter().flatten().map(|page| page.number).collect();
                        parts = vec![groups("", total)?.concat()];
                        parts[0].retain(|page| !removed.contains(&page.number));
                    }
                    _ => parts = vec![parts.concat()],
                }
                if parts[0].is_empty() {
                    return Err(ErrorCode::InvalidOption.into());
                }
                let empty = empty(&pdf, input, job.password.as_deref())?;
                let mut source = Source::new(pdf)?;
                for (part, pages) in parts.iter().enumerate() {
                    self.step(index, part as f32 / parts.len() as f32);
                    let mut pdf = match &empty {
                        Some(empty) => PdfDocument::from_copied_bytes(empty)?,
                        None => PdfDocument::new(),
                    };
                    if pdf.needs_password()? {
                        pdf.authenticate(password.unwrap_or_default())?;
                    }
                    let outlines = source.copy(&mut pdf, pages)?;
                    source.copy_colors(&pdf)?;
                    let numbers: HashSet<_> = pages.iter().map(|page| page.number).collect();
                    if numbers.len() == total {
                        source.copy_details(&pdf)?;
                    }
                    if count(&pdf)? != pages.len() {
                        return Err(Failure::new(ErrorCode::Internal, "number of pages"));
                    }
                    set_outlines(&mut pdf, &outlines)?;
                    let number = (job.tool == "split").then_some(part + 1);
                    let target = self.create(input, number, "pdf")?;
                    let permissions = (pdf.permissions(), None);
                    self.save(&pdf, &target, encryption, password, permissions)?;
                }
                return Ok(());
            }
            "pdf_to_image" => {
                // Also a locked file, which inspect cannot examine. After unlock, the file has all permissions.
                if !permissions.contains(Permission::COPY) && !self.noticed {
                    self.noticed = true;
                    self.progress(index, 0.0, Some(Notice::NoCopy));
                }
                return self.images(index, input, &pdf);
            }
            "to_markdown" => return self.markdown(input),
            "rotate" => {
                let angle: i32 = job
                    .option("angle")
                    .parse()
                    .map_err(|_| ErrorCode::InvalidOption)?;
                for page in groups(pages, total)?.concat() {
                    let mut target = pdf.load_pdf_page(page.number as i32 - 1)?;
                    let rotation = target.rotation()? + angle + page.rotation;
                    target.set_rotation(rotation.rem_euclid(360))?;
                }
            }
            "compress" => {
                let (dpi, quality) = match job.option("level") {
                    "low" => (200, 85),
                    "high" => (100, 50),
                    _ => (150, 75),
                };
                pdf.rewrite_images(dpi + dpi / 5, dpi, quality)?;
            }
            "protect" => {
                refuse_restrictions(&pdf)?;
                (encryption, password) = (Encryption::Aes256, Some(job.option("new_password")))
            }
            "restrict" => {
                refuse_restrictions(&pdf)?;
                let yes = |id| job.option(id) == "yes";
                permissions = Permission::ACCESSIBILITY;
                for (id, allows) in [
                    ("print", Permission::PRINT | Permission::PRINT_HQ),
                    ("copy", Permission::COPY),
                    (
                        "edit",
                        Permission::MODIFY
                            | Permission::ANNOTATE
                            | Permission::FORM
                            | Permission::ASSEMBLE,
                    ),
                ] {
                    if yes(id) {
                        permissions |= allows;
                    }
                }
                (encryption, owner) = (Encryption::Aes256, Some(job.option("owner_password")));
            }
            "unlock" => (encryption, password) = (Encryption::None, None),
            "clean" => {
                let encrypted = pdf.trailer()?.get_dict("Encrypt")?.is_some();
                clean::pdf(&mut pdf, encrypted)?;
            }
            _ => {} // repair: MuPDF repairs the file when it opens it.
        }
        let target = self.create(input, None, "pdf")?;
        self.save(&pdf, &target, encryption, password, (permissions, owner))?;
        if job.tool == "clean" {
            // MuPDF read the rewritten file lazily until the save. ponytail: a failed delete is not logged;
            // the job folder goes at the end of the job.
            drop(pdf);
            for name in ["content.pdf", "streams.pdf"] {
                let _ = fs::remove_file(self.folder.join(name));
            }
            // The last check reads the file that the user gets, without the roles of the streams.
            let checked = (|| {
                let (result, _) = open(&target, password)?;
                ask_more_time(count(&result)?);
                let decode = clean::streams_to_check(&result)?;
                drop(result);
                inline::check_decoded(&target, password, &decode)
            })();
            if let Err(failure) = checked {
                let _ = fs::remove_file(&target);
                return Err(failure);
            }
        }
        if job.tool == "compress" && fs::metadata(&target)?.len() >= fs::metadata(input)?.len() {
            // fs::copy also copies the permissions.
            io::copy(&mut fs::File::open(input)?, &mut fs::File::create(&target)?)?;
        }
        Ok(())
    }

    /// MuPDF writes all the content streams again, with new data for each inline image: first the pages with
    /// their comments and fields, then each other stream that has a content role or no known role.
    /// The encryption and the restrictions must stay, also of a file without a password.
    fn rewrite_content(
        &self,
        pdf: &mut PdfDocument,
        password: Option<&str>,
    ) -> Result<PdfDocument> {
        let path = |name: &str| self.folder.join(name).to_string_lossy().into_owned();
        let (pages, streams) = (path("content.pdf"), path("streams.pdf"));
        let encryption = |pdf: &PdfDocument| -> Result<(bool, u32)> {
            Ok((
                pdf.trailer()?.get_dict("Encrypt")?.is_some(),
                pdf.permissions().bits(),
            ))
        };
        let before = encryption(pdf)?;
        if clean::has_crypt_filter(pdf)? {
            return Err(Failure::new(
                ErrorCode::UnsupportedFile,
                "content (crypt filter)",
            ));
        }
        // The callback of MuPDF names each inline image "<inline>". An XObject with this name would look the same.
        if clean::has_inline_name(pdf)? {
            return Err(Failure::new(
                ErrorCode::UnsupportedFile,
                "inline image name",
            ));
        }
        // The first pass reads a copy of the document that open_to_change loaded fully, not the input:
        // a repair during the first pass could drop its own work (pdf_forget_xref in pdf-repair.c).
        // An appearance without /Resources gets the resources that a viewer uses for it, so the filter keeps
        // its fonts and images. A stream that places with different resources share gets one copy for each.
        // The input file does not change: this is the loaded copy.
        clean::give_resources(pdf)?;
        let loaded = path("loaded.pdf");
        let mut options = PdfWriteOptions::default();
        options.set_encryption(Encryption::Keep);
        pdf.save_with_options(&loaded, options)?;
        let budget = inline_budget();
        let budget = inline::rewrite(&loaded, password, &pages, budget)?;
        let _ = fs::remove_file(&loaded);
        let mut result = open_to_change(&pages, password)?.0;
        // The second pass always runs: a file with pages has content streams. It writes all of them again,
        // also those of the first pass. A page content and a Type 3 letter get the resources of their owner,
        // so the filter keeps their images and graphics states. Readers use the resources of the owner.
        let others = clean::content_streams(&result)?;
        for (number, resources) in &others.letters {
            let mut letter = result.new_indirect(*number, 0)?;
            if letter.get_dict("Resources")?.is_none() {
                letter.dict_put("Resources", resources.clone())?;
            }
        }
        let source = path("letters.pdf");
        let mut options = PdfWriteOptions::default();
        options.set_encryption(Encryption::Keep);
        result.save_with_options(&source, options)?;
        inline::rewrite_streams(&source, password, &others.streams, &streams, budget)?;
        // MuPDF reads a file lazily: the old document goes before its file.
        result = open_to_change(&streams, password)?.0;
        // ponytail: a failed delete is not logged; the job folder goes at the end of the job.
        let _ = fs::remove_file(&pages);
        let _ = fs::remove_file(&source);
        if encryption(&result)? != before {
            return Err(Failure::new(ErrorCode::Internal, "content (encryption)"));
        }
        Ok(result)
    }

    /// Only clean accepts images. A new encoding is not necessary: the pixels stay the same.
    fn clean_image(&mut self, input: &str) -> Result<()> {
        // The worker keeps the image and its copy in memory.
        if fs::metadata(input)?.len() > 200 << 20 {
            return Err(ErrorCode::FileTooLarge.into());
        }
        let data = fs::read(input)?;
        let (clean, extension) = if data.starts_with(b"\xFF\xD8") {
            (clean::jpeg(&data), "jpg")
        } else if data.starts_with(b"\x89PNG") {
            (clean::png(&data), "png")
        } else {
            // GIF, TIFF and BMP: not yet.
            return Err(Failure::new(ErrorCode::UnsupportedFile, "image type"));
        };
        drop(data);
        let clean = clean.ok_or_else(|| Failure::new(ErrorCode::DamagedFile, "image structure"))?;
        let target = self.create(input, None, extension)?;
        fs::write(&target, clean)?;
        // MuPDF must decode all the pixels of the result. If not, the cleaned file is damaged.
        let image = Image::from_file(&target).map_err(damaged)?;
        if image.width() as f32 * image.height() as f32 > MAX_PIXELS {
            return Err(ErrorCode::FileTooLarge.into());
        }
        image.to_pixmap().map_err(damaged)?;
        Ok(())
    }

    /// `input` is the absolute path of a file that validate() examined. markitdown also accepts URLs.
    fn markdown(&mut self, input: &str) -> Result<()> {
        let target = self.create(input, None, "md")?;
        let mut command = Command::new(markitdown().ok_or(ErrorCode::MissingProgram)?);
        command
            .arg(input)
            .stdin(Stdio::null())
            .stdout(fs::File::create(&target)?)
            .stderr(Stdio::piped());
        command.env_clear().env("PYTHONUTF8", "1");
        // Python on Windows does not start without it.
        command.envs(env::var_os("SystemRoot").map(|value| ("SystemRoot", value)));
        let mut program = PROGRAM.lock().unwrap();
        let mut errors = program
            .insert(command.spawn().map_err(|error| {
                Failure::new(ErrorCode::MissingProgram, format!("{:?}", error.kind()))
            })?)
            .stderr
            .take();
        drop(program);
        let mut text = Vec::new();
        errors
            .as_mut()
            .map(|errors| errors.read_to_end(&mut text))
            .transpose()?;
        let program = PROGRAM.lock().unwrap().take();
        let status = program
            .ok_or(ErrorCode::Cancelled)?
            .wait_with_output()?
            .status;
        if status.success() {
            return Ok(());
        }
        let exception = exception(&String::from_utf8_lossy(&text));
        let code = match exception.as_str() {
            "MissingDependencyException" => ErrorCode::MissingProgram,
            "UnsupportedFormatException" => ErrorCode::UnsupportedFile,
            _ => ErrorCode::DamagedFile,
        };
        Err(Failure::new(
            code,
            format!("markitdown {status} {exception}"),
        ))
    }

    fn images(&mut self, index: usize, input: &str, pdf: &PdfDocument) -> Result<()> {
        let dpi: f32 = self
            .job
            .option("dpi")
            .parse()
            .map_err(|_| ErrorCode::InvalidOption)?;
        let total = count(pdf)?;
        let photos = self.job.option("mode") == "images";
        // Each input starts with an empty album, but the numbers of its files continue.
        let album = Rc::new(RefCell::new(Album {
            folder: self.folder.join("album"),
            ..Album::default()
        }));
        if photos {
            fs::create_dir(&album.borrow().folder)?;
        }
        for (done, page) in pdf.pages()?.enumerate() {
            self.step(index, done as f32 / total as f32);
            let page = page?;
            if photos {
                page.run(
                    &Device::from_native(Photos(Rc::clone(&album)))?,
                    &Matrix::IDENTITY,
                )?;
                if let Some(error) = album.borrow_mut().error.take() {
                    return Err(error.into());
                }
            } else {
                let mut photo = draw(&page, dpi / 72.0)?;
                photo.set_resolution(dpi as i32, dpi as i32);
                photo.save_as_jpeg(&self.create(input, Some(done + 1), "jpg")?, 90)?;
            }
        }
        if photos {
            let album = album.borrow();
            for number in 0..album.known.len() {
                fs::rename(
                    album.folder.join(number.to_string()),
                    self.create(input, Some(number + 1), "jpg")?,
                )?;
            }
            fs::remove_dir(&album.folder)?;
        }
        Ok(())
    }
}
