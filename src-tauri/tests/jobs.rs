//! These tests start the real binary as the worker. They make their own files.

#[cfg(unix)]
use std::time::{Duration, Instant};
use std::{
    cell::Cell,
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use mupdf::{Colorspace, ImageFormat, Pixmap, pdf::PdfDocument};
use ringus::{
    jobs::{Jobs, Request},
    tools::{ErrorCode, Job, Kind},
};

const APP: &str = env!("CARGO_BIN_EXE_ringus");

/// An empty folder for one test. Its name has a space and an accent.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name} ñ"));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// A PDF with one line of text in each page. The size and the rotation come from the parent of the pages.
fn pdf(folder: &Path, name: &str, pages: &[&str]) -> String {
    let kids: String = (0..pages.len())
        .map(|n| format!("{} 0 R ", 10 + 2 * n))
        .collect();
    let mut pdf = format!(
        "%PDF-1.7\n1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj
2 0 obj <</Type/Pages/Kids[{kids}]/Count {}/MediaBox[0 0 500 200]/Rotate 90/Resources<</Font<</F 5 0 R>>>>>> endobj
5 0 obj <</Type/Font/Subtype/Type1/BaseFont/Helvetica>> endobj\n",
        pages.len()
    );
    for (n, text) in pages.iter().enumerate() {
        let (page, content) = (10 + 2 * n, 11 + 2 * n);
        let stream = format!("BT /F 24 Tf 40 100 Td ({text}) Tj ET");
        pdf += &format!(
            "{page} 0 obj <</Type/Page/Parent 2 0 R/Contents {content} 0 R>> endobj
{content} 0 obj <</Length {}>> stream\n{stream}\nendstream endobj\n",
            stream.len()
        );
    }
    pdf += "trailer <</Root 1 0 R>>\n";
    write(folder, name, pdf)
}

fn write(folder: &Path, name: &str, content: impl AsRef<[u8]>) -> String {
    let path = folder.join(name);
    fs::write(&path, content).unwrap();
    path.to_str().unwrap().into()
}

/// An image with noise, so that its file is large.
fn image(folder: &Path, name: &str, size: i32) -> String {
    let path = folder.join(name).to_str().unwrap().to_owned();
    let mut image = Pixmap::new_with_w_h(&Colorspace::device_rgb(), size, size, false).unwrap();
    let mut value = 1_u32;
    for byte in image.samples_mut() {
        value = value.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *byte = (value >> 24) as u8;
    }
    image.save_as(&path, ImageFormat::PNG).unwrap();
    path
}

fn jobs(folder: &Path) -> Jobs {
    let mut jobs = Jobs::new(APP.into());
    jobs.log_dir = folder.join("logs");
    jobs
}

fn job(tool: &str, inputs: &[&String], options: &[(&str, &str)]) -> Job {
    Job {
        id: "1".into(),
        tool: tool.into(),
        inputs: inputs.iter().map(|path| path.to_string()).collect(),
        options: options
            .iter()
            .map(|(id, value)| (id.to_string(), value.to_string()))
            .collect(),
        password: None,
        output_dir: None,
    }
}

fn run(
    folder: &Path,
    tool: &str,
    inputs: &[&String],
    options: &[(&str, &str)],
) -> Result<Vec<String>, ErrorCode> {
    let files = jobs(folder).run(job(tool, inputs, options), |_| {})?;
    Ok(files
        .into_iter()
        .map(|file| file.into_os_string().into_string().unwrap())
        .collect())
}

/// The text and the rotation of each page.
fn pages(path: &str) -> Vec<(String, i32)> {
    let pdf = PdfDocument::open(path).unwrap();
    let page = |number| {
        let page = pdf.load_pdf_page(number).unwrap();
        (
            page.text(Default::default()).unwrap().trim().to_owned(),
            page.rotation().unwrap(),
        )
    };
    (0..pdf.page_count().unwrap()).map(page).collect()
}

fn texts(path: &str) -> Vec<String> {
    pages(path).into_iter().map(|page| page.0).collect()
}

/// No temporary folder stays.
fn is_clean(folder: &Path) -> bool {
    !fs::read_dir(folder).unwrap().any(|file| {
        file.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".ringus")
    })
}

#[test]
fn merge_keeps_the_sequence_and_split_keeps_the_text() {
    let dir = folder("merge");
    let (b, a) = (
        pdf(&dir, "b.pdf", &["uno", "dos"]),
        pdf(&dir, "a.pdf", &["tres"]),
    );
    let photo = image(&dir, "photo.png", 50);
    let before = fs::read(&b).unwrap();
    let merged = run(&dir, "merge", &[&b, &photo, &a], &[]).unwrap();
    assert!(merged[0].ends_with("b-merged.pdf"));
    assert_eq!(texts(&merged[0]), ["uno", "dos", "", "tres"]);

    let parts = run(
        &dir,
        "split",
        &[&merged[0]],
        &[("mode", "ranges"), ("pages", "1-2,4")],
    )
    .unwrap();
    assert_eq!(
        parts.iter().map(|part| texts(part)).collect::<Vec<_>>(),
        [vec!["uno", "dos"], vec!["tres"]]
    );
    assert_eq!(run(&dir, "split", &[&merged[0]], &[]).unwrap().len(), 4);

    // The input does not change, and a second result does not replace the first one.
    assert_eq!(fs::read(&b).unwrap(), before);
    let first = fs::read(&merged[0]).unwrap();
    let again = run(&dir, "merge", &[&a, &b], &[]).unwrap();
    assert!(again[0].ends_with("a-merged.pdf"));
    let again = run(&dir, "merge", &[&b, &a], &[]).unwrap();
    assert!(again[0].ends_with("b-merged (2).pdf"));
    assert_eq!(fs::read(&merged[0]).unwrap(), first);
    assert!(is_clean(&dir));
}

