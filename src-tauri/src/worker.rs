//! The worker process: it reads one request from stdin, does the work with MuPDF and exits.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    rc::Rc,
    sync::Mutex,
    thread,
    time::Duration,
};

use mupdf::{
    ColorParams, Colorspace, Device, Document, DocumentWriter, Image, ImageFormat, Matrix, Outline,
    Page as AnyPage, Pixmap, Rect,
    device::NativeDevice,
    pdf::{Encryption, PdfDocument, PdfObject, PdfWriteOptions},
};
use serde_json::{Value, json};

use crate::{
    clean::clean,
    jobs::{Reply, Request},
    tools::{self, ErrorCode, Failure, Job, Kind, Page, Progress, parse_pages},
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
            };
            run.all()?;
            json!(run.names)
        }
        Request::Locked { paths } => {
            let locked =
                |path: &String| PdfDocument::open(path).and_then(|pdf| pdf.needs_password());
            json!(
                paths
                    .iter()
                    .map(|path| locked(path).unwrap_or(false))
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
            let (pdf, _) = open(&path, password.as_deref())?;
            if !(1..=count(&pdf)?).contains(&page) {
                return Err(ErrorCode::InvalidOption.into());
            }
            let page = pdf.load_page(page as i32 - 1)?;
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

fn count(pdf: &Document) -> Result<usize> {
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

/// Writes the values that the page gets from its parents into the page. Then the page can move.
fn flatten(page: &mut PdfObject) -> Result<()> {
    for key in ["Resources", "MediaBox", "CropBox", "Rotate"] {
        if let Some(value) = page.get_dict_inheritable(key)? {
            page.dict_put(key, value)?;
        }
    }
    Ok(())
}

/// Keeps only these pages, in this sequence. The form fields and the links of these pages stay.
fn select(pdf: &mut PdfDocument, pages: &[Page]) -> Result<()> {
    let total = count(pdf)?;
    let outlines = pdf.outlines()?;
    let mut all = (0..total as i32)
        .map(|page| pdf.find_page(page))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut moved = HashMap::new();
    let mut kept = HashSet::new();
    let mut angles = Vec::new();
    for page in &mut all {
        flatten(page)?;
        angles.push(
            page.get_dict("Rotate")?
                .map_or(Ok(0), |angle| angle.as_int())?,
        );
    }
    let mut result = Vec::new();
    for (position, page) in pages.iter().enumerate() {
        let index = page.number - 1;
        let mut object = all[index].clone();
        if moved.contains_key(&(index as u32)) {
            object = pdf.add_object(&object.copy_dict()?)?; // the same page a second time
        }
        moved.entry(index as u32).or_insert(position as u32);
        let angle = (angles[index] + page.rotation).rem_euclid(360);
        object.dict_put("Rotate", PdfObject::new_int(angle)?)?;
        pdf.insert_page((total + position) as i32, &object)?;
        result.push(object);
        kept.insert(all[index].as_indirect()?);
        kept.extend(notes(&all[index])?);
    }
    pdf.delete_pages(0..total)?;
    // The labels belong to positions, not to pages.
    pdf.catalog()?.dict_delete("PageLabels")?;
    if moved.len() == total {
        return Ok(());
    }

    // Links, fields and tags can still refer to the removed pages. Delete the objects, not only the pages.
    for page in &all {
        for number in notes(page)?.into_iter().chain([page.as_indirect()?]) {
            if !kept.contains(&number) {
                pdf.delete_object(number)?;
            }
        }
    }
    if let Some(mut form) = pdf.catalog()?.get_dict("AcroForm")? {
        form.dict_delete("XFA")?;
        if let Some(mut fields) = form.get_dict("Fields")? {
            remove_empty(pdf, &mut fields)?;
        }
    }
    set_outlines(pdf, &move_outlines(outlines, &moved))?;
    let mut removed = HashSet::new();
    for page in &all {
        removed.insert(page.as_indirect()?);
    }
    removed.retain(|page| !kept.contains(page));
    clean(pdf, &result, &removed)
}

/// The object numbers of the links, comments and fields of a page.
fn notes(page: &PdfObject) -> Result<Vec<i32>> {
    let Some(notes) = page.get_dict("Annots")? else {
        return Ok(Vec::new());
    };
    let mut numbers = Vec::new();
    for index in 0..notes.len()? {
        if let Some(note) = notes
            .get_array(index as i32)?
            .filter(|note| note.is_indirect().unwrap_or(false))
        {
            numbers.push(note.as_indirect()?);
        }
    }
    Ok(numbers)
}

/// Removes the form fields that are on no page. Their values must not stay in the file.
fn remove_empty(pdf: &mut PdfDocument, fields: &mut PdfObject) -> Result<()> {
    for index in (0..fields.len()? as i32).rev() {
        let field = fields
            .get_array(index)?
            .filter(|field| field.is_dict().unwrap_or(false));
        // A field can have a removed page and not be in the list of that page.
        let mut empty = match &field {
            Some(field) => field
                .get_dict("P")?
                .is_some_and(|page| !page.is_dict().unwrap_or(false)),
            None => true,
        };
        if let Some(field) = field
            && let Some(mut kids) = field.get_dict("Kids")?
        {
            remove_empty(pdf, &mut kids)?;
            empty |= kids.len()? == 0;
            if empty && field.is_indirect()? {
                pdf.delete_object(field.as_indirect()?)?;
            }
        }
        if empty {
            fields.array_delete(index)?;
        }
    }
    Ok(())
}

/// Copies all the pages of `source` to the end of `target`, with their links and fields. Returns the bookmarks.
fn append(target: &mut PdfDocument, source: &mut PdfDocument) -> Result<Vec<Outline>> {
    let (first, total) = (count(target)? as u32, count(source)? as u32);
    let outlines = move_outlines(
        source.outlines()?,
        &(0..total).map(|page| (page, first + page)).collect(),
    );
    let mut map = target.new_graft_map()?;

    // Links connect pages, and the recursion of MuPDF has a limit. So copy the pages first, then the links.
    let mut pages = Vec::new();
    for index in 0..total {
        let mut page = source.find_page(index as i32)?;
        flatten(&mut page)?;
        pages.push((page.clone(), page.get_dict("Annots")?));
    }
    for (page, _) in &mut pages {
        for key in ["Parent", "Annots", "B", "StructParents"] {
            page.dict_delete(key)?;
        }
    }
    let mut copies = Vec::new();
    for (index, (page, notes)) in pages.into_iter().enumerate() {
        let copy = map.graft_object(&page)?;
        target.insert_page(first as i32 + index as i32, &copy)?;
        copies.push((copy, notes));
    }
    let catalog = source.catalog()?;
    let names = [
        Some(source.load_name_tree(PdfObject::new_name("Dests")?)?),
        catalog.get_dict("Dests")?,
    ];
    for (mut copy, notes) in copies {
        let Some(notes) = notes else { continue };
        for index in 0..notes.len()? {
            if let Some(mut note) = notes
                .get_array(index as i32)?
                .filter(|note| note.is_dict().unwrap_or(false))
            {
                resolve_name(&mut note, "Dest", &names)?;
                if let Some(mut action) = note.get_dict("A")? {
                    resolve_name(&mut action, "D", &names)?;
                }
            }
        }
        copy.dict_put("Annots", map.graft_object(&notes)?)?;
    }
    if let Some(layers) = catalog.get_dict("OCProperties")? {
        append_layers(target, &map.graft_object(&layers)?)?;
    }
    if let Some(form) = catalog.get_dict("AcroForm")? {
        let form = map.graft_object(&form.copy_dict().and_then(|mut form| {
            form.dict_delete("XFA")?; // a second copy of the form, for the old Adobe programs
            Ok(form)
        })?)?;
        append_form(target, form)?;
    }
    Ok(outlines)
}

/// A link can use a name from a list of the document. The new file does not have this list.
fn resolve_name(link: &mut PdfObject, key: &str, names: &[Option<PdfObject>]) -> Result<()> {
    let Some(value) = link.get_dict(key)? else {
        return Ok(());
    };
    let name = if value.is_name()? {
        String::from_utf8_lossy(&value.as_name()?).into_owned()
    } else if value.is_string()? {
        value.as_string_lossy()?
    } else {
        return Ok(());
    };
    for names in names
        .iter()
        .flatten()
        .filter(|names| names.is_dict().unwrap_or(false))
    {
        if let Some(found) = names.get_dict(name.as_str())? {
            let page = if found.is_dict()? {
                found.get_dict("D")?
            } else {
                Some(found)
            };
            return page.map_or(Ok(()), |page| Ok(link.dict_put(key, page)?));
        }
    }
    Ok(())
}

/// Adds the layers of one file. A layer that is hidden in the input must stay hidden.
fn append_layers(target: &mut PdfDocument, new: &PdfObject) -> Result<()> {
    let mut catalog = target.catalog()?;
    if catalog.get_dict("OCProperties")?.is_none() {
        let mut layers = target.new_dict()?;
        layers.dict_put("OCGs", target.new_array()?)?;
        layers.dict_put("D", target.new_dict()?)?;
        catalog.dict_put("OCProperties", layers)?;
    }
    let mut layers = catalog
        .get_dict("OCProperties")?
        .ok_or(ErrorCode::Internal)?;
    let mut config = layers.get_dict("D")?.ok_or(ErrorCode::Internal)?;
    extend(target, &mut layers, "OCGs", new)?;
    let Some(new_config) = new.get_dict("D")? else {
        return Ok(());
    };
    for key in ["OFF", "Order", "AS", "RBGroups", "Locked"] {
        extend(target, &mut config, key, &new_config)?;
    }
    if new_config.get_dict("Intent")?.is_some() {
        config.dict_put("Intent", PdfObject::new_name("All")?)?;
    }
    // All the layers of this file are hidden, but not the layers in the list "ON".
    let base = new_config
        .get_dict("BaseState")?
        .map(|base| base.as_name())
        .transpose()?;
    if base.as_deref() == Some(b"OFF") {
        let numbers = |list: Option<PdfObject>| -> Result<Vec<(i32, PdfObject)>> {
            let mut numbers = Vec::new();
            for item in list.iter().flat_map(|list| list.array_iter()).flatten() {
                let item = item?;
                numbers.push((item.as_indirect()?, item));
            }
            Ok(numbers)
        };
        let visible = numbers(new_config.get_dict("ON")?)?;
        let mut hidden = target.new_array()?;
        for (number, layer) in numbers(new.get_dict("OCGs")?)? {
            if visible.iter().all(|(other, _)| *other != number) {
                hidden.array_push(layer)?;
            }
        }
        let mut list = target.new_dict()?;
        list.dict_put("OFF", hidden)?;
        extend(target, &mut config, "OFF", &list)?;
    }
    Ok(())
}

/// Adds the items of the list `key` in `new` to the same list in `old`.
fn extend(target: &PdfDocument, old: &mut PdfObject, key: &str, new: &PdfObject) -> Result<()> {
    let Some(items) = new.get_dict(key)? else {
        return Ok(());
    };
    if old.get_dict(key)?.is_none() {
        old.dict_put(key, target.new_array()?)?;
    }
    let mut list = old.get_dict(key)?.ok_or(ErrorCode::Internal)?;
    for item in items.array_iter()? {
        list.array_push(item?)?;
    }
    Ok(())
}

/// Adds the fields of one file to the form of the new file.
fn append_form(target: &mut PdfDocument, mut form: PdfObject) -> Result<()> {
    let mut catalog = target.catalog()?;
    let Some(fields) = form.get_dict("Fields")? else {
        return Ok(());
    };
    for index in 0..fields.len()? {
        let Some(mut field) = fields.get_array(index as i32)? else {
            continue;
        };
        for key in ["DA", "Q"] {
            if let (None, Some(value)) = (field.get_dict(key)?, form.get_dict(key)?) {
                field.dict_put(key, value)?;
            }
        }
    }
    let Some(mut all) = catalog.get_dict("AcroForm")? else {
        form.dict_delete("SigFlags")?; // a signature is not valid in a different file
        return Ok(catalog.dict_put("AcroForm", form)?);
    };
    // Fields with the same name share their value. A parent with a new name keeps them separate.
    let mut everything = all.get_dict("Fields")?.ok_or(ErrorCode::Internal)?;
    let mut parent = target.new_dict()?;
    parent.dict_put(
        "T",
        PdfObject::new_string(&format!("file{}", count(target)?))?,
    )?;
    parent.dict_put("Kids", fields.clone())?;
    let parent = target.add_object(&parent)?;
    for index in 0..fields.len()? {
        if let Some(mut field) = fields.get_array(index as i32)? {
            field.dict_put("Parent", parent.clone())?;
        }
    }
    everything.array_push(parent)?;
    if let Some(value) = form.get_dict("NeedAppearances")? {
        all.dict_put("NeedAppearances", value)?;
    }
    extend(target, &mut all, "CO", &form)?;
    match (all.get_dict("DR")?, form.get_dict("DR")?) {
        (None, Some(fonts)) => all.dict_put("DR", fonts)?,
        (Some(mut old), Some(new)) => add_missing(&mut old, &new, true)?,
        _ => {}
    }
    Ok(())
}

/// Adds the fonts and the other resources that the form does not have.
fn add_missing(old: &mut PdfObject, new: &PdfObject, groups: bool) -> Result<()> {
    for entry in new.dict_iter()? {
        let (key, value) = entry?;
        match old.get_dict(key.clone())? {
            None => old.dict_put(key, value)?,
            Some(mut group) if groups && group.is_dict()? && value.is_dict()? => {
                add_missing(&mut group, &value, false)?
            }
            _ => {}
        }
    }
    Ok(())
}

/// Keeps the bookmarks of the pages in `moved`, the web links, and the groups that are not empty.
fn move_outlines(outlines: Vec<Outline>, moved: &HashMap<u32, u32>) -> Vec<Outline> {
    let mut kept = Vec::new();
    for mut outline in outlines {
        let down = move_outlines(outline.down, moved);
        let keep = match &mut outline.dest {
            Some(dest) => {
                let page = moved.get(&dest.loc.page_number);
                page.inspect(|page| dest.loc.page_number = **page).is_some()
            }
            None => {
                !down.is_empty()
                    || outline
                        .uri
                        .as_ref()
                        .is_some_and(|uri| !uri.starts_with('#'))
            }
        };
        if keep {
            kept.push(Outline { down, ..outline });
        } else {
            kept.extend(down);
        }
    }
    kept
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
        let done = ((input as f32 + part) * 100.0) as usize;
        send(&Reply::Progress(Progress {
            done,
            total: self.job.inputs.len() * 100,
        }));
    }

    /// Saves the PDF and opens it again to examine it. Keep: the passwords and the restrictions of the input stay.
    fn save(
        &self,
        pdf: &PdfDocument,
        path: &str,
        encryption: Encryption,
        password: Option<&str>,
    ) -> Result<()> {
        let mut options = PdfWriteOptions::default();
        // Level 2 removes the objects that the file does not use. Higher levels are very slow in large files.
        options.set_garbage_level(2).set_compress(true);
        options.set_compress_images(true).set_compress_fonts(true);
        options.set_encryption(encryption);
        if let (Encryption::Aes256, Some(password)) = (encryption, password) {
            options
                .set_owner_password(password)
                .set_user_password(password);
        }
        let pages = count(pdf)?;
        pdf.save_with_options(path, options)?;
        let (result, locked) = open(path, password)?;
        if count(&result)? != pages || locked != password.is_some() {
            return Err(Failure::new(ErrorCode::Internal, "check of the result"));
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
            let (mut pdf, locked) = if tools::kind(Path::new(input)) == Kind::Image {
                write_images(std::slice::from_ref(input), &images, true, 0.0, |_| {})?;
                open_to_change(&images, None)?
            } else {
                open_to_change(input, self.job.password.as_deref())?
            };
            protected |= locked;
            outlines.extend(append(&mut result, &mut pdf)?);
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
        self.save(&result, &target, encryption, password)
    }

    fn one(&mut self, index: usize, input: &str) -> Result<()> {
        let job = self.job;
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
        if need.is_some_and(|need| need != locked) {
            return Err(ErrorCode::UnsupportedFile.into());
        }
        let total = count(&pdf)?;
        ask_more_time(total);
        let mut encryption = Encryption::Keep;
        let mut password = job.password.as_deref().filter(|_| locked);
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
                let total = parts.len();
                for (part, pages) in parts.iter().enumerate() {
                    self.step(index, part as f32 / total as f32);
                    if part > 0 {
                        pdf = open_to_change(input, job.password.as_deref())?.0;
                    }
                    select(&mut pdf, pages)?;
                    let number = (job.tool == "split").then_some(part + 1);
                    let target = self.create(input, number, "pdf")?;
                    self.save(&pdf, &target, encryption, password)?;
                }
                return Ok(());
            }
            "pdf_to_image" => return self.images(index, input, &pdf),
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
                (encryption, password) = (Encryption::Aes256, Some(job.option("new_password")))
            }
            "unlock" => (encryption, password) = (Encryption::None, None),
            _ => {} // repair: MuPDF repairs the file when it opens it.
        }
        let target = self.create(input, None, "pdf")?;
        self.save(&pdf, &target, encryption, password)?;
        if job.tool == "compress" && fs::metadata(&target)?.len() >= fs::metadata(input)?.len() {
            // fs::copy also copies the permissions.
            io::copy(&mut fs::File::open(input)?, &mut fs::File::create(&target)?)?;
        }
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