#[test]
fn pages_of_one_file() {
    let dir = folder("pages");
    let input = pdf(&dir, "x.pdf", &["uno", "dos", "tres"]);
    let one = |tool: &str, options: &[(&str, &str)]| {
        pages(&run(&dir, tool, &[&input], options).unwrap()[0])
    };
    let page = |text: &str, rotation| (text.to_owned(), rotation);
    assert_eq!(
        one("organize", &[("pages", "3,1@90,1")]),
        [page("tres", 90), page("uno", 180), page("uno", 90)]
    );
    assert_eq!(
        one("extract", &[("pages", "2-3")]),
        [page("dos", 90), page("tres", 90)]
    );
    assert_eq!(
        one("remove", &[("pages", "2")]),
        [page("uno", 90), page("tres", 90)]
    );
    assert_eq!(
        one("rotate", &[("angle", "270"), ("pages", "1")]),
        [page("uno", 0), page("dos", 90), page("tres", 90)]
    );
    // The content of a removed page is not in the new file.
    let path = dir.join("x-pages-removed.pdf");
    let pdf = PdfDocument::open(path.to_str().unwrap()).unwrap();
    for number in 1..pdf.count_objects().unwrap() as i32 {
        if let Ok(stream) = pdf.xref_stream(number) {
            assert!(!String::from_utf8_lossy(&stream).contains("dos"));
        }
    }
    for wrong in ["4", "0", "2-1", "1@45", "1,,2", "x", ""] {
        assert_eq!(
            run(&dir, "extract", &[&input], &[("pages", wrong)]),
            Err(ErrorCode::InvalidOption),
            "{wrong}"
        );
    }
    assert_eq!(
        run(&dir, "remove", &[&input], &[("pages", "1-3")]),
        Err(ErrorCode::InvalidOption)
    );
    assert_eq!(
        run(&dir, "rotate", &[&input], &[("angle", "45")]),
        Err(ErrorCode::InvalidOption)
    );
    assert_eq!(
        run(&dir, "rotate", &[&input], &[("other", "1")]),
        Err(ErrorCode::InvalidOption)
    );
    assert!(is_clean(&dir));
}

/// Page 1 has a web link, links to pages 2 and 3 (one by name) and a field. Page 2 has a field. The document has
/// a bookmark for each page and tags. Everything on page 2 contains the word "hidden".
fn form(folder: &Path, name: &str) -> String {
    let page = |text: &str| {
        format!(
            "<</Length {}>> stream\nBT /F 12 Tf 5 15 Td ({text}) Tj ET\nendstream",
            text.len() + 31
        )
    };
    let field = |text: &str, page: u8, look: u8| {
        format!(
            "<</Type/Annot/Subtype/Widget/FT/Tx/T({text})/V({text})/Rect[9 9 99 99]/P {page} 0 R/AP<</N {look} 0 R>>>>"
        )
    };
    let look = |text: &str| {
        let content = format!("BT /F 12 Tf 5 15 Td ({text}) Tj ET");
        format!(
            "<</Type/XObject/Subtype/Form/BBox[0 0 90 90]/Resources 9 0 R/Length {}>> stream\n{content}\nendstream",
            content.len()
        )
    };
    let objects = [
        (1, "<</Type/Catalog/Pages 2 0 R/Outlines 30 0 R/StructTreeRoot 40 0 R/Names<</Dests 41 0 R>>/AcroForm<</DA(/F 9 Tf)/DR 9 0 R/Fields[15 0 R 17 0 R]>>>>".into()),
        (2, "<</Type/Pages/Kids[3 0 R 4 0 R 5 0 R]/Count 3/MediaBox[0 0 500 200]/Resources 9 0 R>>".into()),
        (3, "<</Type/Page/Parent 2 0 R/Contents 6 0 R/Annots[10 0 R 11 0 R 12 0 R 15 0 R]>>".into()),
        (4, "<</Type/Page/Parent 2 0 R/Contents 7 0 R/Annots[16 0 R]>>".into()),
        (5, "<</Type/Page/Parent 2 0 R/Contents 8 0 R>>".into()),
        (6, page("one")),
        (7, page("hidden")),
        (8, page("three")),
        (9, "<</Font<</F<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>>>>>".into()),
        (10, "<</Type/Annot/Subtype/Link/Rect[0 0 5 5]/P 3 0 R/A<</S/URI/URI(https://example.com/)>>>>".into()),
        (11, "<</Type/Annot/Subtype/Link/Rect[0 0 5 5]/P 3 0 R/Dest[4 0 R/Fit]>>".into()),
        (12, "<</Type/Annot/Subtype/Link/Rect[0 0 5 5]/P 3 0 R/A<</S/GoTo/D(last)>>>>".into()),
        (15, field("value", 3, 18)),
        (16, field("hidden", 4, 19).replace("<</Type", "<</Parent 17 0 R/Type")),
        (17, "<</T(hidden group)/V(hidden)/FT/Tx/Kids[16 0 R]>>".into()),
        (18, look("value")),
        (19, look("hidden")),
        (30, "<</Type/Outlines/First 31 0 R/Last 33 0 R/Count 3>>".into()),
        (31, "<</Title(One)/Parent 30 0 R/Next 32 0 R/Dest[3 0 R/Fit]>>".into()),
        (32, "<</Title(hidden)/Parent 30 0 R/Prev 31 0 R/Next 33 0 R/Dest[4 0 R/Fit]>>".into()),
        (33, "<</Title(Three)/Parent 30 0 R/Prev 32 0 R/Dest(last)>>".into()),
        (40, "<</Type/StructTreeRoot/K<</S/P/Pg 4 0 R/ActualText(hidden)>>>>".into()),
        (41, "<</Names[(last)[5 0 R/Fit]]>>".into()),
    ];
    let objects: String = objects
        .iter()
        .map(|(n, text): &(i32, String)| format!("{n} 0 obj {text} endobj\n"))
        .collect();
    write(
        folder,
        name,
        format!("%PDF-1.7\n{objects}trailer <</Root 1 0 R>>\n"),
    )
}

type Details = (Vec<(String, u32)>, Vec<Option<u32>>, Vec<String>);

/// The bookmarks, the pages that the links open, and the names of the fields.
fn details(path: &str) -> Details {
    let pdf = PdfDocument::open(path).unwrap();
    let outlines = pdf.outlines().unwrap();
    let titles = outlines
        .iter()
        .map(|item| (item.title.clone(), item.dest.unwrap().loc.page_number))
        .collect();
    let (mut links, mut fields) = (Vec::new(), Vec::new());
    for number in 0..pdf.page_count().unwrap() {
        let page = pdf.load_pdf_page(number).unwrap();
        links.extend(
            page.links()
                .unwrap()
                .filter(|link| !link.uri.starts_with("http"))
                .map(|link| link.dest.map(|dest| dest.loc.page_number)),
        );
        fields.extend(
            page.widgets()
                .map(|field| field.name().unwrap().unwrap_or_default()),
        );
    }
    (titles, links, fields)
}

#[test]
fn fields_links_and_bookmarks_stay() {
    let dir = folder("form");
    let input = form(&dir, "x.pdf");
    let title = |text: &str, page| (text.to_owned(), page);

    let file = run(&dir, "organize", &[&input], &[("pages", "3,2,1@90")])
        .unwrap()
        .remove(0);
    assert_eq!(texts(&file), ["three", "hidden", "one"]);
    let (titles, links, fields) = details(&file);
    assert_eq!(
        titles,
        [title("One", 2), title("hidden", 1), title("Three", 0)]
    );
    assert_eq!((links, fields.len()), (vec![Some(1), Some(0)], 2));
    assert_eq!(
        details(&run(&dir, "rotate", &[&input], &[]).unwrap()[0]).1,
        [Some(1), Some(2)]
    );

    for (tool, pages) in [("remove", "2"), ("extract", "1,3")] {
        let file = run(&dir, tool, &[&input], &[("pages", pages)])
            .unwrap()
            .remove(0);
        assert_eq!(texts(&file), ["one", "three"]);
        let (titles, links, fields) = details(&file);
        assert_eq!(titles, [title("One", 0), title("Three", 1)]);
        assert_eq!(
            (links.last(), fields),
            (Some(&Some(1)), vec!["value".into()])
        );
        assert!(!content(&file).contains("hidden"), "{}", content(&file));
    }

    let merged = run(&dir, "merge", &[&input, &input], &[])
        .unwrap()
        .remove(0);
    let (titles, links, fields) = details(&merged);
    assert_eq!((titles.len(), titles[5].clone()), (6, title("Three", 5)));
    assert_eq!(links, [1, 2, 4, 5].map(Some));
    assert_eq!(
        fields,
        [
            "value",
            "hidden group.hidden",
            "file6.value",
            "file6.hidden group.hidden"
        ]
    );
    assert_eq!(texts(&merged)[3], "one");
}

/// All the objects and the streams of a PDF.
fn content(path: &str) -> String {
    let pdf = PdfDocument::open(path).unwrap();
    let mut text = String::new();
    for number in 1..pdf.count_objects().unwrap() as i32 {
        text += &format!(
            "{number}: {:?}\n",
            pdf.xref_object(number)
                .unwrap()
                .map(|object| object.to_string())
        );
        text += &pdf
            .xref_stream(number)
            .map(|stream| String::from_utf8_lossy(&stream).into_owned())
            .unwrap_or_default();
    }
    text
}

/// A long chain of links between pages is normal in a manual.
#[test]
fn merge_of_many_linked_pages() {
    let dir = folder("chain");
    let pages = 400;
    let kids: String = (0..pages).map(|n| format!("{} 0 R ", 10 + 2 * n)).collect();
    let mut text = format!(
        "%PDF-1.7\n1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj\n2 0 obj <</Type/Pages/MediaBox[0 0 9 9]/Count {pages}/Kids[{kids}]>> endobj\n"
    );
    for n in 0..pages {
        let (page, link, next) = (10 + 2 * n, 11 + 2 * n, 10 + 2 * ((n + 1) % pages));
        text += &format!(
            "{page} 0 obj <</Type/Page/Parent 2 0 R/Annots[{link} 0 R]>> endobj\n{link} 0 obj <</Type/Annot/Subtype/Link/Rect[0 0 5 5]/Dest[{next} 0 R/Fit]>> endobj\n"
        );
    }
    let input = write(&dir, "x.pdf", text + "trailer <</Root 1 0 R>>\n");
    let merged = run(&dir, "merge", &[&input, &input], &[]).unwrap();
    let links = details(&merged[0]).1;
    assert_eq!(
        (links.len(), links[0], links[399], links[400]),
        (800, Some(1), Some(0), Some(401))
    );
}

#[test]
fn protect_and_unlock() {
    let dir = folder("protect");
    let input = pdf(&dir, "x.pdf", &["secreto"]);
    let locked = run(&dir, "protect", &[&input], &[("new_password", "añ,o 1")])
        .unwrap()
        .remove(0);
    let jobs = jobs(&dir);
    let found = jobs.inspect(vec![locked.clone()]);
    assert!(found.files[0].locked);
    assert_eq!(found.tools[0], "unlock");
    assert!(!found.tools.contains(&"protect") && !found.tools.contains(&"to_markdown"));

    assert_eq!(
        jobs.page_count(locked.clone(), None),
        Err(ErrorCode::PasswordRequired)
    );
    assert_eq!(
        jobs.page_count(locked.clone(), Some("no".into())),
        Err(ErrorCode::WrongPassword)
    );
    assert_eq!(
        jobs.page_count(locked.clone(), Some("añ,o 1".into())),
        Ok(1)
    );
    let with_password = |tool| {
        let job = Job {
            password: Some("añ,o 1".into()),
            ..job(tool, &[&locked], &[])
        };
        jobs.run(job, |_| {}).unwrap()[0]
            .to_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(texts(&with_password("unlock")), ["secreto"]);
    // The result of another tool keeps the password.
    assert!(
        PdfDocument::open(&with_password("split"))
            .unwrap()
            .needs_password()
            .unwrap()
    );
    assert!(
        PdfDocument::open(&with_password("compress"))
            .unwrap()
            .needs_password()
            .unwrap()
    );
    assert_eq!(
        run(&dir, "unlock", &[&input], &[]),
        Err(ErrorCode::UnsupportedFile)
    );

    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    assert!(
        log.contains(r#""tool":"unlock""#) && !log.contains("x-protected") && !log.contains("o 1")
    );
}

#[test]
fn images_compress_and_repair() {
    let dir = folder("images");
    let (photo, small) = (image(&dir, "photo.png", 1500), image(&dir, "small.png", 40));
    let file = run(
        &dir,
        "image_to_pdf",
        &[&photo, &small],
        &[("size", "a4"), ("margin", "small")],
    )
    .unwrap();
    assert_eq!(texts(&file[0]).len(), 2);
    let size = |path: &str| fs::metadata(path).unwrap().len();
    let compressed = run(&dir, "compress", &[&file[0]], &[]).unwrap();
    assert!(size(&compressed[0]) < size(&file[0]) / 2);

    let images = run(&dir, "pdf_to_image", &[&file[0]], &[]).unwrap();
    assert_eq!(images.len(), 2);
    assert!(images[0].ends_with("photo-converted-image-1.jpg"));
    let photos = run(&dir, "pdf_to_image", &[&file[0]], &[("mode", "images")]).unwrap();
    assert_eq!(mupdf::Image::from_file(&photos[0]).unwrap().width(), 1500);
    let png = jobs(&dir).preview(file[0].clone(), 1, None).unwrap();
    assert_eq!(mupdf::Image::from_bytes(&png).unwrap().width(), 240);
    assert_eq!(
        jobs(&dir).preview(file[0].clone(), 3, None),
        Err(ErrorCode::InvalidOption)
    );

    let complete = fs::read(pdf(&dir, "x.pdf", &["uno", "dos"])).unwrap();
    let damaged = write(&dir, "damaged.pdf", &complete[..complete.len() - 30]);
    assert_eq!(
        texts(&run(&dir, "repair", &[&damaged], &[]).unwrap()[0]),
        ["uno", "dos"]
    );
    let empty = write(&dir, "empty.pdf", "%PDF-1.7\nnothing");
    assert_eq!(
        run(&dir, "repair", &[&empty], &[]),
        Err(ErrorCode::DamagedFile)
    );
    let text = run(&dir, "pdf_to_image", &[&damaged], &[("mode", "images")]);
    assert_eq!(text, Err(ErrorCode::UnsupportedFile));
    assert!(is_clean(&dir));
}

#[test]
fn inspect_selects_the_tools() {
    let dir = folder("inspect");
    let (a, b) = (pdf(&dir, "a.pdf", &["a"]), pdf(&dir, "b.pdf", &["b"]));
    let photo = image(&dir, "photo.png", 20);
    let jobs = jobs(&dir);
    let find =
        |paths: &[&String]| jobs.inspect(paths.iter().map(|path| path.to_string()).collect());

    let one = find(&[&a]).tools;
    assert!(one.contains(&"split") && one.contains(&"to_markdown"));
    assert!(!one.contains(&"merge") && !one.contains(&"unlock") && !one.contains(&"image_to_pdf"));
    let two = find(&[&a, &b]).tools;
    assert!(two[0] == "merge" && two.contains(&"compress") && !two.contains(&"organize"));
    assert_eq!(find(&[&photo; 25]).tools, ["image_to_pdf", "merge"]);
    assert_eq!(find(&[&a, &photo]).tools, ["merge"]);

    let text = write(&dir, "x.pdf", "Hello, this is not a PDF.\nIt is text.");
    assert_eq!(find(&[&text]).files[0].kind, Kind::Unsupported);
    assert!(
        find(&[&text]).tools.is_empty()
            && find(&[&a, &text]).tools.is_empty()
            && find(&[]).tools.is_empty()
    );
    assert_eq!(
        run(&dir, "compress", &[&text], &[]),
        Err(ErrorCode::UnsupportedFile)
    );
    let table = write(&dir, "table", "name,age\n\"Gómez, Ana\",30\n");
    assert_eq!(find(&[&table]).tools, ["to_markdown"]);
    assert_eq!(find(&[&table]).files[0].kind, Kind::Document);
}

/// A job that takes many seconds.
fn slow(dir: &Path) -> Job {
    let input = pdf(dir, "slow.pdf", &["x"; 300]);
    job("pdf_to_image", &[&input], &[("dpi", "300")])
}

#[test]
fn cancel_leaves_no_files() {
    let dir = folder("cancel");
    let jobs = jobs(&dir);
    let steps = Cell::new(0);
    let result = jobs.run(slow(&dir), |_| {
        steps.set(steps.get() + 1);
        if steps.get() == 5 {
            assert!(!is_clean(&dir));
            jobs.cancel("1");
        }
    });
    assert_eq!(result, Err(ErrorCode::Cancelled));
    assert!(steps.get() < 300 && is_clean(&dir));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2); // the input and the logs
}

#[test]
fn the_worker_deletes_its_files_when_the_app_stops() {
    let dir = folder("stop");
    let temporary = dir.join(".ringus-test");
    fs::create_dir(&temporary).unwrap();
    let request = Request::Run {
        job: slow(&dir),
        folder: temporary.clone(),
    };
    let mut worker = Command::new(APP)
        .arg("--worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = worker.stdin.take().unwrap();
    writeln!(stdin, "{}", serde_json::to_string(&request).unwrap()).unwrap();
    let mut output = BufReader::new(worker.stdout.take().unwrap()).lines();
    for _ in 0..5 {
        output.next().unwrap().unwrap();
    }
    drop(stdin);
    for _ in output {}
    worker.wait().unwrap();
    assert!(!temporary.exists());
}

#[test]
fn command_line() {
    let dir = folder("cli");
    pdf(&dir, "a.pdf", &["uno"]);
    pdf(&dir, "b.pdf", &["dos"]);
    let ringus = |args: &[&str], input: &str| {
        let mut command = Command::new(APP);
        command
            .args(args)
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in ["HOME", "XDG_DATA_HOME", "LOCALAPPDATA"] {
            command.env(name, &dir); // for the logs
        }
        let mut app = command.spawn().unwrap();
        let _ = app.stdin.take().unwrap().write_all(input.as_bytes());
        let output = app.wait_with_output().unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (
            output.status.code().unwrap(),
            text(output.stdout),
            text(output.stderr),
        )
    };

    let (code, output, errors) = ringus(&["merge", "a.pdf", "b.pdf"], "");
    assert_eq!((code, errors.as_str()), (0, ""));
    assert_eq!(texts(output.trim()), ["uno", "dos"]);
    let (code, output, _) = ringus(&["rotate", "a.pdf", "--angle", "180", "--json"], "");
    let files: HashMap<String, Vec<String>> = serde_json::from_str(&output).unwrap();
    assert_eq!((code, pages(&files["files"][0])[0].1), (0, 270));

    let (code, output, errors) = ringus(&["merge", "a.pdf"], "");
    assert!(code == 1 && output.is_empty() && errors.starts_with("Error: "));
    assert_eq!(
        ringus(&["merge", "a.pdf", "--json"], "").2.trim(),
        r#"{"error":"unsupported_file"}"#
    );
    for wrong in [
        &["other", "a.pdf"][..],
        &["merge"],
        &["merge", "a.pdf", "--angle", "90"],
        &["protect", "a.pdf", "--new_password", "x"],
    ] {
        assert_eq!(ringus(wrong, "").0, 2, "{wrong:?}");
    }

    assert_eq!(ringus(&["protect", "a.pdf"], "").0, 1);
    assert_eq!(
        ringus(&["protect", "a.pdf", "--password-stdin"], "1234\n").0,
        0
    );
    assert_eq!(ringus(&["unlock", "a-protected.pdf"], "").0, 1);
    assert_eq!(
        ringus(&["unlock", "a-protected.pdf", "--password-stdin"], "1234\n").0,
        0
    );
    assert!(
        ringus(&["inspect", "a.pdf", "b.pdf"], "")
            .1
            .contains("tools\tmerge ")
    );
    assert!(ringus(&["--help"], "").1.contains("--angle 90|180|270"));
    assert!(ringus(&["tools", "--json"], "").1.starts_with('['));
}

/// A program that takes the place of markitdown: it writes its arguments and its environment.
#[cfg(unix)]
#[test]
fn markdown_runs_a_separate_program() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("markdown");
    let page = write(&dir, "page.html", "<html><h1>Hola</h1></html>");
    let program = |content: &str| {
        let path = write(&dir, "markitdown", format!("#!/bin/sh\n{content}\n"));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path
    };
    let start = |input: &str| {
        let mut command = Command::new(APP);
        command
            .args(["to_markdown", input])
            .current_dir(&dir)
            .stdin(Stdio::null())
            .env("HOME", &dir);
        command
            .env("XDG_DATA_HOME", &dir)
            .env("RINGUS_MARKITDOWN", dir.join("markitdown"))
            .env("SECRET", "1");
        command
    };
    program("echo \"$@\"; env");
    assert!(start("page.html").status().unwrap().success());
    let text = fs::read_to_string(dir.join("page-converted.md")).unwrap();
    assert!(
        text.starts_with(&page) && !text.contains("SECRET"),
        "{text}"
    );
    assert_eq!(
        start("https://example.com").status().unwrap().code(),
        Some(1)
    );
    program(
        "printf 'Traceback (most recent call last):\\n  File x\\nmarkitdown.BadError: secret text\\n' >&2; exit 3",
    );
    let output = start("page.html")
        .env("LOCALAPPDATA", &dir)
        .output()
        .unwrap();
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("damaged")
    );
    let logs = if cfg!(target_os = "macos") {
        "Library/Logs/io.github.chareca.ringus"
    } else {
        "io.github.chareca.ringus/logs"
    };
    let log = fs::read_to_string(dir.join(logs).join("jobs.log")).unwrap();
    assert!(
        log.contains("markitdown exit status: 3 BadError") && !log.contains("secret"),
        "{log}"
    );

    // The user closes the app: the program stops too.
    program(&format!("echo $$ > '{}/pid'; exec sleep 60", dir.display()));
    let mut app = start("page.html").spawn().unwrap();
    let begin = Instant::now();
    let wait = |ready: &dyn Fn() -> bool| {
        while !ready() {
            assert!(begin.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let pid = || {
        fs::read_to_string(dir.join("pid"))
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    wait(&|| !pid().is_empty());
    app.kill().unwrap();
    app.wait().unwrap();
    wait(&|| {
        !Command::new("kill")
            .args(["-0", &pid()])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    });
    wait(&|| is_clean(&dir));
}

/// The real markitdown. build.rs looks for it.
#[cfg_attr(not(markitdown), ignore = "run scripts/markitdown/build.sh first")]
#[test]
fn markdown_of_real_files() {
    let program = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(option_env!("TEST_MARKITDOWN").unwrap_or_default())
        .canonicalize()
        .unwrap();
    let dir = folder("markitdown");
    let file = pdf(&dir, "a.pdf", &["Hola mundo"]);
    let file = run(&dir, "rotate", &[&file], &[("angle", "270")])
        .unwrap()
        .remove(0);
    let table = write(&dir, "t.csv", "name,age\nAna,30\n");

    let word = dir.join("w.docx").to_str().unwrap().to_owned();
    let mut writer = mupdf::DocumentWriter::new(&word, "docx", "").unwrap();
    let page = PdfDocument::open(&file).unwrap().load_page(0).unwrap();
    let out = writer.begin_page(page.bounds().unwrap()).unwrap();
    page.run(&out, &mupdf::Matrix::IDENTITY).unwrap();
    out.end().unwrap();
    writer.close().unwrap();

    let status = Command::new(APP)
        .args(["to_markdown", &file, &table, &word])
        .env("RINGUS_MARKITDOWN", program)
        .env("HOME", &dir)
        .env("XDG_DATA_HOME", &dir)
        .env("LOCALAPPDATA", &dir)
        .status();
    assert!(status.unwrap().success());
    let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap();
    assert!(read("t-converted.md").contains("| Ana | 30 |"));
    assert!(read("a-rotated-converted.md").contains("Hola mundo"));
    assert!(read("w-converted.md").contains("Hola mundo"));
}

/// The user selects "Quit" during a job.
#[test]
fn stop_cancels_the_jobs_and_deletes_their_files() {
    let dir = folder("quit");
    let jobs = jobs(&dir);
    let (started, wait) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let job =
            scope.spawn(|| jobs.run(slow(&dir), move |_| started.send(()).unwrap_or_default()));
        wait.recv().unwrap();
        jobs.stop();
        assert!(is_clean(&dir));
        assert_eq!(job.join().unwrap(), Err(ErrorCode::Cancelled));
    });
    // The window starts the next file, but the app stops.
    assert_eq!(jobs.run(slow(&dir), |_| {}), Err(ErrorCode::Cancelled));
}

/// Each failure has a cause in the log, without the name of the file.
#[test]
fn the_log_shows_the_cause() {
    let dir = folder("log");
    let empty = write(&dir, "private.pdf", "%PDF-1.7\nnothing");
    let cause = |jobs: &Jobs, input: &String, code| {
        assert_eq!(jobs.run(job("repair", &[input], &[]), |_| {}), Err(code));
        let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
        assert!(!log.contains("private"), "{log}");
        let line: serde_json::Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
        line["cause"].as_str().unwrap().to_owned()
    };
    let normal = jobs(&dir);
    let found = cause(&normal, &empty, ErrorCode::DamagedFile);
    assert!(
        found.starts_with("MuPDF ") || found == "no pages",
        "{found}"
    );
    let text = write(&dir, "private.txt", "x");
    assert_eq!(
        cause(&normal, &text, ErrorCode::UnsupportedFile),
        "input check"
    );

    // A worker that does not answer, and a worker that stops.
    #[cfg(unix)]
    for (script, code, expected) in [
        ("exec sleep 60", ErrorCode::Internal, "timeout"),
        (
            "kill -9 $$",
            ErrorCode::DamagedFile,
            "the worker stopped: signal: 9 (SIGKILL)",
        ),
    ] {
        let worker = write(&dir, "worker", format!("#!/bin/sh\n{script}\n"));
        fs::set_permissions(&worker, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        let mut jobs = Jobs::new(worker.into());
        jobs.log_dir = dir.join("logs");
        jobs.max_silence = Duration::from_secs(1);
        assert_eq!(cause(&jobs, &empty, code), expected);
        assert!(is_clean(&dir));
    }
}

/// The old code kept each image in memory until the end of the page.
#[cfg(unix)]
#[test]
fn an_image_that_a_page_draws_many_times_uses_little_memory() {
    let dir = folder("memory");
    let draws = "100 0 0 100 0 0 cm /I Do\n".repeat(30);
    let input = write(
        &dir,
        "x.pdf",
        format!(
            "%PDF-1.7
1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj
2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 500 500]>> endobj
3 0 obj <</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</XObject<</I 5 0 R>>>>>> endobj
4 0 obj <</Length {}>> stream\n{draws}\nendstream endobj
5 0 obj <</Type/XObject/Subtype/Image/Width 3000/Height 3000/BitsPerComponent 1/ImageMask false/ColorSpace/DeviceGray/Length 3>> stream\nabc\nendstream endobj
trailer <</Root 1 0 R>>\n",
            draws.len()
        ),
    );
    let temporary = dir.join("out");
    fs::create_dir(&temporary).unwrap();
    let request = Request::Run {
        job: job("pdf_to_image", &[&input], &[("mode", "images")]),
        folder: temporary,
    };
    let mut worker = Command::new(APP)
        .arg("--worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = worker.stdin.take().unwrap();
    writeln!(stdin, "{}", serde_json::to_string(&request).unwrap()).unwrap();
    let mut largest = 0;
    while worker.try_wait().unwrap().is_none() {
        let memory = Command::new("ps")
            .args(["-o", "rss=", "-p", &worker.id().to_string()])
            .output()
            .unwrap();
        let memory = String::from_utf8(memory.stdout).unwrap();
        largest = largest.max(memory.trim().parse().unwrap_or(0));
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(stdin);
    assert!(largest < 400_000, "{largest} KB");
    assert_eq!(fs::read_dir(dir.join("out")).unwrap().count(), 1);
}

#[test]
fn every_path_and_password_is_examined() {
    let dir = folder("checks");
    let jobs = jobs(&dir);
    let input = pdf(&dir, "x.pdf", &["x"]);
    let photo = image(&dir, "photo.png", 20);
    let folder = dir.to_str().unwrap().to_owned();
    let error = Err(ErrorCode::UnsupportedFile);
    for wrong in ["tests/../Cargo.toml".into(), photo, folder] {
        assert_eq!(jobs.page_count(wrong.clone(), None), error, "{wrong}");
        assert!(jobs.preview(wrong, 1, None) == Err(ErrorCode::UnsupportedFile));
    }
    let large = write(&dir, "large.pdf", "%PDF-1.7\n");
    let file = fs::File::options().write(true).open(&large).unwrap();
    file.set_len((2 << 30) + 1).unwrap();
    assert_eq!(
        jobs.page_count(large.clone(), None),
        Err(ErrorCode::FileTooLarge)
    );
    assert_eq!(
        run(&dir, "compress", &[&large], &[]),
        Err(ErrorCode::FileTooLarge)
    );
    fs::remove_file(large).unwrap();

    let relative = Job {
        output_dir: Some("target".into()),
        ..job("repair", &[&input], &[])
    };
    assert_eq!(jobs.run(relative, |_| {}), Err(ErrorCode::CannotWrite));
    let locked = run(&dir, "protect", &[&input], &[("new_password", "1")])
        .unwrap()
        .remove(0);
    for password in ["x".repeat(128), "1\0".into()] {
        let job = Job {
            password: Some(password.clone()),
            ..job("split", &[&locked], &[])
        };
        assert_eq!(jobs.run(job, |_| {}), Err(ErrorCode::WrongPassword));
        assert_eq!(
            jobs.page_count(locked.clone(), Some(password)),
            Err(ErrorCode::WrongPassword)
        );
    }
}

#[cfg(unix)]
#[test]
fn a_folder_that_the_app_cannot_write() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("read only");
    let input = pdf(&dir, "x.pdf", &["x"]);
    let mode = |mode| fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
    let mut jobs = jobs(&dir);
    jobs.log_dir = folder("read only logs");
    mode(0o500);
    let result = jobs.run(job("repair", &[&input], &[]), |_| {});
    mode(0o700);
    assert_eq!(result, Err(ErrorCode::CannotWrite));

    // The name of part 10 is too long for the file system. Then parts 1 to 9 must not stay.
    let input = pdf(&dir, &format!("{}.pdf", "n".repeat(243)), &["x"; 10]);
    assert_eq!(
        run(&dir, "split", &[&input], &[]),
        Err(ErrorCode::CannotWrite)
    );
    let mut names: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|file| file.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names.len(), 3, "{names:?}"); // the two inputs and the logs
}

/// A PDF with one visible layer and one hidden layer.
fn layers(folder: &Path, name: &str, config: &str) -> String {
    let content = "/OC /A BDC BT /F 9 Tf 5 5 Td (visible) Tj ET EMC /OC /B BDC BT /F 9 Tf 5 50 Td (private) Tj ET EMC";
    write(
        folder,
        name,
        format!(
            "%PDF-1.7
1 0 obj <</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[6 0 R 7 0 R]/D<<{config}>>>>>> endobj
2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 200 200]>> endobj
3 0 obj <</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</Properties<</A 6 0 R/B 7 0 R>>/Font<</F 5 0 R>>>>>> endobj
4 0 obj <</Length {}>> stream\n{content}\nendstream endobj
5 0 obj <</Type/Font/Subtype/Type1/BaseFont/Helvetica>> endobj
6 0 obj <</Type/OCG/Name(A)>> endobj
7 0 obj <</Type/OCG/Name(B)>> endobj
trailer <</Root 1 0 R>>\n",
            content.len()
        ),
    )
}

#[test]
fn merge_keeps_hidden_layers_hidden() {
    let dir = folder("layers");
    let plain = pdf(&dir, "plain.pdf", &["plain"]);
    let off = layers(&dir, "off.pdf", "/OFF[7 0 R]/Order[6 0 R 7 0 R]");
    let base = layers(&dir, "base.pdf", "/BaseState/OFF/ON[6 0 R]");
    assert_eq!(
        (texts(&off), texts(&base)),
        (vec!["visible".into()], vec!["visible".into()])
    );
    let merged = run(&dir, "merge", &[&plain, &off, &base, &off], &[]).unwrap();
    assert_eq!(
        texts(&merged[0]),
        ["plain", "visible", "visible", "visible"]
    );
    let merged = run(&dir, "merge", &[&base, &plain], &[]).unwrap();
    assert_eq!(texts(&merged[0]), ["visible", "plain"]);
}

#[test]
fn restrictions_without_a_password_to_open_stay() {
    use mupdf::pdf::{Encryption, PdfWriteOptions, Permission};
    let dir = folder("owner");
    let input = pdf(&dir, "x.pdf", &["uno", "dos"]);
    let restricted = dir.join("restricted.pdf").to_str().unwrap().to_owned();
    let mut options = PdfWriteOptions::default();
    options
        .set_encryption(Encryption::Aes128)
        .set_owner_password("owner");
    options.set_permissions(Permission::PRINT);
    PdfDocument::open(&input)
        .unwrap()
        .save_with_options(&restricted, options)
        .unwrap();
    for (tool, options) in [
        ("rotate", &[][..]),
        ("extract", &[("pages", "2")]),
        ("split", &[]),
    ] {
        let file = run(&dir, tool, &[&restricted], options).unwrap().remove(0);
        let mut pdf = PdfDocument::open(&file).unwrap();
        assert!(!pdf.needs_password().unwrap());
        assert!(pdf.permissions().contains(Permission::PRINT), "{tool}");
        assert!(!pdf.permissions().contains(Permission::MODIFY), "{tool}");
        assert!(pdf.authenticate("owner").unwrap());
        assert!(!texts(&file)[0].is_empty());
    }
}

#[cfg(unix)]
#[test]
fn a_private_input_gives_a_private_result() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("mode");
    let (a, b) = (pdf(&dir, "a.pdf", &["a"]), pdf(&dir, "b.pdf", &["b"]));
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    fs::set_permissions(&b, fs::Permissions::from_mode(0o600)).unwrap();
    let jobs = jobs(&dir);
    let temporary = Cell::new(0);
    let files = jobs.run(job("merge", &[&a, &b], &[]), |_| {
        for file in fs::read_dir(&dir).unwrap().map(|file| file.unwrap().path()) {
            if file
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with(".ringus")
            {
                temporary.set(mode(&file));
            }
        }
    });
    assert_eq!((mode(&files.unwrap()[0]), temporary.get()), (0o600, 0o700));
    let file = run(&dir, "rotate", &[&a], &[]).unwrap().remove(0);
    assert_eq!(mode(Path::new(&file)), mode(Path::new(&a)));
}

#[test]
fn bookmarks_without_a_page_stay() {
    let dir = folder("bookmarks");
    let input = write(
        &dir,
        "x.pdf",
        "%PDF-1.7
1 0 obj <</Type/Catalog/Pages 2 0 R/Outlines 5 0 R>> endobj
2 0 obj <</Type/Pages/Kids[3 0 R 4 0 R]/Count 2/MediaBox[0 0 200 200]>> endobj
3 0 obj <</Type/Page/Parent 2 0 R>> endobj
4 0 obj <</Type/Page/Parent 2 0 R>> endobj
5 0 obj <</Type/Outlines/First 6 0 R/Last 8 0 R/Count 3>> endobj
6 0 obj <</Title(Group)/Parent 5 0 R/Next 7 0 R/First 9 0 R/Last 9 0 R/Count 1>> endobj
7 0 obj <</Title(Web)/Parent 5 0 R/Prev 6 0 R/Next 8 0 R/A<</S/URI/URI(https://example.com/)>>>> endobj
8 0 obj <</Title(Removed group)/Parent 5 0 R/Prev 7 0 R/First 10 0 R/Last 10 0 R/Count 1>> endobj
9 0 obj <</Title(One)/Parent 6 0 R/Dest[3 0 R/Fit]>> endobj
10 0 obj <</Title(Two)/Parent 8 0 R/Dest[4 0 R/Fit]>> endobj
trailer <</Root 1 0 R>>\n",
    );
    let find = |path: &str| {
        let list = PdfDocument::open(path).unwrap().outlines().unwrap();
        let line = |item: &mupdf::Outline| {
            let web = item
                .uri
                .as_deref()
                .filter(|uri| uri.starts_with("http"))
                .unwrap_or_default();
            format!("{}{web} {}", item.title, item.down.len())
        };
        list.iter().map(line).collect::<Vec<_>>()
    };
    let web = "Webhttps://example.com/ 0";
    assert_eq!(
        find(&run(&dir, "remove", &[&input], &[("pages", "2")]).unwrap()[0]),
        ["Group 1", web]
    );
    assert_eq!(
        find(&run(&dir, "merge", &[&input, &input], &[]).unwrap()[0]),
        [
            "Group 1",
            web,
            "Removed group 1",
            "Group 1",
            web,
            "Removed group 1"
        ]
    );
}
