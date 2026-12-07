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
    tools::{ErrorCode, Job, Kind, MAX_FILES, MAX_VALUE, Notice, Ring, Step},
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

/// The app writes its logs and its rings only into `folder`, on all the systems.
fn app(folder: &Path) -> Command {
    let mut command = Command::new(APP);
    for name in [
        "HOME",
        "XDG_DATA_HOME",
        "XDG_CONFIG_HOME",
        "LOCALAPPDATA",
        "APPDATA",
    ] {
        command.env(name, folder);
    }
    command
}

fn jobs(folder: &Path) -> Jobs {
    let mut jobs = Jobs::new(APP.into());
    jobs.log_dir = folder.join("logs");
    jobs.config_dir = folder.join("config");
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
        then: None,
        ring: None,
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
    text += &pdf.trailer().unwrap().to_string();
    text += &String::from_utf8_lossy(&fs::read(path).unwrap());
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
    let found = jobs.inspect(vec![locked.clone()]).unwrap();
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
    let find = |paths: &[&String]| {
        let paths = paths.iter().map(|path| path.to_string()).collect();
        jobs.inspect(paths).unwrap()
    };
    let many = jobs.inspect(vec![a.clone(); 1001]);
    assert_eq!(many.err(), Some(ErrorCode::UnsupportedFile));

    let one = find(&[&a]).tools;
    assert!(one.contains(&"split") && one.contains(&"to_markdown"));
    assert!(!one.contains(&"merge") && !one.contains(&"unlock") && !one.contains(&"image_to_pdf"));
    let two = find(&[&a, &b]).tools;
    assert!(two[0] == "merge" && two.contains(&"compress") && !two.contains(&"organize"));
    assert_eq!(
        find(&[&photo; 25]).tools,
        ["image_to_pdf", "merge", "clean"]
    );
    assert_eq!(find(&[&a, &photo]).tools, ["merge", "clean"]);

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
    let cars = write(&dir, "cars.csv", "BMW,price\nX1,30000\n");
    assert_eq!(find(&[&cars]).files[0].kind, Kind::Document);
    // One white pixel.
    let mut bitmap =
        b"BM\x3A\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0".to_vec();
    bitmap.resize(54, 0);
    bitmap.extend(b"\xFF\xFF\xFF\0");
    let bitmap = write(&dir, "x.bmp", bitmap);
    assert!(run(&dir, "image_to_pdf", &[&bitmap], &[]).is_ok());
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
    let slow = slow(&dir);
    let result = jobs.run(slow.clone(), |_| {
        steps.set(steps.get() + 1);
        if steps.get() == 5 {
            assert!(!is_clean(&dir));
            // A second job with the same ID does not start, and the first one can still stop.
            let same = job("repair", &[&slow.inputs[0]], &[]);
            assert_eq!(jobs.run(same, |_| {}), Err(ErrorCode::InvalidOption));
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
        let mut command = app(&dir);
        command
            .args(args)
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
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
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release build has no RINGUS_MARKITDOWN"
)]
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
        let mut command = app(&dir);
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
#[cfg_attr(
    not(all(markitdown, debug_assertions)),
    ignore = "run scripts/markitdown/build.sh first, and use a debug build"
)]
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

    let status = app(&dir)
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
        jobs.config_dir = dir.join("config");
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
    let status = loop {
        if let Some(status) = worker.try_wait().unwrap() {
            break status;
        }
        let memory = Command::new("ps")
            .args(["-o", "rss=", "-p", &worker.id().to_string()])
            .output()
            .unwrap();
        let memory = String::from_utf8(memory.stdout).unwrap();
        largest = largest.max(memory.trim().parse().unwrap_or(0));
        std::thread::sleep(Duration::from_millis(20));
    };
    drop(stdin);
    assert!(status.success());
    assert!(largest < 400_000, "{largest} KB");
    assert_eq!(fs::read_dir(dir.join("out")).unwrap().count(), 1);
    let photo = fs::read(dir.join("out/0")).unwrap();
    assert!(photo.starts_with(b"\xFF\xD8\xFF"));
    let photo = mupdf::Image::from_bytes(&photo).unwrap();
    assert_eq!(photo.to_pixmap().unwrap().width(), 3000);
}

#[test]
fn every_path_and_password_is_examined() {
    let dir = folder("checks");
    let jobs = jobs(&dir);
    let input = pdf(&dir, "x.pdf", &["x"]);
    let photo = image(&dir, "photo.png", 20);
    let folder = dir.to_str().unwrap().to_owned();
    let error = Err(ErrorCode::UnsupportedFile);
    for wrong in ["tests/../Cargo.toml".into(), photo.clone(), folder] {
        assert_eq!(jobs.page_count(wrong.clone(), None), error, "{wrong}");
        // An image has a preview (a thumbnail in the list of the files), but no page count.
        let preview = jobs.preview(wrong.clone(), 1, None);
        assert_eq!(preview.is_ok(), wrong == photo, "{wrong}");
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

/// unlock removes the password and the restrictions, also with the open password. inspect reports the
/// files that do not permit copies (pdf_to_image ignores this restriction), and the command line gives a note.
#[test]
fn unlock_frees_the_file_and_no_copy_gets_a_note() {
    use mupdf::pdf::{Encryption, PdfWriteOptions, Permission};
    let dir = folder("no copy");
    let plain = pdf(&dir, "plain.pdf", &["uno"]);
    let protected = |name: &str, password: &str| {
        let path = dir.join(name).to_str().unwrap().to_owned();
        let mut options = PdfWriteOptions::default();
        options
            .set_encryption(Encryption::Aes256)
            .set_owner_password("owner")
            .set_user_password(password)
            .set_permissions(Permission::PRINT);
        PdfDocument::open(&plain)
            .unwrap()
            .save_with_options(&path, options)
            .unwrap();
        path
    };
    let restricted = protected("restricted.pdf", "");
    let locked = protected("locked.pdf", "1");

    let found = jobs(&dir)
        .inspect(vec![restricted.clone(), plain.clone(), locked.clone()])
        .unwrap();
    let no_copy: Vec<_> = found.files.iter().map(|file| file.no_copy).collect();
    assert_eq!(no_copy, [true, false, false]);
    assert_eq!(
        serde_json::to_value(&found.files[0]).unwrap()["noCopy"],
        true
    );

    // The open password of a locked file with restrictions: no encryption and all the permissions.
    let job = Job {
        password: Some("1".into()),
        ..job("unlock", &[&locked], &[])
    };
    let file = jobs(&dir).run(job, |_| {}).unwrap().remove(0);
    let pdf = PdfDocument::open(file.to_str().unwrap()).unwrap();
    assert!(!pdf.needs_password().unwrap() && pdf.permissions().is_all());
    assert!(
        pdf.trailer()
            .unwrap()
            .get_dict("Encrypt")
            .unwrap()
            .is_none()
    );

    let ringus = |tool: &str, file: &str| {
        let output = app(&dir)
            .args([tool, file])
            .current_dir(&dir)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (
            output.status.code().unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    let note = "note: restricted.pdf does not allow copying; Ringus converts it anyway.\n";
    assert_eq!(
        ringus("pdf_to_image", "restricted.pdf"),
        (0, note.to_owned())
    );
    assert_eq!(ringus("pdf_to_image", "plain.pdf"), (0, String::new()));
    let output = app(&dir)
        .args(["pdf_to_image", "plain.pdf", "restricted.pdf"])
        .current_dir(&dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "note: one of the files does not allow copying; Ringus converts it anyway.\n"
    );
    // unlock of a file with restrictions on the command line: no password, no question (stdin is empty).
    assert_eq!(ringus("unlock", "restricted.pdf"), (0, String::new()));
    let open = dir.join("restricted-unlocked.pdf");
    let pdf = PdfDocument::open(open.to_str().unwrap()).unwrap();
    assert!(pdf.permissions().is_all());
    assert!(
        pdf.trailer()
            .unwrap()
            .get_dict("Encrypt")
            .unwrap()
            .is_none()
    );

    // The worker sends the notice also for a locked file (inspect cannot see it), one time for each job.
    let notices = |job: Job| {
        let count = Cell::new(0);
        let result = jobs(&dir).run(job, |step| {
            if step.notice == Some(Notice::NoCopy) {
                count.set(count.get() + 1);
            }
        });
        assert!(result.is_ok(), "{result:?}");
        count.get()
    };
    let with_password = |job: Job| Job {
        password: Some("1".into()),
        ..job
    };
    let images = [("dpi", "150")];
    assert_eq!(
        notices(with_password(crate::job(
            "pdf_to_image",
            &[&locked, &restricted],
            &images
        ))),
        1
    );
    // The log records the decision, without the names of the files.
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    let line = log
        .lines()
        .find(|line| line.contains(r#""event":"notice""#))
        .unwrap();
    assert!(line.contains(r#""notice":"no_copy""#) && line.contains(r#""tool":"pdf_to_image""#));
    assert!(!line.contains(".pdf"), "{line}");
    assert_eq!(notices(crate::job("pdf_to_image", &[&plain], &images)), 0);
    assert_eq!(
        notices(with_password(chain(
            "unlock",
            &[&locked],
            &[("pdf_to_image", &images)]
        ))),
        0
    );
    // The command line gives the note one time, with the name of the file.
    let mut command = app(&dir);
    command
        .args(["pdf_to_image", "locked.pdf", "--password-stdin"])
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped());
    let mut child = command.spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"1\n").unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "note: locked.pdf does not allow copying; Ringus converts it anyway.\n"
    );
}

#[test]
fn a_link_that_changes_a_layer_stays() {
    let dir = folder("layer links");
    // Two links use the same action. No page uses the layer "other".
    let text = fs::read_to_string(layers(&dir, "x.pdf", "")).unwrap();
    let text = text
        .replace("/OCGs[", "/OCGs[9 0 R ")
        .replace("/Contents 4 0 R", "/Contents 4 0 R/Annots[10 0 R 11 0 R]")
        .replace(
            "trailer",
            "8 0 obj <</S/SetOCGState/State[/OFF 6 0 R 9 0 R/ON 7 0 R]>> endobj
9 0 obj <</Type/OCG/Name(other)>> endobj
10 0 obj <</Type/Annot/Subtype/Link/Rect[0 0 9 9]/A 8 0 R>> endobj
11 0 obj <</Type/Annot/Subtype/Link/Rect[9 9 20 20]/A 8 0 R>> endobj
trailer",
        );
    let input = write(&dir, "x.pdf", text);
    let file = run(&dir, "merge", &[&input, &input], &[])
        .unwrap()
        .remove(0);
    assert!(!content(&file).contains("other"));
    let pdf = PdfDocument::open(&file).unwrap();
    let get = |owner: &mupdf::pdf::PdfObject, key: &str| owner.get_dict(key).unwrap().unwrap();
    for page in 0..2 {
        let page = pdf.find_page(page).unwrap();
        let layers = get(&get(&page, "Resources"), "Properties");
        let number = |name| get(&layers, name).as_indirect().unwrap();
        for link in 0..2 {
            let link = get(&page, "Annots").get_array(link).unwrap().unwrap();
            let state = get(&get(&link, "A"), "State").resolve().unwrap().unwrap();
            let expected = format!("[/OFF {} 0 R/ON {} 0 R]", number("A"), number("B"));
            assert_eq!(state.to_string(), expected);
        }
    }
}

/// MuPDF before 1.28.5 makes keys that are not secret. This finds such a key and reads the file without the password.
fn opens_without_the_password(path: &str) -> bool {
    use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
    let trailer = PdfDocument::open(path).unwrap().trailer().unwrap();
    let values = trailer.get_dict("Encrypt").unwrap().unwrap();
    let salt = &values.get_dict("U").unwrap().unwrap().as_bytes().unwrap()[32..40];
    let file = fs::read(path).unwrap();
    let find = |text: &[u8]| file.windows(text.len()).position(|part| part == text);
    let stream = &file[find(b"stream\n").unwrap() + 7..find(b"\nendstream").unwrap()];
    (0..512).any(|seed: u64| {
        let mut state = 0x330e | seed << 16;
        let bytes: Vec<u8> = std::iter::repeat_with(|| {
            state = state.wrapping_mul(0x5_deec_e66d).wrapping_add(11);
            (state >> 17) as u8
        })
        .take(10_000)
        .collect();
        let place = bytes.windows(8).position(|part| part == salt);
        place.filter(|place| *place >= 32).is_some_and(|place| {
            let key = &bytes[place - 32..place];
            Aes256CryptFilter.decrypt(key, stream).is_ok()
        })
    })
}

#[test]
fn nobody_can_calculate_the_key_of_a_new_file() {
    use mupdf::pdf::{Encryption, PdfWriteOptions};
    let dir = folder("key");
    let input = pdf(&dir, "x.pdf", &["secret"]);
    let weak = dir.join("weak.pdf").to_str().unwrap().to_owned();
    let mut options = PdfWriteOptions::default();
    options
        .set_encryption(Encryption::Aes256)
        .set_owner_password("1")
        .set_user_password("1");
    let document = PdfDocument::open(&input).unwrap();
    document.save_with_options(&weak, options).unwrap();
    assert!(opens_without_the_password(&weak));

    let protected = run(&dir, "protect", &[&input], &[("new_password", "1")]).unwrap();
    assert!(!opens_without_the_password(&protected[0]));
    let job = Job {
        password: Some("1".into()),
        ..job("merge", &[&weak, &input], &[])
    };
    let merged = jobs(&dir).run(job, |_| {}).unwrap();
    assert!(!opens_without_the_password(merged[0].to_str().unwrap()));
}

#[test]
fn a_protected_file_opens_only_with_its_password() {
    let dir = folder("passwords");
    let input = shared(&dir, "x.pdf", true);
    let long = "x".repeat(127);
    let unicode = "ñandú Straße 密码 пароль";
    for password in ["1", long.as_str(), unicode] {
        let file = run(&dir, "protect", &[&input], &[("new_password", password)])
            .unwrap()
            .remove(0);
        let mut pdf = PdfDocument::open(&file).unwrap();
        assert!(pdf.needs_password().unwrap());
        assert!(!pdf.authenticate("").unwrap() && !pdf.authenticate("2").unwrap());
        assert!(pdf.authenticate(password).unwrap(), "{password}");
        assert!(!String::from_utf8_lossy(&fs::read(&file).unwrap()).contains("hidden layer"));
        let job = Job {
            password: Some(password.into()),
            ..job("unlock", &[&file], &[])
        };
        let open = jobs(&dir).run(job, |_| {}).unwrap().remove(0);
        let open = open.to_str().unwrap();
        assert_eq!(pages(open), pages(&input));
        assert_eq!(details(open), details(&input));
        assert!((0..3).all(|page| picture(open, page) == picture(&input, page)));
    }
    // Other programs can change these characters. Then the password does not open the file.
    for password in ["½", "😀"] {
        assert_eq!(
            run(&dir, "protect", &[&input], &[("new_password", password)]),
            Err(ErrorCode::InvalidOption)
        );
    }
    assert!(is_clean(&dir));
}

#[test]
fn a_long_file_is_protected_quickly() {
    let dir = folder("long");
    let input = pdf(&dir, "x.pdf", &["x"; 1000]);
    let start = std::time::Instant::now();
    let file = run(&dir, "protect", &[&input], &[("new_password", "1")]).unwrap();
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    assert_eq!(
        jobs(&dir).page_count(file[0].clone(), Some("1".into())),
        Ok(1000)
    );
}

/// merge, protect and restrict write a new encryption: an input with restrictions must be unlocked first.
/// A chain that starts with unlock works.
#[test]
fn merge_and_protect_refuse_restrictions() {
    use mupdf::pdf::{Encryption, PdfWriteOptions, Permission};
    let dir = folder("merge restrictions");
    let plain = pdf(&dir, "plain.pdf", &["uno"]);
    let restricted = |name: &str, password: &str, permissions| {
        let path = dir.join(name).to_str().unwrap().to_owned();
        let mut options = PdfWriteOptions::default();
        options
            .set_encryption(Encryption::Aes256)
            .set_owner_password("owner")
            .set_user_password(password)
            .set_permissions(permissions);
        let pdf = PdfDocument::open(&plain).unwrap();
        pdf.save_with_options(&path, options).unwrap();
        path
    };
    let copy = restricted("copy.pdf", "", Permission::PRINT | Permission::COPY);
    let edit = restricted("edit.pdf", "", Permission::PRINT | Permission::MODIFY);
    let locked = restricted("locked.pdf", "1", Permission::PRINT | Permission::COPY);
    let open = restricted("open.pdf", "1", Permission::all());
    let merge = |inputs: &[&String]| {
        let job = Job {
            password: Some("1".into()),
            ..job("merge", inputs, &[])
        };
        let file = jobs(&dir).run(job, |_| {})?.remove(0);
        let mut pdf = PdfDocument::open(file.to_str().unwrap()).unwrap();
        let locked = pdf.needs_password().unwrap();
        assert!(!locked || pdf.authenticate("1").unwrap());
        Ok((locked, pdf.permissions().bits()))
    };
    let all = Permission::all().bits();
    let refused = Err(ErrorCode::Restricted);
    assert_eq!(merge(&[&plain, &copy, &edit]), refused);
    assert_eq!(merge(&[&locked, &edit, &plain]), refused);
    // A locked file with restrictions: inspect cannot see them, the worker refuses it.
    assert_eq!(merge(&[&locked, &plain]), refused);
    assert_eq!(merge(&[&open, &plain]), Ok((true, all)));
    assert_eq!(merge(&[&plain, &plain]), Ok((false, all)));
    for (tool, options) in [
        ("protect", [("new_password", "2")]),
        ("restrict", [("owner_password", "2")]),
    ] {
        let result = run(&dir, tool, &[&copy], &options);
        assert_eq!(result, Err(ErrorCode::Restricted), "{tool}");
    }
    // The planning of a chain does not offer these tools for a file with restrictions.
    let found = jobs(&dir)
        .inspect(vec![copy.clone(), edit.clone()])
        .unwrap();
    assert!(found.files.iter().all(|file| file.restricted));
    assert!(found.tools.contains(&"unlock") && !found.tools.contains(&"merge"));
    let one = jobs(&dir).inspect(vec![copy.clone()]).unwrap().tools;
    assert!(!one.contains(&"protect") && !one.contains(&"restrict") && one.contains(&"compress"));

    // unlock (no password: the file opens without one), then merge, then restrict.
    let job = Job {
        password: None,
        ..chain(
            "unlock",
            &[&copy, &edit],
            &[
                ("merge", &[]),
                ("restrict", &[("owner_password", "new"), ("print", "yes")]),
            ],
        )
    };
    let file = jobs(&dir).run(job, |_| {}).unwrap().remove(0);
    let mut pdf = PdfDocument::open(file.to_str().unwrap()).unwrap();
    assert!(!pdf.needs_password().unwrap());
    assert_eq!(pdf.page_count().unwrap(), 2);
    assert!(pdf.permissions().contains(Permission::PRINT));
    assert!(!pdf.permissions().contains(Permission::MODIFY));
    assert!(pdf.authenticate("new").unwrap() && pdf.permissions().is_all());
}

#[cfg(unix)]
#[test]
fn a_private_input_gives_a_private_result() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("mode");
    let (a, b) = (pdf(&dir, "a.pdf", &["a"]), pdf(&dir, "b.pdf", &["b"]));
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let normal = mode(Path::new(&a));
    let set =
        |path: &str, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    set(&a, 0o644);
    set(&b, 0o640); // the group bits can be the mask of an ACL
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
    assert_eq!(mode(Path::new(&file)), normal);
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

/// Page 1 and page 3 are public. Everything of page 2 contains "hidden". All pages use the same resources.
fn shared(folder: &Path, name: &str, inherited: bool) -> String {
    let stream = |start: &str, data: &str| {
        format!(
            "<<{start}/Length {}>> stream\n{data}\nendstream",
            data.len()
        )
    };
    let photo = |data: &str| {
        let start =
            "/Type/XObject/Subtype/Image/Width 8/Height 4/BitsPerComponent 8/ColorSpace/DeviceGray";
        stream(start, &format!("{data:-<32}"))
    };
    let form = |start: &str, data: &str| {
        stream(
            &format!("/Type/XObject/Subtype/Form/BBox[0 0 200 200]{start}"),
            data,
        )
    };
    let page = |n: usize| {
        format!(
            "/OC /L{n} BDC /G{n} gs BT /F{n} 12 Tf 5 150 Td (page {n}) Tj ET EMC
q 50 0 0 50 10 10 cm /I{n} Do Q /Pattern cs /P{n} scn 100 100 50 50 re f /X{n} Do /Y{n} Do /Span /M{n} BDC EMC BT /T 20 Tf 150 20 Td (a) Tj ET"
        )
    };
    let resources = "20 0 R";
    let (parent, own) = if inherited {
        (format!("/Resources {resources}"), String::new())
    } else {
        (String::new(), format!("/Resources {resources}"))
    };
    let names = |group: &str, first: usize| {
        (1..4)
            .map(|n| format!("/{group}{n} {} 0 R", first + n))
            .collect::<String>()
    };
    let field = "<</Type/Annot/Subtype/Widget/Rect[0 0 9 9]";
    // This font is not a separate object.
    let letters = "<</Type/Font/Subtype/Type3/FontBBox[0 0 9 9]/FontMatrix[.1 0 0 .1 0 0]/FirstChar 97/LastChar 97/Widths[9]/Encoding<</Differences[97/a]>>/CharProcs<</a 83 0 R>>/Resources 20 0 R>>";
    let mut objects = vec![
        (1, "<</Type/Catalog/Pages 2 0 R/Threads[70 0 R]/Metadata 72 0 R/Perms<</DocMDP 90 0 R>>/DSS<</Certs[91 0 R]>>/DPartRoot<</DPartRootNode 92 0 R>>/OpenAction<</S/JavaScript/JS(hidden script)>>/PieceInfo<</App<</Private(hidden piece)>>>>/Dests<</hidden-old[4 0 R/Fit]/one[3 0 R/Fit]>>/Names<</Dests 73 0 R/EmbeddedFiles<</Names[(hidden file)93 0 R]>>/IDS<</Names[(hidden-id)74 0 R]>>>>/AcroForm<</SigFlags 3/Fields[75 0 R 76 0 R 90 0 R]/CO[75 0 R null 77 0 R]/DR 20 0 R>>/PageLabels<</Nums[0<</P(a-)>>1<</P(hidden-)>>]>>/OCProperties<</OCGs[51 0 R 52 0 R 53 0 R]/D<</Order[51 0 R 52 0 R[(hidden label)52 0 R][(public label)53 0 R[(hidden label)]]]>>>>>>".to_owned()),
        (2, format!("<</Type/Pages/Kids[3 0 R 6 0 R 5 0 R]/Count 3/MediaBox[0 0 200 200]{parent}>>")),
        (6, format!("<</Type/Pages/Parent 2 0 R/Kids[4 0 R]/Count 1{parent}>>")),
        (20, format!(
            "<</XObject<<{}{}{}/Both 80 0 R>>/Font<<{}/T {letters}>>/Pattern<<{}>>/ExtGState<<{}>>/Properties<<{}{}>>/ColorSpace<</DefaultGray 81 0 R>>>>",
            names("I", 20), names("X", 23), names("Y", 26), names("F", 30), names("P", 33), names("G", 36), names("L", 50), names("M", 53)
        )),
        (70, "<</F 71 0 R/I<</Title(hidden thread)>>>>".into()),
        (71, "<</T 70 0 R/P 4 0 R/N 71 0 R/V 71 0 R/R[0 0 9 9]>>".into()),
        (72, stream("/Type/Metadata/Subtype/XML", "<xmp:Thumbnails>hidden thumbnail</xmp:Thumbnails>")),
        (73, "<</Kids[<</Limits[(a)(hidden-name)]/Names[(a)[3 0 R/Fit](hidden-name)<</D[4 0 R/Fit]>>]>>]>>".into()),
        (74, stream("", "hidden capture")),
        (76, "<</FT/Btn/T(group)/Kids[77 0 R 78 0 R 79 0 R]>>".into()),
        (77, format!("{field}/T(public)/P 4 0 R/Parent 76 0 R/AS/On/AP<</N<</On 27 0 R/Off null>>>>/A<</S/SubmitForm/Fields[75 0 R 79 0 R]/Next[<</S/GoTo/D(hidden-name)/SD[94 0 R]>><</S/GoToDp/Dp 92 0 R>>]>>>>")),
        (78, format!("{field}/T(hidden kid)/P 4 0 R/Parent 76 0 R/AP<</N 28 0 R>>>>")),
        (79, "<</T(hidden group)/V(hidden)/Parent 76 0 R/Kids[95 0 R]>>".into()),
        (95, format!("{field}/T(x)/Parent 79 0 R/V(hidden)>>")),
        (83, stream("", "9 0 0 0 9 9 d1 0 0 9 9 re f")),
        (84, "<</Type/Annot/Subtype/Link/Rect[0 0 5 5]/Dest(hidden-name)>>".into()),
        (90, format!("{field}/FT/Sig/T(hidden signature)/P 4 0 R/V<</Type/Sig/Reason(hidden reason)/Reference[<</Data 1 0 R>>]>>>>")),
        (91, stream("", "hidden certificate")),
        (92, "<</Type/DPart/Start 4 0 R/DPM<</Name(hidden part)>>>>".into()),
        (93, "<</Type/Filespec/F(hidden.xml)/EF<</F 91 0 R>>>>".into()),
        (94, "<</S/P/Pg 4 0 R/ActualText(hidden tag)>>".into()),
        (75, "<</FT/Tx/T(hidden field)/Subtype/Widget/Rect[0 0 9 9]/P 4 0 R>>".into()),
        (80, form("", "% both")),
        (81, "[/CalGray<</WhitePoint[1 1 1]/Gamma 2.2>>]".into()),
    ];
    for n in 1..4 {
        let word = if n == 2 { "hidden" } else { "public" };
        let beads = if n == 1 {
            "/B[71 0 R]/Thumb 82 0 R/PieceInfo<</App<</Private(hidden page 2)>>>>/Annots[null 77 0 R 84 0 R]"
        } else if n == 2 {
            "/Annots[78 0 R 90 0 R 95 0 R]"
        } else {
            "/Annots 99 0 R"
        };
        objects.extend([
            (n + 2, format!("<</Type/Page/Parent {} 0 R/Contents {} 0 R{own}{beads}>>", if n == 2 { 6 } else { 2 }, n + 6)),
            (n + 6, stream("", &page(n))),
            (n + 20, photo(&format!("{word} image"))),
            // This form has no resources, so it uses the resources of the page.
            (n + 23, form("", &format!("% {word} form\n/Both Do BT /F{n} 9 Tf 60 60 Td (x) Tj ET"))),
            // This form has the resources of all the pages.
            (n + 26, form("/Resources 20 0 R", &format!("% {word} second form\nq 9 0 0 9 0 0 cm /I{n} Do Q"))),
            (n + 30, format!("<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Comment({word} font)>>")),
            (n + 33, stream("/PatternType 1/PaintType 1/TilingType 1/BBox[0 0 9 9]/XStep 9/YStep 9/Resources 20 0 R", &format!("% {word} pattern\n0 0 5 5 re f"))),
            (n + 36, format!("<</ca 0.5/SMask<</S/Luminosity/G {} 0 R>>>>", n + 39)),
            (n + 39, form("/Group<</S/Transparency/CS/DeviceGray>>/Resources 20 0 R", &format!("% {word} mask\n1 g 0 0 200 200 re f"))),
            (n + 50, format!("<</Type/OCG/Name({word} layer)>>")),
            (n + 53, format!("<</ActualText({word} text)>>")),
        ]);
    }
    objects.push((82, photo("thumbnail")));
    let objects: String = objects
        .iter()
        .map(|(n, text)| format!("{n} 0 obj {text} endobj\n"))
        .collect();
    write(
        folder,
        name,
        format!("%PDF-1.7\n{objects}trailer <</Root 1 0 R>>\n"),
    )
}

fn picture(path: &str, page: i32) -> Vec<u8> {
    let page = PdfDocument::open(path).unwrap().load_page(page).unwrap();
    let size = mupdf::Matrix::new_scale(2.0, 2.0);
    let picture = page
        .to_pixmap(&size, &Colorspace::device_rgb(), false, true)
        .unwrap();
    picture.samples().to_vec()
}

#[test]
fn nothing_of_a_removed_page_stays() {
    use mupdf::pdf::{Encryption, PdfWriteOptions};
    let dir = folder("shared");
    for (inherited, restricted) in [(true, false), (false, false), (true, true)] {
        let mut input = shared(&dir, "x.pdf", inherited);
        if restricted {
            // The new document then starts from the encryption of the input.
            let mut options = PdfWriteOptions::default();
            options
                .set_encryption(Encryption::Aes256)
                .set_owner_password("owner");
            let path = dir.join("restricted.pdf").to_str().unwrap().to_owned();
            let pdf = PdfDocument::open(&input).unwrap();
            pdf.save_with_options(&path, options).unwrap();
            input = path;
        }
        assert!(content(&input).matches("hidden").count() > 15);
        let expected = [picture(&input, 0), picture(&input, 2)];
        assert!(expected[0].iter().any(|value| *value != 255) && expected[0] != expected[1]);
        for (tool, options) in [
            ("remove", &[("pages", "2")][..]),
            ("extract", &[("pages", "1,3")]),
            ("organize", &[("pages", "1,3")]),
            ("split", &[("mode", "ranges"), ("pages", "1,3")]),
        ] {
            let files = run(&dir, tool, &[&input], options).unwrap();
            for file in &files {
                let content = content(file);
                let found: Vec<_> = content
                    .lines()
                    .filter(|line| line.contains("hidden"))
                    .collect();
                assert!(found.is_empty(), "{tool}: {found:#?}");
                assert!(content.contains("DefaultGray"));
            }
            let result = [
                picture(&files[0], 0),
                picture(files.last().unwrap(), if tool == "split" { 0 } else { 1 }),
            ];
            assert!(result == expected, "{tool}");
            assert_eq!(texts(&files[0])[0].lines().next(), Some("page 1"));
            assert_eq!(details(&files[0]).2, ["group.public"]);
            assert!(content(files.last().unwrap()).contains("public label"));
        }
    }
}

#[test]
fn the_log_shows_a_failure_of_a_preview() {
    let dir = folder("preview log");
    let jobs = jobs(&dir);
    let damaged = write(&dir, "private.pdf", "%PDF-1.7\nnothing");
    assert!(jobs.preview(damaged.clone(), 1, None).is_err());
    assert!(jobs.page_count(damaged, None).is_err());
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    assert!(log.contains(r#""tool":"preview""#) && log.contains(r#""tool":"page_count""#));
    assert!(log.contains(r#""cause":""#) && !log.contains("private"));
    let locked = run(
        &dir,
        "protect",
        &[&pdf(&dir, "x.pdf", &["x"])],
        &[("new_password", "1")],
    )
    .unwrap();
    assert!(jobs.page_count(locked[0].clone(), None).is_err());
    assert!(
        !fs::read_to_string(dir.join("logs/jobs.log"))
            .unwrap()
            .contains("password_required")
    );
}

/// The time limit depends on the size of the document. The program of this test needs 3 seconds.
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release build has no RINGUS_MARKITDOWN"
)]
#[test]
fn a_large_document_gets_more_time() {
    let dir = folder("time");
    let script = |name: &str, content: String| {
        let path = write(&dir, name, format!("#!/bin/sh\n{content}\n"));
        fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        path
    };
    let program = script("markitdown", "sleep 3; echo text".into());
    let worker = script(
        "worker",
        format!("RINGUS_MARKITDOWN='{program}' exec '{APP}' \"$@\""),
    );
    let mut jobs = Jobs::new(worker.into());
    jobs.log_dir = dir.join("logs");
    jobs.config_dir = dir.join("config");
    jobs.max_silence = Duration::from_secs(1);
    let small = write(&dir, "small.html", "<html>");
    let large = write(
        &dir,
        "large.html",
        format!("<html>{}", " ".repeat(1_000_000)),
    );
    assert_eq!(
        jobs.run(job("to_markdown", &[&small], &[]), |_| {}),
        Err(ErrorCode::Internal)
    );
    assert!(jobs.run(job("to_markdown", &[&large], &[]), |_| {}).is_ok());
}

/// Another program with the name markitdown is in PATH. The app must not start it.
#[cfg(unix)]
#[test]
fn only_the_included_markitdown_runs() {
    let dir = folder("path");
    let page = write(&dir, "page.html", "<html>");
    for place in ["bin", ".local/bin"] {
        fs::create_dir_all(dir.join(place)).unwrap();
        let program = write(&dir.join(place), "markitdown", "#!/bin/sh\necho old\n");
        fs::set_permissions(
            &program,
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
    }
    let output = app(&dir)
        .args(["to_markdown", &page, "--json"])
        .env("HOME", &dir)
        .env("XDG_DATA_HOME", &dir)
        .env("PATH", dir.join("bin"))
        .output()
        .unwrap();
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("missing_program")
    );
}

/// MuPDF repairs a file when it reads the first damaged object. During the save, the repair deletes all the changes.
#[test]
fn a_damaged_object_does_not_bring_the_removed_pages_back() {
    let dir = folder("late repair");
    let input = pdf(&dir, "x.pdf", &["uno", "dos", "tres"]);
    let correct = run(&dir, "repair", &[&input], &[]).unwrap().remove(0);
    let mut bytes = fs::read(&correct).unwrap();
    let find = |bytes: &[u8], text: &[u8]| bytes.windows(text.len()).position(|part| part == text);
    let table = find(&bytes, b"\nxref\n").unwrap() + 6;
    let table = table + find(&bytes[table..], b"\n").unwrap() + 1;
    // Each line of the table has 20 bytes. Select the content of page 2 and change its position.
    let intact = PdfDocument::open(&correct).unwrap();
    let content = intact
        .find_page(1)
        .unwrap()
        .get_dict("Contents")
        .unwrap()
        .unwrap();
    let line = table + 20 * content.as_indirect().unwrap() as usize;
    bytes[line..line + 10].copy_from_slice(b"0000000003");
    let damaged = write(&dir, "damaged.pdf", bytes);

    assert_eq!(
        texts(&run(&dir, "extract", &[&damaged], &[("pages", "1")]).unwrap()[0]),
        ["uno"]
    );
    assert_eq!(
        texts(&run(&dir, "remove", &[&damaged], &[("pages", "2")]).unwrap()[0]),
        ["uno", "tres"]
    );
    assert_eq!(
        run(&dir, "split", &[&damaged], &[])
            .unwrap()
            .iter()
            .map(|file| texts(file).len())
            .sum::<usize>(),
        3
    );
    let rotated = run(&dir, "rotate", &[&damaged], &[("angle", "180")]).unwrap();
    assert!(pages(&rotated[0]).iter().all(|page| page.1 == 270));
    assert_eq!(
        texts(&run(&dir, "merge", &[&damaged, &damaged], &[]).unwrap()[0]).len(),
        6
    );
}

/// A `null` or a reference to a missing object means that there is no value.
#[test]
fn null_means_no_value() {
    let dir = folder("null");
    let input = write(
        &dir,
        "x.pdf",
        "%PDF-1.7
1 0 obj <</Type/Catalog/Pages 2 0 R/Names null/Outlines 99 0 R/OCProperties<</OCGs[null 99 0 R]/D<</OFF[null]/Order null>>>>/AcroForm<</Fields[null 7 0 R 99 0 R]/CO[null 99 0 R 7 0 R]/DR<</Font null/Encoding 99 0 R>>>>>> endobj
2 0 obj <</Type/Pages/Kids[3 0 R 4 0 R 5 0 R]/Count 3/MediaBox[0 0 200 200]/Resources<</XObject<</A null/B 99 0 R>>/Font<</F 6 0 R/G null>>/Pattern null/Properties 99 0 R>>>> endobj
3 0 obj <</Type/Page/Parent 2 0 R/Contents[null 8 0 R 99 0 R]/Annots[null 99 0 R 7 0 R]>> endobj
4 0 obj <</Type/Page/Parent 2 0 R/Contents null/Annots 99 0 R/Rotate null>> endobj
5 0 obj <</Type/Page/Parent 2 0 R/Contents 99 0 R/Annots null>> endobj
6 0 obj <</Type/Font/Subtype/Type1/BaseFont/Helvetica>> endobj
7 0 obj <</Type/Annot/Subtype/Widget/FT/Tx/T(name)/Rect[0 0 9 9]/P 99 0 R/Parent null/AP<</N null/D 99 0 R/R<</On null>>>>/MK null/A null>> endobj
8 0 obj <</Length 60>> stream
/A Do /B Do /G 9 Tf BT /F 12 Tf 20 100 Td (text) Tj ET      
endstream endobj
trailer <</Root 1 0 R>>\n",
    );
    for (tool, options) in [
        ("remove", &[("pages", "2")][..]),
        ("extract", &[("pages", "1")]),
        ("organize", &[("pages", "2,1")]),
        ("split", &[]),
    ] {
        let mut file = run(&dir, tool, &[&input], options).unwrap().remove(0);
        for _ in 0..2 {
            assert!(texts(&file).contains(&"text".into()), "{tool}");
            assert_eq!(details(&file).2, ["name"], "{tool}");
            // Ringus must also read the file that it writes.
            let all = format!("1-{}", texts(&file).len());
            file = run(&dir, "organize", &[&file], &[("pages", &all)])
                .unwrap()
                .remove(0);
        }
    }
    let merged = run(&dir, "merge", &[&input, &input], &[])
        .unwrap()
        .remove(0);
    assert_eq!(details(&merged).2, ["name", "file6.name"]);
    let files = run(&dir, "remove", &[&merged], &[("pages", "1")]).unwrap();
    assert_eq!(details(&files[0]).2, ["file6.name"]);
}

#[test]
fn a_page_that_is_two_times_in_the_file_has_its_own_fields() {
    let dir = folder("twice");
    // The page of the field "value" is not correct.
    let text = fs::read_to_string(form(&dir, "x.pdf")).unwrap();
    let input = write(
        &dir,
        "x.pdf",
        text.replace("/Rect[9 9 99 99]/P 3 0 R", "/Rect[9 9 99 99]/P 4 0 R"),
    );
    let twice = run(&dir, "organize", &[&input], &[("pages", "1,1,3")])
        .unwrap()
        .remove(0);
    assert_eq!(details(&twice).2, ["value", "value"]);
    assert_eq!(details(&twice).1, [Some(2), Some(2)]);
    let one = run(&dir, "remove", &[&twice], &[("pages", "1")])
        .unwrap()
        .remove(0);
    assert_eq!(
        (texts(&one).len(), details(&one).2),
        (2, vec!["value".to_owned()])
    );
    let form = PdfDocument::open(&one).unwrap().catalog().unwrap();
    let form = form.get_dict("AcroForm").unwrap().unwrap();
    assert_eq!(form.get_dict("Fields").unwrap().unwrap().len().unwrap(), 1);
}

#[test]
fn hidden_layers_stay_hidden_in_a_part_of_a_file() {
    let dir = folder("layers of a part");
    let plain = pdf(&dir, "plain.pdf", &["plain"]);
    for config in [
        "/OFF[7 0 R]/Order[(A)[6 0 R]]",
        "/BaseState/OFF/ON[null 6 0 R]",
    ] {
        let merged = run(
            &dir,
            "merge",
            &[&layers(&dir, "x.pdf", config), &plain],
            &[],
        )
        .unwrap();
        for (pages, expected) in [("1", true), ("2", false)] {
            let file = run(&dir, "extract", &[&merged[0]], &[("pages", pages)])
                .unwrap()
                .remove(0);
            assert_eq!(texts(&file), [if expected { "visible" } else { "plain" }]);
            assert_eq!(content(&file).contains("/OCG"), expected);
        }
    }
}

/// Example: an invoice with its XML file.
#[test]
fn a_new_order_keeps_the_attachments_and_the_title() {
    let dir = folder("order");
    let mut document = PdfDocument::open(&pdf(&dir, "plain.pdf", &["one", "two"])).unwrap();
    let options = mupdf::pdf::EmbeddedFileOptions::new("invoice.xml");
    document
        .add_embedded_file("invoice", b"<total>9</total>", options)
        .unwrap();
    let info = document
        .new_object_from_str("<</Title(My invoice)>>")
        .unwrap();
    let info = document.add_object(&info).unwrap();
    document.trailer().unwrap().dict_put("Info", info).unwrap();
    let language = document.new_string("es").unwrap();
    let mut catalog = document.catalog().unwrap();
    catalog.dict_put("Lang", language).unwrap();
    let input = dir.join("x.pdf").to_str().unwrap().to_owned();
    document.save(&input).unwrap();

    for (tool, pages, stays) in [("organize", "2,1@90", true), ("extract", "2", false)] {
        let file = run(&dir, tool, &[&input], &[("pages", pages)]).unwrap();
        let file = PdfDocument::open(&file[0]).unwrap();
        let title = file.metadata(mupdf::MetadataName::Title);
        assert_eq!(title.is_ok_and(|title| title == "My invoice"), stays);
        assert_eq!(file.embedded_files().unwrap().len(), stays as usize);
        let language = file.catalog().unwrap().get_dict("Lang").unwrap();
        assert_eq!(language.is_some(), stays);
    }
}

#[test]
fn merge_keeps_the_attachments() {
    let dir = folder("attachments");
    let input = pdf(&dir, "plain.pdf", &["one"]);
    let mut document = PdfDocument::open(&input).unwrap();
    let options = mupdf::pdf::EmbeddedFileOptions::new("invoice.xml");
    document
        .add_embedded_file("invoice", b"<total>9</total>", options)
        .unwrap();
    let with_file = dir.join("with file.pdf").to_str().unwrap().to_owned();
    document.save(&with_file).unwrap();
    let merged = run(&dir, "merge", &[&with_file, &input, &with_file], &[]).unwrap();
    let merged = PdfDocument::open(&merged[0]).unwrap();
    let files = merged.embedded_files().unwrap();
    assert_eq!(files.len(), 2);
    for file in files {
        assert_eq!(file.filename.as_deref(), Some("invoice.xml"));
        let data = merged.load_embedded_file(&file.name).unwrap().unwrap();
        assert_eq!(data, b"<total>9</total>");
    }
}

/// EXIF data: the camera, the orientation and a GPS position. All the values contain "Secret" or 12345.
fn exif(orientation: u16) -> Vec<u8> {
    let mut tiff = b"II*\0\x08\0\0\0".to_vec();
    let entry = |tiff: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
        tiff.extend(tag.to_le_bytes());
        tiff.extend(kind.to_le_bytes());
        tiff.extend(count.to_le_bytes());
        tiff.extend(value.to_le_bytes());
    };
    tiff.extend(3_u16.to_le_bytes());
    entry(&mut tiff, 0x010F, 2, 10, 50); // Make
    entry(&mut tiff, 0x0112, 3, 1, orientation.into());
    entry(&mut tiff, 0x8825, 4, 1, 60); // GPS
    tiff.extend(0_u32.to_le_bytes());
    tiff.extend(b"SecretCam\0");
    tiff.extend(2_u16.to_le_bytes());
    entry(&mut tiff, 1, 2, 2, u32::from(b'S'));
    entry(&mut tiff, 2, 5, 3, 90);
    tiff.extend(0_u32.to_le_bytes());
    for (number, divisor) in [(34_u32, 1_u32), (36, 1), (12345, 1000)] {
        tiff.extend(number.to_le_bytes());
        tiff.extend(divisor.to_le_bytes());
    }
    assert_eq!(tiff.len(), 114);
    tiff
}

const SECRETS: [&[u8]; 3] = [b"Secret", b"\x39\x30\0\0\xE8\x03\0\0", b"2019:01:01"];

fn has_secrets(data: &[u8]) -> Option<String> {
    SECRETS.iter().find_map(|secret| {
        data.windows(secret.len())
            .position(|part| part == *secret)
            .map(|place| {
                String::from_utf8_lossy(&data[place.saturating_sub(40)..])
                    .chars()
                    .take(80)
                    .collect()
            })
    })
}

/// A JPEG photo with EXIF (GPS), XMP, IPTC, a comment and data after its end.
fn photo(folder: &Path, name: &str, orientation: u16) -> String {
    let plain = image(folder, &format!("{name}.png"), 64);
    let pixels = mupdf::Image::from_file(&plain)
        .unwrap()
        .to_pixmap()
        .unwrap();
    let path = folder.join(name).to_str().unwrap().to_owned();
    pixels.save_as_jpeg(&path, 90).unwrap();
    let jpeg = fs::read(&path).unwrap();
    let segment = |marker: u8, data: &[u8]| {
        let mut part = vec![0xFF, marker];
        part.extend(u16::try_from(data.len() + 2).unwrap().to_be_bytes());
        part.extend(data);
        part
    };
    let mut result = jpeg[..2].to_vec();
    result.extend(segment(
        0xE1,
        &[b"Exif\0\0".as_slice(), &exif(orientation)].concat(),
    ));
    result.extend(segment(
        0xE1,
        b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta><exif:GPSLatitude>SecretXmp</exif:GPSLatitude><xmp:CreateDate>2019:01:01</xmp:CreateDate></x:xmpmeta>",
    ));
    result.extend(segment(
        0xED,
        b"Photoshop 3.0\08BIM\x04\x04\0\0\0\0\0\x0D\x1C\x02\x50\0\x09SecretBy",
    ));
    result.extend(segment(0xFE, b"SecretComment"));
    result.extend(&jpeg[2..]);
    result.extend(b"SecretTrailer");
    fs::write(&path, result).unwrap();
    path
}

fn crc(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A PNG image with text chunks, XMP, EXIF and a time.
fn png_photo(folder: &Path, name: &str) -> String {
    let path = image(folder, name, 64);
    let png = fs::read(&path).unwrap();
    let chunk = |kind: &[u8], data: &[u8]| {
        let mut part = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
        part.extend(kind);
        part.extend(data);
        part.extend(crc(&[kind, data].concat()).to_be_bytes());
        part
    };
    let mut result = png[..33].to_vec(); // the signature and IHDR
    result.extend(chunk(b"tEXt", b"Author\0SecretAuthor"));
    result.extend(chunk(
        b"iTXt",
        b"XML:com.adobe.xmp\0\0\0\0\0<x:xmpmeta>SecretXmp 2019:01:01</x:xmpmeta>",
    ));
    result.extend(chunk(
        b"zTXt",
        &[&b"Comment\0\0"[..], &zlib(b"SecretCompressed")].concat(),
    ));
    result.extend(chunk(b"eXIf", &exif(6)));
    result.extend(chunk(b"tIME", b"\x07\xE3\x01\x01\0\0\0"));
    result.extend(&png[33..]);
    fs::write(&path, result).unwrap();
    path
}

/// The size of the first page that MuPDF shows. The orientation of a photo changes it.
fn shape(path: &str) -> (i32, i32) {
    let page = mupdf::Document::open(path).unwrap().load_page(0).unwrap();
    let size = page.bounds().unwrap();
    (size.width() as i32, size.height() as i32)
}

fn pixels(path: &str) -> Vec<u8> {
    mupdf::Image::from_file(path)
        .unwrap()
        .to_pixmap()
        .unwrap()
        .samples()
        .to_vec()
}

#[test]
fn clean_removes_the_metadata_of_photos() {
    let dir = folder("clean photos");
    let jpeg = photo(&dir, "photo.jpg", 6);
    let png = png_photo(&dir, "picture.png");
    assert!(has_secrets(&fs::read(&jpeg).unwrap()).is_some());
    assert!(has_secrets(&fs::read(&png).unwrap()).is_some());
    let files = run(&dir, "clean", &[&jpeg, &png], &[]).unwrap();
    assert!(files[0].ends_with("photo-cleaned.jpg") && files[1].ends_with("picture-cleaned.png"));
    let cleaned = fs::read(&files[1]).unwrap();
    for kind in [&b"zTXt"[..], b"tEXt", b"iTXt", b"tIME"] {
        assert!(!cleaned.windows(4).any(|part| part == kind));
    }
    // A PNG with damaged pixel data fails. A viewer could not show the result.
    let mut damaged = fs::read(&png).unwrap();
    let data = damaged.windows(4).position(|part| part == b"IDAT").unwrap() + 4;
    let length = u32::from_be_bytes(damaged[data - 8..data - 4].try_into().unwrap()) as usize;
    for byte in &mut damaged[data + 2..data + length] {
        *byte = 0xAA;
    }
    let crc_at = data + length;
    let sum = crc(&damaged[data - 4..crc_at]);
    damaged[crc_at..crc_at + 4].copy_from_slice(&sum.to_be_bytes());
    let damaged = write(&dir, "damaged.png", damaged);
    assert_eq!(
        run(&dir, "clean", &[&damaged], &[]),
        Err(ErrorCode::DamagedFile)
    );
    for (input, output) in [&jpeg, &png].iter().zip(&files) {
        let data = fs::read(output).unwrap();
        assert_eq!(has_secrets(&data), None, "{output}");
        // The same pixels, without a new encoding, and the photo does not turn.
        assert_eq!(pixels(output), pixels(input));
        assert_eq!(shape(output), shape(input));
    }
    assert_eq!(shape(&jpeg), (48, 48)); // 96 pixels are 72 points
    // The orientation stays: a wide photo that the camera turned is high.
    let wide = dir.join("wide.png").to_str().unwrap().to_owned();
    Pixmap::new_with_w_h(&Colorspace::device_rgb(), 40, 20, false)
        .unwrap()
        .save_as(&wide, ImageFormat::PNG)
        .unwrap();
    let pixmap = mupdf::Image::from_file(&wide).unwrap().to_pixmap().unwrap();
    let turned = dir.join("turned.jpg").to_str().unwrap().to_owned();
    pixmap.save_as_jpeg(&turned, 90).unwrap();
    let mut data = fs::read(&turned).unwrap();
    let mut app1 = vec![0xFF, 0xE1, 0, 6 + 114 + 2];
    app1.extend(b"Exif\0\0");
    app1.extend(exif(6));
    data.splice(2..2, app1);
    fs::write(&turned, data).unwrap();
    let cleaned = run(&dir, "clean", &[&turned], &[]).unwrap().remove(0);
    assert_eq!((shape(&turned), shape(&cleaned)), ((15, 30), (15, 30)));
    // The preview of a photo: one page, 240 pixels wide, with the orientation of the photo.
    let previews = jobs(&dir);
    let picture = previews.preview(turned.clone(), 1, None).unwrap();
    let preview = mupdf::Image::from_bytes(&picture).unwrap();
    assert_eq!((preview.width(), preview.height()), (240, 480));
    assert_eq!(
        previews.preview(turned.clone(), 2, None),
        Err(ErrorCode::InvalidOption)
    );
    assert_eq!(
        previews
            .preview(png_photo(&dir, "p.png"), 1, None)
            .map(|data| mupdf::Image::from_bytes(&data).unwrap().width()),
        Ok(240)
    );
    assert!(has_secrets(&fs::read(&cleaned).unwrap()).is_none());

    let gif = write(&dir, "x.gif", b"GIF89a\x01\0\x01\0\0\0\0;");
    // inspect and the rings offer clean only for the types that it cleans.
    let jobs = jobs(&dir);
    let only = Ring {
        id: String::new(),
        command: String::new(),
        name: "Only clean".into(),
        steps: vec![Step {
            tool: "clean".into(),
            options: HashMap::new(),
        }],
    };
    let only = jobs.save_ring(only).unwrap().id;
    let found = jobs.inspect(vec![gif.clone()]).unwrap();
    assert!(!found.tools.contains(&"clean") && !ring_ids(&found.rings).contains(&only));
    let found = jobs.inspect(vec![jpeg.clone(), png.clone()]).unwrap();
    assert!(found.tools.contains(&"clean") && ring_ids(&found.rings).contains(&only));
    assert!(
        !jobs
            .inspect(vec![gif.clone(), png.clone()])
            .unwrap()
            .tools
            .contains(&"clean")
    );
    assert_eq!(
        run(&dir, "clean", &[&gif], &[]),
        Err(ErrorCode::UnsupportedFile)
    );
    assert!(is_clean(&dir));
}

/// A JPEG 2000 file of 4 x 4 gray pixels that OpenJPEG 2.5.4 made (opj_compress -n 1). It has a comment.
const JP2: &str = "0000000c6a5020200d0a870a00000014667479706a703220000000006a7032200000002d6a703268000000166968647200000004000000040001070700000000000f636f6c7201000000000011000000946a703263ff4fff510029000000000004000000040000000000000000000000040000000400000000000000000001070101ff52000c00000001000004040001ff5c00044040ff640025000143726561746564206279204f70656e4a5045472076657273696f6e20322e352e34ff90000a0000000000220001ff93df8088120bd59a96d699e8b31bf9d838f454bd9fffd9";

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

/// A PDF with metadata in the document, the page, an image, a comment and the history of the file.
fn tracked(folder: &Path, name: &str) -> String {
    let jpeg = fs::read(photo(folder, "inside.jpg", 1)).unwrap();
    let stream = |dict: &str, data: &[u8]| {
        let mut part = format!("<<{dict}/Length {}>> stream\n", data.len()).into_bytes();
        part.extend(data);
        part.extend(b"\nendstream");
        part
    };
    let xmp = |text: &str| {
        stream(
            "/Type/Metadata/Subtype/XML",
            format!("<x:xmpmeta>{text}</x:xmpmeta>").as_bytes(),
        )
    };
    // A real JPEG 2000 image (4 x 4 gray, made with OpenJPEG, which writes a comment), with metadata boxes.
    let real = hex(JP2);
    let jpx = [
        &real[..77],
        b"\0\0\0\x18xml <x>SecretJpx</x>",
        b"\0\0\0\x1CuuidSecretUuid0123456789",
        &real[77..],
    ]
    .concat();
    let objects: [(i32, Vec<u8>); 22] = [
        (1, b"<</Type/Catalog/Pages 2 0 R/Metadata 6 0 R/PieceInfo<</Secret<</Private(SecretPiece)/LastModified(D:20190101)>>>>/AcroForm<</Fields[12 0 R]>>/Names<</EmbeddedFiles<</Names[(a.txt) 16 0 R]>>>>>>".to_vec()),
        (2, b"<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 200 200]>>".to_vec()),
        (3, b"<</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources 19 0 R/Metadata 7 0 R/Thumb 9 0 R/LastModified(D:20190101SecretPage)/PieceInfo<</A<</Private(SecretPagePiece)>>>>/Annots[10 0 R 12 0 R 18 0 R]>>".to_vec()),
        (4, stream("", b"q 64 0 0 64 0 100 cm /Im Do Q q 32 0 0 32 64 100 cm /Im2 Do Q q 32 0 0 32 96 100 cm /Im3 Do Q q 20 0 0 20 150 150 cm /Thumb Do Q q 20 0 0 20 120 150 cm /Im4 Do Q /Sp cs 0.5 scn 150 20 10 10 re f BT /F 12 Tf 5 50 Td (visible) Tj ET BT /Metadata 12 Tf 5 20 Td (more) Tj ET q 10 0 0 10 170 20 cm BI /W 2 /H 1 /CS /G /BPC 8 ID \x20\xE0 EI Q")),
        (5, b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_vec()),
        (6, xmp("SecretDocXmp 2019:01:01")),
        (7, xmp("SecretPageXmp")),
        (8, stream("/Type/XObject/Subtype/Image/Width 64/Height 64/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter/DCTDecode/Metadata 11 0 R", &jpeg)),
        (9, stream("/Width 6/Height 1/ColorSpace/DeviceGray/BitsPerComponent 8", b"Secret")),
        (10, b"<</Type/Annot/Subtype/Text/Rect[100 100 120 120]/T(SecretAnnotAuthor)/M(D:20190101)/CreationDate(D:20190101)/NM(SecretNM)/Subj(SecretSubject)/Popup 18 0 R/Contents(a note)>>".to_vec()),
        (11, xmp("SecretImageXmp")),
        (12, b"<</Type/Annot/Subtype/Widget/FT/Tx/T(field)/V(value)/Rect[0 0 50 20]/P 3 0 R>>".to_vec()),
        (13, stream("/Type/XObject/Subtype/Image/Width 64/Height 64/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter[/DCTDecode]", &jpeg)),
        (14, stream("/Type/XObject/Subtype/Image/Width 64/Height 64/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter[/FlateDecode/DCTDecode]", &zlib(&jpeg))),
        (15, stream("/Type/XObject/Subtype/Image/Width 4/Height 4/ColorSpace/DeviceGray/BitsPerComponent 8/Filter/JPXDecode", &jpx)),
        (16, b"<</Type/Filespec/F(a.txt)/UF(a.txt)/Desc(the list)/EF<</F 17 0 R>>>>".to_vec()),
        (17, stream("/Type/EmbeddedFile/Params<</Size 4/CreationDate(D:20190101SecretFileDate)/ModDate(D:20190101SecretFileDate)>>", b"data")),
        (19, b"<</Font 21 0 R/XObject 22 0 R/ColorSpace<</Sp[/Separation/Spot/DeviceGray 23 0 R]>>>>".to_vec()),
        // The tint transform of a color space: data, not content. Its bytes stay, also "BI".
        (23, stream("/FunctionType 0/Domain[0 1]/Range[0 1]/Size[2]/BitsPerSample 8", b"BI x")),
        (21, b"<</F 5 0 R/Metadata 5 0 R>>".to_vec()),
        (22, b"<</Im 8 0 R/Im2 13 0 R/Im3 14 0 R/Im4 15 0 R/Thumb 13 0 R>>".to_vec()),
        (18, b"<</Type/Annot/Subtype/Popup/Rect[120 120 180 180]/T(SecretPopupAuthor)/Parent 10 0 R>>".to_vec()),
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    for (number, object) in objects {
        pdf.extend(format!("{number} 0 obj ").bytes());
        pdf.extend(object);
        pdf.extend(b" endobj\n");
    }
    pdf.extend(b"20 0 obj <</Producer(SecretProducer)/Author(SecretAuthor)/CreationDate(D:20190101)>> endobj\n");
    pdf.extend(b"trailer <</Root 1 0 R/Info 20 0 R/ID[<5365637265744944><5365637265744944>]>>\n");
    let path = folder.join(name);
    fs::write(&path, pdf).unwrap();
    path.to_str().unwrap().into()
}

/// Zlib data without compression (stored blocks), for a Flate filter.
fn zlib(data: &[u8]) -> Vec<u8> {
    let mut result = vec![0x78, 0x01];
    let chunks: Vec<_> = data.chunks(65_535).collect();
    for (index, chunk) in chunks.iter().enumerate() {
        result.push(u8::from(index + 1 == chunks.len()));
        let length = chunk.len() as u16;
        result.extend(length.to_le_bytes());
        result.extend((!length).to_le_bytes());
        result.extend(*chunk);
    }
    let (mut a, mut b) = (1_u32, 0_u32);
    for byte in data {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    result.extend((b << 16 | a).to_be_bytes());
    result
}

#[test]
fn a_jpeg_that_clean_cannot_read_stops_the_job() {
    let dir = folder("clean fails");
    let text = fs::read_to_string(pdf(&dir, "x.pdf", &["uno"])).unwrap();
    let image = "99 0 obj <</Type/XObject/Subtype/Image/Width 1/Height 1/ColorSpace/DeviceGray/BitsPerComponent 8/Filter/DCTDecode/Length 13>> stream\nSecret no JPEG\nendstream endobj\n";
    let text = text
        .replace(
            "/Font<</F 5 0 R>>",
            "/Font<</F 5 0 R>>/XObject<</Im 99 0 R>>",
        )
        .replace("trailer", &format!("{image}trailer"));
    let input = write(&dir, "x.pdf", text);
    assert_eq!(
        run(&dir, "clean", &[&input], &[]),
        Err(ErrorCode::DamagedFile)
    );
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    assert!(log.contains("image metadata"), "{log}");
    // A very large photo.
    let large = dir.join("large.jpg");
    fs::write(&large, b"\xFF\xD8\xFF\xE0").unwrap();
    fs::File::options()
        .write(true)
        .open(&large)
        .unwrap()
        .set_len(200 << 20 | 1)
        .unwrap();
    let large = large.to_str().unwrap().to_owned();
    assert_eq!(
        run(&dir, "clean", &[&large], &[]),
        Err(ErrorCode::FileTooLarge)
    );
    fs::remove_file(&large).unwrap();
    assert!(is_clean(&dir));
}

/// A page that draws an inline image in its content, in a form, in a Type 3 letter and in two appearances.
fn inline_pdf(folder: &Path, name: &str, image: &[u8], page_keys: &str) -> String {
    let stream = |dict: &str, data: &[u8]| {
        let mut part = format!("<<{dict}/Length {}>> stream\n", data.len()).into_bytes();
        part.extend(data);
        part.extend(b"\nendstream");
        part
    };
    let draw = |x: u32| [format!("q 40 0 0 40 {x} 10 cm ").as_bytes(), image, b" Q"].concat();
    let page = [
        &draw(10)[..],
        b" q /Fm Do Q BT /T3 1 Tf 100 10 Td (a) Tj ET",
    ]
    .concat();
    let letter = [&b"1000 0 d0 q 1000 0 0 1000 0 0 cm "[..], image, b" Q"].concat();
    let objects: Vec<(i32, Vec<u8>)> = vec![
        // A field that no page shows, and a hidden page (template): they are not drawn, but they have content.
        (1, b"<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[8 0 R 11 0 R]>>/Names<</Templates<</Names[(t) 12 0 R]>>>>>>".to_vec()),
        (2, b"<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 200 200]>>".to_vec()),
        (11, b"<</Type/Annot/Subtype/Widget/FT/Tx/T(hidden)/Rect[0 0 40 40]/AP<</N 13 0 R>>>>".to_vec()),
        (12, b"<</Type/Template/MediaBox[0 0 200 200]/Contents 14 0 R>>".to_vec()),
        (13, stream("/BBox[0 0 40 40]", image)),
        (14, stream("", &draw(10))),
        (3, b"<</Type/Page/Parent 2 0 R/Contents 4 0 R/Annots[7 0 R 8 0 R]/Resources<</XObject<</Fm 5 0 R>>/Font<</T3<</Type/Font/Subtype/Type3/FontBBox[0 0 1000 1000]/FontMatrix[0.04 0 0 0.04 0 0]/CharProcs<</a 6 0 R>>/Encoding<</Type/Encoding/Differences[97/a]>>/FirstChar 97/LastChar 97/Widths[1000]/Resources<<>>>>>>>>>>".to_vec()),
        (4, stream(page_keys, &page)),
        (5, stream("/Type/XObject/Subtype/Form/BBox[0 0 200 200]", &draw(55))),
        (6, stream("", &letter)),
        (7, b"<</Type/Annot/Subtype/Square/Rect[150 10 190 50]/AP<</N 9 0 R>>>>".to_vec()),
        (8, b"<</Type/Annot/Subtype/Widget/FT/Btn/T(box)/Rect[150 60 190 100]/AS/On/AP<</N<</On 10 0 R/Off 10 0 R>>>>>>".to_vec()),
        (9, stream("/BBox[0 0 40 40]", &[&b"q 40 0 0 40 0 0 cm "[..], image, b" Q"].concat())),
        (10, stream("/Type/XObject/Subtype/Form/BBox[0 0 40 40]", &[&b"q 40 0 0 40 0 0 cm "[..], image, b" Q"].concat())),
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    for (number, object) in objects {
        pdf.extend(format!("{number} 0 obj ").bytes());
        pdf.extend(object);
        pdf.extend(b" endobj\n");
    }
    pdf.extend(b"trailer <</Root 1 0 R>>\n");
    write(folder, name, pdf)
}

/// MuPDF reads each content stream and writes it again. Each inline image gets new data from its pixels,
/// so no EXIF, XMP or other data of the original stays, in all the places of a page.
#[test]
fn clean_writes_inline_images_again() {
    let dir = folder("clean inline");
    let jpeg = fs::read(photo(&dir, "inline.jpg", 1)).unwrap();
    let image = |dictionary: &str| {
        [
            format!("BI /W 64 /H 64 /CS /RGB /BPC 8 {dictionary} ID ").as_bytes(),
            &jpeg,
            b" EI",
        ]
        .concat()
    };
    let gray = b"BI /W 8 /H 1 /CS /G /BPC 8 ID \x00\x20\x45\x49\x20\x28\x01\x02 EI ";
    let cases = [
        ("jpeg", image("/F /DCT"), ""),
        ("tricky", [&gray[..], &image("/F /DCT")].concat(), ""),
        ("keys", image("/Filter /FlateDecode /F /DCT"), ""),
        ("length", image("/F /DCT /L 3"), ""),
        // A stream dictionary with /N or /Length1 is still content.
        ("skip", image("/F /DCT"), "/N 3/Length1 9"),
        (
            "no filter",
            b"BI /W 2 /H 1 /CS /G /BPC 8 ID \x20\xE0 EI".to_vec(),
            "",
        ),
    ];
    for (name, image, keys) in cases {
        let input = inline_pdf(&dir, &format!("{name}.pdf"), &image, keys);
        let result = run(&dir, "clean", &[&input], &[]);
        // A /L that cuts the data: MuPDF reads the data of DCT to its end, and gives the image new data.
        let files = result.unwrap();
        let found = content(&files[0]);
        assert_eq!(has_secrets(found.as_bytes()), None, "{name}: {found}");
        assert!(!found.contains("/DCT") && !found.contains("JFIF"), "{name}");
        // The hidden page (template) and the appearance of the field that no page shows stay.
        assert!(found.contains("/Templates"), "{name}");
        assert_eq!(
            found.matches("/AP").count(),
            content(&input).matches("/AP").count(),
            "{name}"
        );
        assert_eq!(picture(&files[0], 0), picture(&input, 0), "{name}");
    }
    assert!(is_clean(&dir));
}

/// A page with a simple content, and extra objects. `extra` adds keys to the catalog, the page and its resources.
fn small_pdf(folder: &Path, name: &str, keys: [&str; 3], objects: &[(i32, Vec<u8>)]) -> String {
    let [catalog, page, resources] = keys;
    let mut pdf = format!(
        "%PDF-1.7\n1 0 obj <</Type/Catalog/Pages 2 0 R{catalog}>> endobj\n2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 200 200]>> endobj\n3 0 obj <</Type/Page/Parent 2 0 R/Contents 4 0 R{page}/Resources<<{resources}>>>> endobj\n4 0 obj <</Length 10>> stream\n0 0 9 9 re\nendstream endobj\n"
    )
    .into_bytes();
    for (number, object) in objects {
        pdf.extend(format!("{number} 0 obj ").bytes());
        pdf.extend(object);
        pdf.extend(b" endobj\n");
    }
    pdf.extend(b"trailer <</Root 1 0 R>>\n");
    write(folder, name, pdf)
}

fn form_stream(content: &[u8]) -> Vec<u8> {
    let mut part = format!(
        "<</Type/XObject/Subtype/Form/BBox[0 0 40 40]/Length {}>> stream\n",
        content.len()
    )
    .into_bytes();
    part.extend(content);
    part.extend(b"\nendstream");
    part
}

/// Content that no page draws still goes into the file. MuPDF writes it again too, so no EXIF stays.
/// Bytes after syntax errors, which MuPDF does not read, do not stay either.
#[test]
fn clean_finds_inline_images_that_no_page_draws() {
    let dir = folder("clean unreached");
    let jpeg = fs::read(photo(&dir, "inline.jpg", 1)).unwrap();
    let image = [
        &b"q 40 0 0 40 0 0 cm BI /W 64 /H 64 /CS /RGB /BPC 8 /F /DCT ID "[..],
        &jpeg,
        b" EI Q",
    ]
    .concat();
    let glyphs = "/Type/Font/Subtype/Type3/FontBBox[0 0 1 1]/FontMatrix[1 0 0 1 0 0]/CharProcs<</a 10 0 R/b 11 0 R>>/Encoding<</Differences[97/a/b]>>/FirstChar 97/LastChar 98/Widths[1 1]";
    type Case<'a> = (&'a str, [&'a str; 3], Vec<(i32, Vec<u8>)>);
    let errors = [&b"q "[..], &b"1 ) foo ] bar\n".repeat(200), &image].concat();
    let cases: [Case; 14] = [
        // The icon of a button.
        ("icon", ["", "/Annots[12 0 R]", ""], vec![
            (12, b"<</Type/Annot/Subtype/Widget/FT/Btn/Ff 65536/T(b)/Rect[0 0 40 40]/MK<</I 10 0 R>>>>".to_vec()),
            (10, form_stream(&image)),
        ]),
        // A letter of a Type 3 font that no text uses.
        ("glyph", ["", "/Contents[4 0 R 13 0 R]", &format!("/Font<</T3<<{glyphs}>>>>")], vec![
            (13, b"<</Length 32>> stream\nBT /T3 9 Tf 0 0 Td (a) Tj ET   \nendstream".to_vec()),
            (10, form_stream(b"1 0 d0")),
            (11, form_stream(&image)),
        ]),
        // A soft mask in a graphics state that no content uses.
        ("mask", ["", "", "/ExtGState<</G0<</SMask<</S/Luminosity/G 10 0 R>>>>>>"], vec![(10, form_stream(&image))]),
        // A stream that an unknown key of the catalog references.
        ("unknown", ["/Extra 10 0 R", "", ""], vec![(10, form_stream(&image))]),
        // The content of a page outside the page tree: an action opens it.
        ("orphan", ["/OpenAction[21 0 R/Fit]", "", ""], vec![
            (21, b"<</Type/Page/MediaBox[0 0 50 50]/Resources<<>>/Contents 10 0 R>>".to_vec()),
            (10, form_stream(&image)),
        ]),
        // Links: MuPDF does not load them, but their appearances are content. One is direct.
        ("links", ["", "/Annots[12 0 R <</Type/Annot/Subtype/Link/Rect[50 0 90 40]/AP<</N 11 0 R>>>>]", ""], vec![
            (12, b"<</Type/Annot/Subtype/Link/Rect[0 0 40 40]/AP<</N 10 0 R>>>>".to_vec()),
            (10, form_stream(&image)),
            (11, form_stream(&image)),
        ]),
        // Forms in the resources of the form fields with names of data keys: the name is not a role.
        ("names", ["/AcroForm<</Fields[]/DR<</XObject<</Image 10 0 R/D 11 0 R>>>>>>", "", ""], vec![
            (10, form_stream(&image)),
            (11, form_stream(&image)),
        ]),
        // /Annots as one dictionary, not an array: MuPDF does not load it.
        ("annots", ["", "/Annots 12 0 R", ""], vec![
            (12, b"<</Type/Annot/Subtype/Square/Rect[0 0 40 40]/AP<</N 10 0 R>>>>".to_vec()),
            (10, form_stream(&image)),
        ]),
        // An indirect dictionary of resources: its names are not roles either.
        ("indirect names", ["/AcroForm<</Fields[]/DR<</XObject 9 0 R>>>>", "", ""], vec![
            (9, b"<</D 10 0 R>>".to_vec()),
            (10, form_stream(&image)),
        ]),
        // An indirect /AP of a link, with /D: an appearance, not data.
        ("indirect appearance", ["", "/Annots[12 0 R]", ""], vec![
            (12, b"<</Type/Annot/Subtype/Link/Rect[0 0 40 40]/AP 9 0 R>>".to_vec()),
            (9, b"<</N 10 0 R/D 10 0 R>>".to_vec()),
            (10, form_stream(&image)),
        ]),
        // Raw data with bytes after it, also with an ASCIIHex filter: MuPDF writes only the pixels.
        ("trailing", ["", "/Annots[12 0 R]", ""], vec![
            (12, b"<</Type/Annot/Subtype/Square/Rect[0 0 40 40]/AP<</N 10 0 R>>>>".to_vec()),
            (10, form_stream(b"q 40 0 0 40 0 0 cm BI /W 2 /H 1 /CS /G /BPC 8 ID \x20\xE0SecretTrailing EI Q q 40 0 0 40 0 0 cm BI /W 2 /H 1 /CS /G /BPC 8 /F /AHx ID 20E0>SecretTrailing EI Q")),
        ]),
        // Color spaces that the writer cannot name: the pixels go to RGB.
        ("calibrated", ["", "/Annots[12 0 R]", ""], vec![
            (12, b"<</Type/Annot/Subtype/Square/Rect[0 0 40 40]/AP<</N 10 0 R>>>>".to_vec()),
            (10, form_stream(b"q 40 0 0 20 0 0 cm BI /W 2 /H 2 /CS [/CalRGB<</WhitePoint[0.9505 1 1.089]>>] /BPC 8 ID \xFF\x00\x00\x00\x80\xFF\x00\xFF\x00\xFF\xFF\x00 EI Q q 40 0 0 20 0 20 cm BI /W 2 /H 2 /CS [/Lab<</WhitePoint[0.9505 1 1.089]/Range[-100 100 -100 100]>>] /BPC 8 ID \x80\x80\x80\x40\xC0\x40\xC0\x20\x20\x20\x60\xE0 EI Q")),
        ]),
        ("resources", ["/AcroForm<</Fields[]/DR<</XObject<</Fm 10 0 R>>>>>>", "", ""], vec![(10, form_stream(&image))]),
        // Many syntax errors before the image: MuPDF stops to read the stream, other readers can go on.
        ("errors", ["", "/Annots[12 0 R]", ""], vec![
            (12, b"<</Type/Annot/Subtype/Square/Rect[0 0 40 40]/AP<</N 10 0 R>>>>".to_vec()),
            (10, form_stream(&errors)),
        ]),
    ];
    for (name, keys, objects) in cases {
        let input = small_pdf(&dir, &format!("{name}.pdf"), keys, &objects);
        assert!(name == "calibrated" || has_secrets(&fs::read(&input).unwrap()).is_some());
        let files = run(&dir, "clean", &[&input], &[]).unwrap();
        let found = content(&files[0]);
        assert_eq!(has_secrets(found.as_bytes()), None, "{name}: {found}");
        assert!(
            !found.contains("SecretTrailing") && !found.contains("/CS//"),
            "{name}"
        );
        // The second pass adds no /Annots to a page without comments.
        assert_eq!(
            found.contains("/Annots"),
            content(&input).contains("/Annots"),
            "{name}"
        );
        // Appearances stay, and the page looks the same.
        assert_eq!(
            found.matches("/AP").count(),
            content(&input).matches("/AP").count(),
            "{name}"
        );
        assert_eq!(picture(&files[0], 0), picture(&input, 0), "{name}");
    }
    // A very large inline image (20000 x 20000): over the limit of one image.
    let large = [
        &b"q BI /W 20000 /H 20000 /CS /RGB /BPC 8 /F /DCT ID "[..],
        &jpeg,
        b" EI Q",
    ]
    .concat();
    let input = small_pdf(
        &dir,
        "large.pdf",
        ["", "/Annots[12 0 R]", ""],
        &[
            (
                12,
                b"<</Type/Annot/Subtype/Square/Rect[0 0 40 40]/AP<</N 10 0 R>>>>".to_vec(),
            ),
            (10, form_stream(&large)),
        ],
    );
    assert_eq!(
        run(&dir, "clean", &[&input], &[]),
        Err(ErrorCode::FileTooLarge)
    );
    // An indexed inline image gets its base color space.
    let indexed =
        b"q 40 0 0 40 0 0 cm BI /W 2 /H 1 /CS [/I /RGB 1 <FF000000FF00>] /BPC 8 ID \x00\x01 EI Q"
            .to_vec();
    let input = small_pdf(
        &dir,
        "indexed.pdf",
        ["", "/Annots[12 0 R]", ""],
        &[
            (
                12,
                b"<</Type/Annot/Subtype/Square/Rect[0 0 40 40]/AP<</N 10 0 R>>>>".to_vec(),
            ),
            (10, form_stream(&indexed)),
        ],
    );
    let file = run(&dir, "clean", &[&input], &[]).unwrap().remove(0);
    assert_eq!(picture(&file, 0), picture(&input, 0));
    // The last check finds EXIF in a stream of data, here a font file: the job stops, and no file stays.
    let font = small_pdf(
        &dir,
        "font.pdf",
        ["/Extra<</FontFile2 10 0 R>>", "", ""],
        &[(10, form_stream(&jpeg))],
    );
    assert_eq!(
        run(&dir, "clean", &[&font], &[]),
        Err(ErrorCode::UnsupportedFile)
    );
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    assert!(
        log.lines().last().unwrap().contains("metadata after clean"),
        "{log}"
    );
    assert!(!dir.join("font-cleaned.pdf").exists());
    // MuPDF names inline images "<inline>". An XObject with this name stops the job.
    let named = small_pdf(
        &dir,
        "named.pdf",
        ["", "", "/XObject<</#3Cinline#3E 10 0 R>>"],
        &[(10, form_stream(b"0 0 1 1 re f"))],
    );
    assert_eq!(
        run(&dir, "clean", &[&named], &[]),
        Err(ErrorCode::UnsupportedFile)
    );
    // A JPEG image mask cannot get new data: the job stops.
    let mask = [
        &b"q 40 0 0 40 0 0 cm BI /W 64 /H 64 /IM true /F /DCT ID "[..],
        &jpeg,
        b" EI Q",
    ]
    .concat();
    let masked = small_pdf(
        &dir,
        "mask.pdf",
        ["", "/Annots[12 0 R]", ""],
        &[
            (
                12,
                b"<</Type/Annot/Subtype/Square/Rect[0 0 40 40]/AP<</N 10 0 R>>>>".to_vec(),
            ),
            (10, form_stream(&mask)),
        ],
    );
    assert_eq!(
        run(&dir, "clean", &[&masked], &[]),
        Err(ErrorCode::UnsupportedFile)
    );
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    assert!(
        log.lines().last().unwrap().contains("JPEG image mask"),
        "{log}"
    );
    // A file with restrictions keeps them.
    let restricted = run(
        &dir,
        "restrict",
        &[&input],
        &[("print", "yes"), ("owner_password", "o")],
    )
    .unwrap()
    .remove(0);
    let file = run(&dir, "clean", &[&restricted], &[]).unwrap().remove(0);
    let (before, mut after) = (
        PdfDocument::open(&restricted).unwrap(),
        PdfDocument::open(&file).unwrap(),
    );
    assert!(!after.needs_password().unwrap());
    assert_eq!(after.permissions().bits(), before.permissions().bits());
    assert!(after.authenticate("o").unwrap() && after.permissions().is_all());
    assert!(is_clean(&dir));
}

fn data_stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut part = format!("<<{dict}/Length {}>> stream\n", data.len()).into_bytes();
    part.extend(data);
    part.extend(b"\nendstream");
    part
}

/// Streams of data keep their exact bytes: MuPDF must not write them again as content.
#[test]
fn clean_keeps_the_streams_of_data() {
    let dir = folder("clean data");
    let gray = zlib(&[0x40, 0xC0, 0xC0, 0x40]);
    let objects: Vec<(i32, Vec<u8>)> = vec![
        (1, b"<</Type/Catalog/Pages 2 0 R/OutputIntents[<</Type/OutputIntent/S/GTS_PDFA1/OutputConditionIdentifier(x)/DestOutputProfile 31 0 R>>]/DSS<</Certs[34 0 R]>>>>".to_vec()),
        (2, b"<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 200 200]>>".to_vec()),
        (3, b"<</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</XObject<</Im 30 0 R>>/Font<</F 35 0 R>>/ColorSpace<</C 33 0 R>>/ExtGState<</G<</HT 36 0 R>>>>>>>>".to_vec()),
        (4, data_stream("", b"q /G gs 40 0 0 40 10 10 cm /Im Do Q /C cs 0.2 0.4 0.6 sc 60 10 20 20 re f BT /F 12 Tf 10 100 Td (text) Tj ET")),
        (30, data_stream("/Type/XObject/Subtype/Image/Width 2/Height 2/ColorSpace/DeviceGray/BitsPerComponent 8/Filter/FlateDecode/DecodeParms<</JBIG2Globals 32 0 R>>", &gray)),
        (31, data_stream("/N 3", b"OUTPUT-PROFILE BI x")),
        (32, data_stream("", b"JBIG2-GLOBALS BI x")),
        (33, b"[/ICCBased 37 0 R]".to_vec()),
        (34, data_stream("", b"CERTIFICATE BI x")),
        (35, b"<</Type/Font/Subtype/TrueType/BaseFont/X/FirstChar 32/LastChar 126/Widths[]/FontDescriptor<</Type/FontDescriptor/FontName/X/Flags 32/FontBBox[0 0 1000 1000]/ItalicAngle 0/Ascent 800/Descent -200/CapHeight 700/StemV 80/FontFile2 38 0 R>>>>".to_vec()),
        (36, data_stream("/Type/Halftone/HalftoneType 6/Width 2/Height 2", b"HT BI")),
        (37, data_stream("/N 3/Alternate/DeviceRGB", b"ICC-PROFILE BI x")),
        (38, data_stream("/Length1 16", b"TRUETYPE BI x ID")),
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    for (number, object) in &objects {
        pdf.extend(format!("{number} 0 obj ").bytes());
        pdf.extend(object);
        pdf.extend(b" endobj\n");
    }
    pdf.extend(b"trailer <</Root 1 0 R>>\n");
    let input = write(&dir, "data.pdf", pdf);
    let file = run(&dir, "clean", &[&input], &[]).unwrap().remove(0);
    let found = content(&file);
    for marker in [
        "OUTPUT-PROFILE BI x",
        "JBIG2-GLOBALS BI x",
        "CERTIFICATE BI x",
        "HT BI",
        "ICC-PROFILE BI x",
        "TRUETYPE BI x ID",
    ] {
        assert!(found.contains(marker), "{marker}");
    }
    assert_eq!(picture(&file, 0), picture(&input, 0));
}

/// Two pages whose resources give the name /Im0 to different images (red and blue). `extra` adds the
/// objects that the two pages share, and `keys` adds keys to the two pages.
fn two_contexts(folder: &Path, name: &str, keys: [&str; 2], extra: &[(i32, Vec<u8>)]) -> String {
    let image = |rgb: &[u8]| {
        data_stream(
            "/Type/XObject/Subtype/Image/Width 1/Height 1/ColorSpace/DeviceRGB/BitsPerComponent 8",
            rgb,
        )
    };
    let mut objects: Vec<(i32, Vec<u8>)> = vec![
        (1, b"<</Type/Catalog/Pages 2 0 R>>".to_vec()),
        (2, b"<</Type/Pages/Kids[3 0 R 10 0 R]/Count 2/MediaBox[0 0 200 200]>>".to_vec()),
        (
            3,
            format!("<</Type/Page/Parent 2 0 R/Contents 4 0 R{}/Resources<</XObject<</Fm 5 0 R/Im0 6 0 R>>>>>>", keys[0]).into_bytes(),
        ),
        (
            10,
            format!("<</Type/Page/Parent 2 0 R/Contents 4 0 R{}/Resources<</XObject<</Fm 5 0 R/Im0 11 0 R>>>>>>", keys[1]).into_bytes(),
        ),
        (4, data_stream("", b"q 2 0 0 2 10 10 cm /Fm Do Q")),
        (6, image(b"\xFF\0\0")),
        (11, image(b"\0\0\xFF")),
    ];
    objects.extend(extra.iter().cloned());
    let mut pdf = b"%PDF-1.7\n".to_vec();
    for (number, object) in &objects {
        pdf.extend(format!("{number} 0 obj ").bytes());
        pdf.extend(object);
        pdf.extend(b" endobj\n");
    }
    pdf.extend(b"trailer <</Root 1 0 R>>\n");
    write(folder, name, pdf)
}

/// A form or an appearance without /Resources uses the resources of the place that draws it. When two
/// places with different resources share it, each place keeps its own image.
#[test]
fn a_shared_stream_without_resources_keeps_each_image() {
    let dir = folder("clean shared");
    let draw = b"q 40 0 0 40 0 0 cm /Im0 Do Q";
    let form = two_contexts(&dir, "form.pdf", ["", ""], &[(5, form_stream(draw))]);
    // The expected look: each page has its own form, with its resources.
    let file = run(&dir, "clean", &[&form], &[]).unwrap().remove(0);
    for page in 0..2 {
        assert!(
            picture(&file, page) == picture(&form, page),
            "form, page {page}"
        );
    }
    assert!(picture(&file, 0) != picture(&file, 1));
    // Two annotations on two pages share one appearance without /Resources. The page draws a form with
    // its own /Resources (a second form for the expected look).
    let annot = |number: i32| format!("/Annots[{number} 0 R]");
    let square = |ap: i32| {
        format!("<</Type/Annot/Subtype/Square/Rect[100 100 140 140]/AP<</N {ap} 0 R>>>>")
            .into_bytes()
    };
    let blank = data_stream(
        "/Type/XObject/Subtype/Form/BBox[0 0 40 40]/Resources<<>>",
        b"",
    );
    let look = data_stream("/BBox[0 0 40 40]", draw);
    let shared = two_contexts(
        &dir,
        "shared.pdf",
        [&annot(7), &annot(8)],
        &[
            (5, blank.clone()),
            (7, square(9)),
            (8, square(9)),
            (9, look.clone()),
        ],
    );
    let red = data_stream("/BBox[0 0 40 40]/Resources<</XObject<</Im0 6 0 R>>>>", draw);
    let blue = data_stream(
        "/BBox[0 0 40 40]/Resources<</XObject<</Im0 11 0 R>>>>",
        draw,
    );
    let expected = two_contexts(
        &dir,
        "expected.pdf",
        [&annot(7), &annot(8)],
        &[
            (5, blank),
            (7, square(9)),
            (8, square(12)),
            (9, red),
            (12, blue),
        ],
    );
    let file = run(&dir, "clean", &[&shared], &[]).unwrap().remove(0);
    for page in 0..2 {
        assert!(
            picture(&file, page) == picture(&expected, page),
            "appearance, page {page}"
        );
    }
    assert!(picture(&file, 0) != picture(&file, 1));
    assert!(is_clean(&dir));
}

/// MuPDF does not decrypt a stream with the Identity crypt filter, and encrypts it again at each save. clean
/// refuses an encrypted file with such a stream, except XMP, which clean deletes.
#[test]
fn clean_refuses_streams_with_a_crypt_filter() {
    use mupdf::pdf::{Encryption, PdfWriteOptions};
    let dir = folder("clean crypt");
    let crypt = "/Filter[/Crypt]/DecodeParms[<</Name/Identity>>]";
    let encrypted = |name: &str, font: &str, xmp: &str, catalog: &str| {
        let objects: Vec<(i32, Vec<u8>)> = vec![
            (1, format!("<</Type/Catalog/Pages 2 0 R/Metadata 7 0 R{catalog}>>").into_bytes()),
            (2, b"<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 200 200]>>".to_vec()),
            (3, b"<</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>".to_vec()),
            (4, data_stream("", b"BT /F 12 Tf 10 100 Td (text) Tj ET")),
            (5, b"<</Type/Font/Subtype/TrueType/BaseFont/X/FirstChar 32/LastChar 126/Widths[]/FontDescriptor<</Type/FontDescriptor/FontName/X/Flags 32/FontBBox[0 0 1000 1000]/ItalicAngle 0/Ascent 800/Descent -200/CapHeight 700/StemV 80/FontFile2 6 0 R>>>>".to_vec()),
            (6, data_stream(&format!("/Length1 9{font}"), b"FONT DATA")),
            (7, data_stream(&format!("/Type/Metadata/Subtype/XML{xmp}"), b"<x:xmpmeta>Secret</x:xmpmeta>")),
        ];
        let mut pdf = b"%PDF-1.7\n".to_vec();
        for (number, object) in &objects {
            pdf.extend(format!("{number} 0 obj ").bytes());
            pdf.extend(object);
            pdf.extend(b" endobj\n");
        }
        pdf.extend(b"trailer <</Root 1 0 R>>\n");
        let plain = write(&dir, &format!("plain-{name}"), pdf);
        let path = dir.join(name).to_str().unwrap().to_owned();
        let mut options = PdfWriteOptions::default();
        options
            .set_encryption(Encryption::Aes256)
            .set_owner_password("o");
        PdfDocument::open(&plain)
            .unwrap()
            .save_with_options(&path, options)
            .unwrap();
        fs::remove_file(plain).unwrap();
        path
    };
    let font = encrypted("font.pdf", crypt, "", "");
    assert_eq!(
        run(&dir, "clean", &[&font], &[]),
        Err(ErrorCode::UnsupportedFile)
    );
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    assert!(
        log.lines()
            .last()
            .unwrap()
            .contains("content (crypt filter)"),
        "{log}"
    );
    // Only the XMP stream has the filter: clean deletes it.
    let xmp = encrypted("xmp.pdf", "", crypt, "");
    let file = run(&dir, "clean", &[&xmp], &[]).unwrap().remove(0);
    let found = content(&file);
    assert!(
        !found.contains("xmpmeta") && !found.contains("/Metadata"),
        "{found}"
    );
    // The result keeps the encryption.
    assert!(found.contains("/Encrypt"));
    assert_eq!(texts(&file), ["text"]);
    // The XMP stream with the filter is also under another key: it stays, and the last check refuses it.
    let data = encrypted("data.pdf", "", crypt, "/Data 7 0 R");
    assert_eq!(
        run(&dir, "clean", &[&data], &[]),
        Err(ErrorCode::UnsupportedFile)
    );
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    assert!(
        log.lines()
            .last()
            .unwrap()
            .contains("metadata check (crypt filter)"),
        "{log}"
    );
    assert!(!dir.join("data-cleaned.pdf").exists());
    assert!(is_clean(&dir));
}

/// The copies of shared forms have a limit of number and of bytes. The test makes the limits small:
/// 10 copies and 1000 bytes.
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release build has no RINGUS_COPY_COUNT"
)]
#[test]
fn the_copies_of_shared_forms_have_a_limit() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("copy limits");
    let worker = write(
        &dir,
        "worker",
        format!("#!/bin/sh\nRINGUS_COPY_COUNT=10 RINGUS_COPY_BYTES=1000 exec '{APP}' \"$@\"\n"),
    );
    fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
    let mut jobs = Jobs::new(worker.into());
    jobs.log_dir = dir.join("logs");
    jobs.config_dir = dir.join("config");
    // Two pages with different resources share `forms` forms without /Resources.
    // `alpha`: the second page has this value in its resources (1: the same resources as the first page).
    let shared = |name: &str, forms: i32, content: &[u8], alpha: &str| {
        let map: String = (0..forms)
            .map(|n| format!("/F{n} {} 0 R", 20 + n))
            .collect();
        let draw: String = (0..forms).map(|n| format!("/F{n} Do ")).collect();
        let mut objects: Vec<(i32, Vec<u8>)> = vec![
            (1, b"<</Type/Catalog/Pages 2 0 R>>".to_vec()),
            (2, b"<</Type/Pages/Kids[3 0 R 5 0 R]/Count 2/MediaBox[0 0 100 100]>>".to_vec()),
            (3, format!("<</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</XObject<<{map}>>/ExtGState<</A<</CA 1>>>>>>>>").into_bytes()),
            (5, format!("<</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</XObject<<{map}>>/ExtGState<</A<</CA {alpha}>>>>>>>>").into_bytes()),
            (4, data_stream("", draw.as_bytes())),
        ];
        for n in 0..forms {
            objects.push((20 + n, form_stream(content)));
        }
        let mut pdf = b"%PDF-1.7\n".to_vec();
        for (number, object) in &objects {
            pdf.extend(format!("{number} 0 obj ").bytes());
            pdf.extend(object);
            pdf.extend(b" endobj\n");
        }
        pdf.extend(b"trailer <</Root 1 0 R>>\n");
        write(&dir, name, pdf)
    };
    let clean = |input: &String| jobs.run(job("clean", &[input], &[]), |_| {});
    let last_log = || {
        let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
        log.lines().last().unwrap().to_owned()
    };
    // Two pages with the same resources share a form: no copy, also with a limit of 0 copies.
    let worker = write(
        &dir,
        "worker0",
        format!("#!/bin/sh\nRINGUS_COPY_COUNT=0 exec '{APP}' \"$@\"\n"),
    );
    fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
    let mut none = Jobs::new(worker.into());
    none.log_dir = dir.join("logs");
    none.config_dir = dir.join("config");
    let same = shared("same.pdf", 1, b"0 0 9 9 re f", "1");
    assert!(none.run(job("clean", &[&same], &[]), |_| {}).is_ok());
    // With different resources, the same file needs one copy.
    let other = shared("other.pdf", 1, b"0 0 9 9 re f", "0.5");
    let result = none.run(job("clean", &[&other], &[]), |_| {});
    assert_eq!(result, Err(ErrorCode::FileTooLarge));
    // `pages` pages with different resources share one /XObject map (an indirect object) with one form.
    // Each page after the first gets a copy of the form and a copy of the map: 2 copies.
    // `extra`: more entries in the map (references to the content stream).
    let maps = |name: &str, pages: usize, extra: usize| {
        let kids: String = (0..pages).map(|n| format!("{} 0 R ", 40 + n)).collect();
        let mut objects: Vec<(usize, Vec<u8>)> = vec![
            (1, b"<</Type/Catalog/Pages 2 0 R>>".to_vec()),
            (
                2,
                format!("<</Type/Pages/Kids[{kids}]/Count {pages}/MediaBox[0 0 100 100]>>")
                    .into_bytes(),
            ),
            (4, data_stream("", b"/F0 Do")),
            (20, form_stream(b"")),
            (
                30,
                format!(
                    "<</F0 20 0 R{}>>",
                    (0..extra)
                        .map(|n| format!("/P{n} 4 0 R"))
                        .collect::<String>()
                )
                .into_bytes(),
            ),
        ];
        for n in 0..pages {
            objects.push((40 + n, format!("<</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</XObject 30 0 R/ExtGState<</A<</CA 0.{n}>>>>>>>>").into_bytes()));
        }
        let mut pdf = b"%PDF-1.7\n".to_vec();
        for (number, object) in &objects {
            pdf.extend(format!("{number} 0 obj ").bytes());
            pdf.extend(object);
            pdf.extend(b" endobj\n");
        }
        pdf.extend(b"trailer <</Root 1 0 R>>\n");
        write(&dir, name, pdf)
    };
    // 4 pages: 6 copies. 7 pages: 6 copies of the form, and 6 of the map.
    assert!(clean(&maps("maps4.pdf", 4, 0)).is_ok());
    assert_eq!(
        clean(&maps("maps7.pdf", 7, 0)),
        Err(ErrorCode::FileTooLarge)
    );
    assert!(last_log().contains("content (copies)"));
    // 2 pages: 2 copies, but the copy of a map with 150 entries is over 1000 bytes.
    assert_eq!(
        clean(&maps("long-map.pdf", 2, 150)),
        Err(ErrorCode::FileTooLarge)
    );
    assert!(last_log().contains("content (copies)"));
    // Below the limits: 3 empty forms give 3 copies.
    assert!(clean(&shared("few.pdf", 3, b"", "0.5")).is_ok());
    // 20 empty forms: 20 copies of 0 bytes of data.
    let many = clean(&shared("many.pdf", 20, b"", "0.5"));
    assert_eq!(many, Err(ErrorCode::FileTooLarge));
    assert!(last_log().contains("content (copies)"));
    // One form of 2000 bytes: one copy.
    let large = clean(&shared("large.pdf", 1, &[b' '; 2000], "0.5"));
    assert_eq!(large, Err(ErrorCode::FileTooLarge));
    assert!(last_log().contains("content (copies)"));
    assert!(is_clean(&dir));
}

/// The letters of a Type 3 font use the resources of the font. A letter that draws an image keeps it,
/// also in a font that no page uses (here in the resources of the form fields).
#[test]
fn type3_letters_keep_their_resources() {
    let dir = folder("clean type3");
    let pixels = zlib(&[0xFF, 0, 0, 0, 0xFF, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0]);
    let font = |letters: i32| {
        format!(
            "<</Type/Font/Subtype/Type3/FontBBox[0 0 1000 1000]/FontMatrix[0.001 0 0 0.001 0 0]/CharProcs<</a {letters} 0 R>>/Encoding<</Differences[97/a]>>/FirstChar 97/LastChar 97/Widths[1000]/Resources<</XObject<</Im0 6 0 R>>>>>>"
        )
    };
    let objects: Vec<(i32, Vec<u8>)> = vec![
        (
            1,
            format!(
                "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[]/DR<</Font<</U {}>>>>>>>>",
                font(8)
            )
            .into_bytes(),
        ),
        (
            2,
            b"<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 200 200]>>".to_vec(),
        ),
        (
            3,
            format!(
                "<</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</Font<</T3 {}>>>>>>",
                font(7)
            )
            .into_bytes(),
        ),
        (4, data_stream("", b"BT /T3 40 Tf 10 10 Td (a) Tj ET")),
        (
            6,
            data_stream(
                "/Type/XObject/Subtype/Image/Width 2/Height 2/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter/FlateDecode",
                &pixels,
            ),
        ),
        (
            7,
            data_stream("", b"1000 0 d0 q 1000 0 0 1000 0 0 cm /Im0 Do Q"),
        ),
        (
            8,
            data_stream("", b"1000 0 d0 q 1000 0 0 1000 0 0 cm /Im0 Do Q"),
        ),
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    for (number, object) in &objects {
        pdf.extend(format!("{number} 0 obj ").bytes());
        pdf.extend(object);
        pdf.extend(b" endobj\n");
    }
    pdf.extend(b"trailer <</Root 1 0 R>>\n");
    let input = write(&dir, "type3.pdf", pdf);
    let file = run(&dir, "clean", &[&input], &[]).unwrap().remove(0);
    assert_eq!(picture(&file, 0), picture(&input, 0));
    let found = content(&file);
    assert_eq!(found.matches("/Im0 Do").count(), 2, "{found}");
}

#[test]
fn clean_removes_the_metadata_of_a_pdf() {
    let dir = folder("clean pdf");
    let input = tracked(&dir, "x.pdf");
    assert!(has_secrets(content(&input).as_bytes()).is_some());
    let file = run(&dir, "clean", &[&input], &[]).unwrap().remove(0);
    assert!(file.ends_with("x-cleaned.pdf"));
    let found = content(&file);
    assert_eq!(has_secrets(found.as_bytes()), None, "{found}");
    assert!(!found.contains("SecretID") && !found.contains("5365637265744944"));
    // The content, the comment and the field stay.
    assert_eq!(texts(&file), texts(&input));
    assert_eq!(picture(&file, 0), picture(&input, 0));
    assert!(found.contains("a note") && found.contains("(field)"));
    // The attachment and its description stay. The JPEG 2000 image keeps its pixels.
    assert!(found.contains("the list") && found.contains("data"));
    // The page draws the JPEG 2000 image (Im4): it stays, and its pixels are the same (picture above).
    assert!(found.contains("/Im4 Do"), "{found}");
    let pdf = PdfDocument::open(&file).unwrap();
    let objects: Vec<_> = (1..pdf.count_objects().unwrap() as i32)
        .map(|number| pdf.new_indirect(number, 0).unwrap())
        .collect();
    let function = objects
        .iter()
        .find(|object| object.get_dict("FunctionType").unwrap().is_some());
    assert_eq!(function.unwrap().read_stream().unwrap(), b"BI x");
    let jpx = objects
        .iter()
        .find(|object| {
            object.is_stream().unwrap()
                && object
                    .get_dict("Filter")
                    .unwrap()
                    .is_some_and(|filter| filter.as_name().unwrap() == b"JPXDecode")
        })
        .unwrap()
        .read_raw_stream()
        .unwrap();
    // The boxes of metadata and the comment of the codestream go. The other bytes stay as they are.
    let real = hex(JP2);
    let mut codestream = real[85..].to_vec();
    let comment = codestream
        .windows(2)
        .position(|pair| pair == b"\xFF\x64")
        .unwrap();
    codestream.drain(comment..comment + 39);
    let size = u32::try_from(codestream.len() + 8).unwrap().to_be_bytes();
    assert_eq!(jpx, [&real[..77], &size, b"jp2c", &codestream].concat());
    assert_eq!(has_secrets(&jpx), None);

    // A protected file keeps its password.
    let locked = run(&dir, "protect", &[&input], &[("new_password", "1")])
        .unwrap()
        .remove(0);
    let cleaning = Job {
        password: Some("1".into()),
        ..job("clean", &[&locked], &[])
    };
    let file = jobs(&dir).run(cleaning, |_| {}).unwrap().remove(0);
    let mut pdf = PdfDocument::open(file.to_str().unwrap()).unwrap();
    assert!(pdf.needs_password().unwrap() && pdf.authenticate("1").unwrap());
    assert!(pdf.trailer().unwrap().get_dict("Info").unwrap().is_none());
    assert!(
        pdf.catalog()
            .unwrap()
            .get_dict("Metadata")
            .unwrap()
            .is_none()
    );
    // The images still decode after an open with the password.
    let page = pdf.load_page(0).unwrap();
    let size = mupdf::Matrix::new_scale(2.0, 2.0);
    let drawn = page
        .to_pixmap(&size, &Colorspace::device_rgb(), false, true)
        .unwrap();
    assert_eq!(drawn.samples(), picture(&input, 0));

    // The presets "Share without traces" and "Confidential" give files without the metadata.
    let jobs = jobs(&dir);
    let presets = jobs.list_rings().unwrap();
    for (ring, password) in [(&presets[2], None), (&presets[3], Some("2"))] {
        let mut steps = Job {
            id: "preset".into(),
            then: Some(ring.steps[1..].to_vec()),
            ..job(&ring.steps[0].tool, &[&input], &[])
        };
        if let Some(password) = password {
            steps.then.as_mut().unwrap()[0]
                .options
                .insert("new_password".into(), password.into());
        }
        let mut file = jobs.run(steps, |_| {}).unwrap().remove(0);
        if let Some(password) = password {
            let job = Job {
                password: Some(password.into()),
                ..job("unlock", &[&file.to_str().unwrap().to_owned()], &[])
            };
            file = jobs.run(job, |_| {}).unwrap().remove(0);
        }
        let found = content(file.to_str().unwrap());
        assert_eq!(has_secrets(found.as_bytes()), None, "{}: {found}", ring.id);
        assert_eq!(texts(file.to_str().unwrap()), texts(&input));
    }
}

#[test]
fn restrict_and_unlock_without_a_password() {
    use mupdf::pdf::Permission;
    let dir = folder("restrict");
    let input = pdf(&dir, "x.pdf", &["uno"]);
    let file = run(
        &dir,
        "restrict",
        &[&input],
        &[("print", "yes"), ("owner_password", "dueño 1")],
    )
    .unwrap()
    .remove(0);
    assert!(file.ends_with("x-restricted.pdf"));
    assert!(!opens_without_the_password(&file));
    let mut pdf = PdfDocument::open(&file).unwrap();
    assert!(!pdf.needs_password().unwrap());
    assert_eq!(texts(&file), ["uno"]);
    let permissions = pdf.permissions();
    assert!(permissions.contains(Permission::PRINT | Permission::ACCESSIBILITY));
    assert!(!permissions.intersects(Permission::COPY | Permission::MODIFY | Permission::ANNOTATE));
    assert!(!pdf.authenticate("other").unwrap());
    assert!(pdf.authenticate("dueño 1").unwrap());
    assert!(pdf.permissions().is_all());

    let all = run(
        &dir,
        "restrict",
        &[&input],
        &[
            ("print", "no"),
            ("copy", "yes"),
            ("edit", "yes"),
            ("owner_password", "2"),
        ],
    )
    .unwrap()
    .remove(0);
    let permissions = PdfDocument::open(&all).unwrap().permissions();
    assert!(permissions.contains(Permission::COPY | Permission::MODIFY));
    assert!(!permissions.intersects(Permission::PRINT | Permission::PRINT_HQ));

    // The restrictions of another person stay.
    assert_eq!(
        run(&dir, "restrict", &[&file], &[("owner_password", "3")]),
        Err(ErrorCode::Restricted)
    );

    // unlock removes the restrictions. inspect offers it, but not as the first tool.
    let jobs = jobs(&dir);
    let found = jobs.inspect(vec![file.clone()]).unwrap();
    assert!(!found.files[0].locked);
    assert!(found.tools.contains(&"unlock") && found.tools[0] != "unlock");
    assert!(!found.tools.contains(&"restrict") && !found.tools.contains(&"protect"));
    let plain = jobs.inspect(vec![input.clone()]).unwrap().tools;
    assert!(!plain.contains(&"unlock") && plain.contains(&"restrict"));
    let unlock = |password: Option<&str>| {
        let job = Job {
            password: password.map(str::to_owned),
            ..job("unlock", &[&file], &[])
        };
        jobs.run(job, |_| {})
    };
    // The file opens without a password: unlock needs none, and it ignores a wrong one.
    for password in [None, Some("other"), Some(""), Some("dueño 1")] {
        let open = unlock(password).unwrap().remove(0);
        let pdf = PdfDocument::open(open.to_str().unwrap()).unwrap();
        assert!(pdf.permissions().is_all(), "{password:?}");
        assert!(
            pdf.trailer()
                .unwrap()
                .get_dict("Encrypt")
                .unwrap()
                .is_none()
        );
        assert_eq!(texts(open.to_str().unwrap()), ["uno"]);
        fs::remove_file(open).unwrap();
    }
    assert_eq!(
        run(&dir, "unlock", &[&input], &[]),
        Err(ErrorCode::UnsupportedFile)
    );
    assert_eq!(
        run(&dir, "restrict", &[&input], &[]),
        Err(ErrorCode::InvalidOption)
    );
    assert!(is_clean(&dir));
}

fn chain(tool: &str, inputs: &[&String], then: &[(&str, &[(&str, &str)])]) -> Job {
    let steps = then
        .iter()
        .map(|(tool, options)| Step {
            tool: tool.to_string(),
            options: options
                .iter()
                .map(|(id, value)| (id.to_string(), value.to_string()))
                .collect(),
        })
        .collect();
    Job {
        then: Some(steps),
        ..job(tool, inputs, &[])
    }
}

#[test]
fn a_chain_deletes_each_generation_after_use() {
    let dir = folder("chain generations");
    let input = pdf(&dir, "b.pdf", &["dos", "tres"]);
    let jobs = jobs(&dir);
    let checked = Cell::new(false);
    let job = chain("split", &[&input], &[("rotate", &[]), ("compress", &[])]);
    jobs.run(job, |step| {
        if step.done < step.total * 2 / 3 {
            return;
        }
        // The third step runs: the files of the first step do not exist.
        for folder in fs::read_dir(&dir).unwrap().map(|file| file.unwrap().path()) {
            if folder
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with(".ringus")
            {
                let names: Vec<_> = fs::read_dir(&folder)
                    .unwrap()
                    .map(|file| file.unwrap().file_name().into_string().unwrap())
                    .collect();
                assert!(
                    !names.iter().any(|name| name.starts_with("0-")),
                    "{names:?}"
                );
                assert!(names.iter().any(|name| name.starts_with("1-")), "{names:?}");
                checked.set(true);
            }
        }
    })
    .unwrap();
    assert!(checked.get() && is_clean(&dir));
}

#[test]
fn rings_fit_as_the_app_runs_them() {
    let dir = folder("ring fit");
    let jobs = jobs(&dir);
    let (a, b) = (pdf(&dir, "a.pdf", &["a"]), pdf(&dir, "b.pdf", &["b", "c"]));
    let save = |name: &str, steps: &[(&str, &[(&str, &str)])]| {
        jobs.save_ring(ring(name, steps)).unwrap().id
    };
    // Without a step that joins files, the app runs the ring for each file.
    let organize = save(
        "Organize",
        &[("organize", &[("pages", "1")]), ("compress", &[])],
    );
    // split with one range gives one file: merge cannot follow. Two ranges give two files.
    let one = save(
        "One range",
        &[
            ("split", &[("mode", "ranges"), ("pages", "1-2")]),
            ("merge", &[]),
        ],
    );
    let two = save(
        "Two ranges",
        &[
            ("split", &[("mode", "ranges"), ("pages", "1,2")]),
            ("merge", &[]),
        ],
    );
    let found = ring_ids(&jobs.inspect(vec![a.clone(), b.clone()]).unwrap().rings);
    assert!(found.contains(&organize));
    let found = ring_ids(&jobs.inspect(vec![b.clone()]).unwrap().rings);
    assert!(found.contains(&two) && !found.contains(&one), "{found:?}");
    // In the mode "each", a page list has no effect: a job and a new ring with one are not valid.
    let each_with_pages = ring(
        "Each",
        &[
            ("split", &[("mode", "each"), ("pages", "2")]),
            ("merge", &[]),
        ],
    );
    assert_eq!(
        jobs.save_ring(each_with_pages),
        Err(ErrorCode::InvalidOption)
    );
    let split = job("split", &[&b], &[("pages", "2")]);
    assert_eq!(jobs.run(split, |_| {}), Err(ErrorCode::InvalidOption));
    let each = jobs
        .save_ring(ring(
            "Each",
            &[("split", &[("mode", "each")]), ("merge", &[])],
        ))
        .unwrap();
    assert!(ring_ids(&jobs.inspect(vec![b.clone()]).unwrap().rings).contains(&each.id));
    // A file of an earlier build can have one: Rust removes it when it loads the file, with a log line.
    let file = dir.join("config/rings.json");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(
        &file,
        text.replace(r#""mode": "each""#, r#""mode": "each", "pages": "2""#),
    )
    .unwrap();
    let loaded = jobs.list_rings().unwrap();
    let loaded = loaded.iter().find(|ring| ring.id == each.id).unwrap();
    assert!(!loaded.steps[0].options.contains_key("pages"));
    assert!(ring_ids(&jobs.inspect(vec![b.clone()]).unwrap().rings).contains(&each.id));
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    assert!(log.contains("option without effect"), "{log}");
}

#[test]
fn new_passwords_have_one_form() {
    use mupdf::pdf::{Encryption, PdfWriteOptions};
    let dir = folder("password form");
    let input = pdf(&dir, "x.pdf", &["x"]);
    let jobs = jobs(&dir);
    // A decomposed "é" is a different text after the normalization of PDF passwords (SASLprep).
    for (tool, option) in [("protect", "new_password"), ("restrict", "owner_password")] {
        for password in ["e\u{301}", "\u{AD}"] {
            let job = job(tool, &[&input], &[(option, password)]);
            assert_eq!(
                jobs.run(job, |_| {}),
                Err(ErrorCode::InvalidOption),
                "{tool} {password:?}"
            );
        }
    }
    let file = run(&dir, "restrict", &[&input], &[("owner_password", "é")])
        .unwrap()
        .remove(0);
    let mut pdf = PdfDocument::open(&file).unwrap();
    assert!(pdf.authenticate("é").unwrap() && pdf.permissions().is_all());
    // unlock uses the exact password of a file that another program made.
    let other = dir.join("other.pdf").to_str().unwrap().to_owned();
    let mut options = PdfWriteOptions::default();
    options
        .set_encryption(Encryption::Aes256)
        .set_owner_password("e\u{301}")
        .set_user_password("e\u{301}");
    PdfDocument::open(&input)
        .unwrap()
        .save_with_options(&other, options)
        .unwrap();
    let job = Job {
        password: Some("e\u{301}".into()),
        ..job("unlock", &[&other], &[])
    };
    assert!(jobs.run(job, |_| {}).is_ok());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 5); // x, its result, other, its result and the logs
}

#[test]
fn a_chain_keeps_only_the_files_of_the_last_step() {
    let dir = folder("chain steps");
    let (a, b) = (
        pdf(&dir, "a.pdf", &["uno"]),
        pdf(&dir, "b.pdf", &["dos", "tres"]),
    );
    let jobs = jobs(&dir);
    let steps = std::cell::RefCell::new(Vec::new());
    let job = chain(
        "merge",
        &[&a, &b],
        &[("compress", &[("level", "high")]), ("clean", &[])],
    );
    let files = jobs.run(job, |step| steps.borrow_mut().push(step)).unwrap();
    assert_eq!(files.len(), 1);
    let file = files[0].to_str().unwrap();
    assert!(file.ends_with("a-merged-compressed-cleaned.pdf"), "{file}");
    assert_eq!(texts(file), ["uno", "dos", "tres"]);
    // The progress is for all the steps and it does not go back.
    let steps = steps.into_inner();
    assert!(
        steps
            .windows(2)
            .all(|pair| pair[0].done <= pair[1].done && pair[0].total == pair[1].total)
    );
    assert!(steps.last().unwrap().done >= steps.last().unwrap().total * 2 / 3);
    // Only the inputs, the result and the logs.
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 4);
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    assert!(log.contains(r#""tool":"merge+compress+clean""#), "{log}");

    // Each file of a step goes through the next step.
    let job = chain(
        "split",
        &[&b],
        &[("rotate", &[("angle", "90")]), ("merge", &[])],
    );
    let files = jobs.run(job, |_| {}).unwrap();
    assert_eq!(
        pages(files[0].to_str().unwrap()),
        [("dos".into(), 180), ("tres".into(), 180)]
    );
    let job = chain("split", &[&a, &b], &[("rotate", &[])]);
    assert_eq!(jobs.run(job, |_| {}).unwrap().len(), 3);
    assert!(is_clean(&dir));
}

#[test]
fn each_step_of_a_chain_is_examined() {
    let dir = folder("chain checks");
    let a = pdf(&dir, "a.pdf", &["uno"]);
    let jobs = jobs(&dir);
    let fails = |job: Job, code| {
        assert_eq!(jobs.run(job, |_| {}), Err(code));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2); // the input and the logs
    };
    fails(
        chain("compress", &[&a], &[("rotate", &[("angle", "45")])]),
        ErrorCode::InvalidOption,
    );
    fails(
        chain("compress", &[&a], &[("other", &[])]),
        ErrorCode::InvalidOption,
    );
    fails(
        chain("compress", &[&a], &[("rotate", &[("level", "high")])]),
        ErrorCode::InvalidOption,
    );
    fails(
        chain("protect", &[&a], &[("compress", &[])]),
        ErrorCode::InvalidOption,
    );
    fails(
        chain("compress", &[&a], &[("unlock", &[])]),
        ErrorCode::InvalidOption,
    );
    fails(
        chain("to_markdown", &[&a], &[("compress", &[])]),
        ErrorCode::InvalidOption,
    );
    fails(
        chain("compress", &[&a], &[("protect", &[])]),
        ErrorCode::InvalidOption,
    );
    // The password that opens the input is not the new password of a step.
    let job = Job {
        password: Some("1".into()),
        ..chain("compress", &[&a], &[("protect", &[])])
    };
    fails(job, ErrorCode::InvalidOption);
    // merge needs 2 files, and the first step gives 1.
    fails(
        chain("compress", &[&a], &[("clean", &[]), ("compress", &[])]),
        ErrorCode::InvalidOption,
    );
    fails(
        chain("compress", &[&a], &[("merge", &[])]),
        ErrorCode::UnsupportedFile,
    );
    let many = vec![
        Step {
            tool: "compress".into(),
            options: HashMap::new()
        };
        20
    ];
    fails(
        Job {
            then: Some(many),
            ..job_of("repair", &a)
        },
        ErrorCode::InvalidOption,
    );
    assert!(is_clean(&dir));
}

fn job_of(tool: &str, input: &String) -> Job {
    job(tool, &[input], &[])
}

#[test]
fn a_chain_of_a_locked_file_and_a_new_password() {
    let dir = folder("chain password");
    let input = pdf(&dir, "a.pdf", &["uno", "dos"]);
    let jobs = jobs(&dir);
    let job = chain(
        "compress",
        &[&input],
        &[("protect", &[("new_password", "1")])],
    );
    let locked = jobs.run(job, |_| {}).unwrap().remove(0);
    let locked = locked.to_str().unwrap();
    // The password of the input opens the files of each step. The new password is only for the last step.
    let job = Job {
        password: Some("1".into()),
        ..chain(
            "rotate",
            &[&locked.to_owned()],
            &[("clean", &[]), ("compress", &[])],
        )
    };
    let file = jobs.run(job, |_| {}).unwrap().remove(0);
    let mut pdf = PdfDocument::open(file.to_str().unwrap()).unwrap();
    assert!(pdf.needs_password().unwrap() && pdf.authenticate("1").unwrap());
    let job = Job {
        password: Some("1".into()),
        ..chain(
            "unlock",
            &[&locked.to_owned()],
            &[("restrict", &[("owner_password", "2")])],
        )
    };
    let file = jobs.run(job, |_| {}).unwrap().remove(0);
    let pdf = PdfDocument::open(file.to_str().unwrap()).unwrap();
    assert!(!pdf.needs_password().unwrap() && !pdf.permissions().is_all());
}

#[test]
fn cancel_stops_a_chain() {
    let dir = folder("chain cancel");
    let jobs = jobs(&dir);
    let slow = slow(&dir);
    let job = Job {
        then: Some(vec![Step {
            tool: "clean".into(),
            options: HashMap::new(),
        }]),
        ..slow
    };
    let steps = Cell::new(0);
    let result = jobs.run(job, |_| {
        steps.set(steps.get() + 1);
        if steps.get() == 5 {
            jobs.cancel("1");
        }
    });
    assert_eq!(result, Err(ErrorCode::Cancelled));
    assert!(is_clean(&dir));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
}

/// A wrong offset in the cross-reference table makes MuPDF repair the file when it reads that object.
/// The first pass works on a document that is already complete, so a repair cannot drop its work.
#[test]
fn clean_after_a_repair_keeps_no_metadata() {
    let dir = folder("clean repair");
    let jpeg = fs::read(photo(&dir, "inline.jpg", 1)).unwrap();
    let image = [
        &b"q 40 0 0 40 0 0 cm BI /W 64 /H 64 /CS /RGB /BPC 8 /F /DCT ID "[..],
        &jpeg,
        b" EI Q",
    ]
    .concat();
    let objects: Vec<Vec<u8>> = vec![
        b"<</Type/Catalog/Pages 2 0 R>>".to_vec(),
        b"<</Type/Pages/Kids[3 0 R 4 0 R]/Count 2/MediaBox[0 0 100 100]>>".to_vec(),
        b"<</Type/Page/Parent 2 0 R/Contents 5 0 R>>".to_vec(),
        b"<</Type/Page/Parent 2 0 R/Contents 6 0 R>>".to_vec(),
        data_stream("", &image),
        data_stream("", b"0 0 10 10 re f"),
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj ", index + 1).bytes());
        pdf.extend(object);
        pdf.extend(b" endobj\n");
    }
    // Only page 2 uses object 6. Its offset is wrong.
    offsets[5] += 3;
    let start = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for offset in offsets {
        pdf.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    pdf.extend(
        format!(
            "trailer <</Size {}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF\n",
            objects.len() + 1
        )
        .bytes(),
    );
    let input = write(&dir, "repair.pdf", pdf);
    let files = run(&dir, "clean", &[&input], &[]).unwrap();
    assert_eq!(has_secrets(content(&files[0]).as_bytes()), None);
    assert_eq!(texts(&files[0]).len(), 2);
}

/// A page of the page tree without /Type: its contents keep their resources, so it looks the same.
#[test]
fn a_page_without_type_keeps_its_look() {
    let dir = folder("clean untyped");
    let gray = zlib(&[0x40, 0xC0, 0xC0, 0x40]);
    let objects: Vec<(i32, Vec<u8>)> = vec![
        (1, b"<</Type/Catalog/Pages 2 0 R>>".to_vec()),
        (2, b"<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 200 200]>>".to_vec()),
        (3, b"<</Parent 2 0 R/Contents 4 0 R/Resources<</Font<</F<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>>>/XObject<</Im 5 0 R>>>>>>".to_vec()),
        (4, data_stream("", b"q 40 0 0 40 10 10 cm /Im Do Q BT /F 20 Tf 10 100 Td (text) Tj ET")),
        (5, data_stream("/Type/XObject/Subtype/Image/Width 2/Height 2/ColorSpace/DeviceGray/BitsPerComponent 8/Filter/FlateDecode", &gray)),
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    for (number, object) in &objects {
        pdf.extend(format!("{number} 0 obj ").bytes());
        pdf.extend(object);
        pdf.extend(b" endobj\n");
    }
    pdf.extend(b"trailer <</Root 1 0 R>>\n");
    let input = write(&dir, "untyped.pdf", pdf);
    let file = run(&dir, "clean", &[&input], &[]).unwrap().remove(0);
    assert_eq!(texts(&file), ["text"]);
    assert_eq!(picture(&file, 0), picture(&input, 0));
}

/// The last check decodes a valid large stream, and stops one over the limit. The test makes the limits
/// small: 8 MB for each stream, and 1 MB in place of the 100 MB of a compression bomb.
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release build has no RINGUS_DECODED_LIMIT"
)]
#[test]
fn the_last_check_has_a_size_limit() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("check size");
    let worker = write(
        &dir,
        "worker",
        format!(
            "#!/bin/sh\nRINGUS_DECODED_LIMIT=8388608 RINGUS_BOMB_SIZE=1048576 exec '{APP}' \"$@\"\n"
        ),
    );
    fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
    let mut jobs = Jobs::new(worker.into());
    jobs.log_dir = dir.join("logs");
    jobs.config_dir = dir.join("config");
    // Data that Flate does not make smaller, in a stream of data (a font file).
    let noise = |size: usize| {
        let mut value = 7_u32;
        (0..size)
            .map(|_| {
                value = value.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (value >> 24) as u8
            })
            .collect::<Vec<_>>()
    };
    let make = |name: &str, size: usize| {
        let mut pdf = b"%PDF-1.7\n1 0 obj <</Type/Catalog/Pages 2 0 R/Extra<</FontFile2 5 0 R>>>> endobj\n2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 50 50]>> endobj\n3 0 obj <</Type/Page/Parent 2 0 R/Contents 4 0 R>> endobj\n".to_vec();
        pdf.extend(b"4 0 obj ");
        pdf.extend(data_stream("", b"0 0 9 9 re f"));
        pdf.extend(b" endobj\n5 0 obj ");
        pdf.extend(data_stream("", &noise(size)));
        pdf.extend(b" endobj\ntrailer <</Root 1 0 R>>\n");
        let plain = write(&dir, &format!("{name}-plain.pdf"), pdf);
        let path = dir.join(name).to_str().unwrap().to_owned();
        let mut options = mupdf::pdf::PdfWriteOptions::default();
        options.set_compress(true);
        PdfDocument::open(&plain)
            .unwrap()
            .save_with_options(&path, options)
            .unwrap();
        fs::remove_file(&plain).unwrap();
        path
    };
    // 2 MB: more than the bomb size, but valid, so it passes. MuPDF reserves 3 times the compressed size
    // for Flate (pdf_guess_filter_length), and that must stay below the limit.
    let valid = make("valid.pdf", 2 << 20);
    assert!(jobs.run(job("clean", &[&valid], &[]), |_| {}).is_ok());
    // 16 MB: over the limit of one stream.
    let large = make("large.pdf", 16 << 20);
    assert_eq!(
        jobs.run(job("clean", &[&large], &[]), |_| {}),
        Err(ErrorCode::FileTooLarge)
    );
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    assert!(
        log.lines()
            .last()
            .unwrap()
            .contains("metadata check (size)"),
        "{log}"
    );
}

/// An image with the short filter name /DCT is cleaned too: its JPEG comment goes.
/// Tags (marked content with MCID) of content stay.
#[test]
fn short_filter_names_and_tags() {
    let dir = folder("clean dct");
    let plain = image(&dir, "small.png", 16);
    let pixels = mupdf::Image::from_file(&plain)
        .unwrap()
        .to_pixmap()
        .unwrap();
    let path = dir.join("small.jpg").to_str().unwrap().to_owned();
    pixels.save_as_jpeg(&path, 90).unwrap();
    let jpeg = fs::read(&path).unwrap();
    let mut commented = jpeg[..2].to_vec();
    commented.extend(b"\xFF\xFE\x00\x0EPlainComment");
    commented.extend(&jpeg[2..]);
    let page = b"q 32 0 0 32 10 10 cm /Im Do Q /P <</MCID 0>> BDC BT /F 12 Tf 10 60 Td (tagged) Tj ET EMC /Span <</MCID 1>> BDC EMC";
    let objects: Vec<(i32, Vec<u8>)> = vec![
        (1, b"<</Type/Catalog/Pages 2 0 R/MarkInfo<</Marked true>>/StructTreeRoot 6 0 R>>".to_vec()),
        (2, b"<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 100 100]>>".to_vec()),
        (3, b"<</Type/Page/Parent 2 0 R/Contents 4 0 R/StructParents 0/Resources<</XObject<</Im 5 0 R>>/Font<</F<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>>>>>>>".to_vec()),
        (4, data_stream("", page)),
        (5, data_stream("/Type/XObject/Subtype/Image/Width 16/Height 16/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter/DCT", &commented)),
        (6, b"<</Type/StructTreeRoot/K[<</S/P/Pg 3 0 R/K 0>> <</S/Span/Pg 3 0 R/K 1>>]>>".to_vec()),
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    for (number, object) in &objects {
        pdf.extend(format!("{number} 0 obj ").bytes());
        pdf.extend(object);
        pdf.extend(b" endobj\n");
    }
    pdf.extend(b"trailer <</Root 1 0 R>>\n");
    let input = write(&dir, "dct.pdf", pdf);
    let file = run(&dir, "clean", &[&input], &[]).unwrap().remove(0);
    let found = content(&file);
    assert!(!found.contains("PlainComment"), "{found}");
    assert_eq!(picture(&file, 0), picture(&input, 0));
    // A marked sequence with content keeps its tag and MCID. An empty one goes: the filter of MuPDF writes a
    // tag only when content follows (known limit; the structure tree then points to a missing MCID).
    assert!(
        found.contains("/P<</MCID 0>>BDC") && found.contains("(tagged)"),
        "{found}"
    );
    assert!(!found.contains("MCID 1"), "{found}");
}

/// Checks of the last step of clean, and of the resources of appearances.
#[test]
fn clean_checks_its_result() {
    let dir = folder("clean checks");
    let save = |name: &str, objects: &[(i32, Vec<u8>)]| {
        let mut pdf = b"%PDF-1.7\n".to_vec();
        for (number, object) in objects {
            pdf.extend(format!("{number} 0 obj ").bytes());
            pdf.extend(object);
            pdf.extend(b" endobj\n");
        }
        pdf.extend(b"trailer <</Root 1 0 R>>\n");
        write(&dir, name, pdf)
    };
    let pages = b"<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 100 100]>>".to_vec();
    // A JPEG image of a photo that the camera turned: in a PDF nothing of EXIF stays, and the page is the same.
    let jpeg = fs::read(photo(&dir, "turned.jpg", 6)).unwrap();
    let turned = save(
        "turned.pdf",
        &[
            (1, b"<</Type/Catalog/Pages 2 0 R>>".to_vec()),
            (2, pages.clone()),
            (
                3,
                b"<</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</XObject<</Im 5 0 R>>>>>>"
                    .to_vec(),
            ),
            (4, data_stream("", b"q 64 0 0 64 10 10 cm /Im Do Q")),
            (
                5,
                data_stream(
                    "/Type/XObject/Subtype/Image/Width 64/Height 64/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter/DCTDecode",
                    &jpeg,
                ),
            ),
        ],
    );
    let file = run(&dir, "clean", &[&turned], &[]).unwrap().remove(0);
    assert!(!content(&file).contains("Exif\0\0"));
    assert_eq!(picture(&file, 0), picture(&turned, 0));
    // A data stream that MuPDF cannot decode: the check is not complete, so the job stops.
    let page = b"<</Type/Page/Parent 2 0 R/Contents 4 0 R>>".to_vec();
    let damaged = save(
        "damaged.pdf",
        &[
            (
                1,
                b"<</Type/Catalog/Pages 2 0 R/Extra<</FontFile2 5 0 R>>>>".to_vec(),
            ),
            (2, pages.clone()),
            (3, page.clone()),
            (4, data_stream("", b"0 0 9 9 re f")),
            (
                5,
                data_stream(
                    "/Filter/FlateDecode",
                    b"\x78\x9c\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff",
                ),
            ),
        ],
    );
    assert_eq!(
        run(&dir, "clean", &[&damaged], &[]),
        Err(ErrorCode::UnsupportedFile)
    );
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    assert!(
        log.lines().last().unwrap().contains("metadata check"),
        "{log}"
    );
    assert!(!dir.join("damaged-cleaned.pdf").exists());
    // A compression bomb in a data stream: the check stops it quickly.
    let plain = save(
        "plain.pdf",
        &[
            (
                1,
                b"<</Type/Catalog/Pages 2 0 R/Extra<</FontFile2 5 0 R>>>>".to_vec(),
            ),
            (2, pages.clone()),
            (3, page.clone()),
            (4, data_stream("", b"0 0 9 9 re f")),
            (5, data_stream("", &vec![0; 128 << 20])),
        ],
    );
    let bomb = dir.join("bomb.pdf").to_str().unwrap().to_owned();
    let mut options = mupdf::pdf::PdfWriteOptions::default();
    options.set_compress(true);
    PdfDocument::open(&plain)
        .unwrap()
        .save_with_options(&bomb, options)
        .unwrap();
    fs::remove_file(&plain).unwrap();
    assert!(fs::metadata(&bomb).unwrap().len() < 2 << 20);
    let start = Instant::now();
    assert_eq!(
        run(&dir, "clean", &[&bomb], &[]),
        Err(ErrorCode::FileTooLarge)
    );
    assert!(start.elapsed() < Duration::from_secs(20));
    // A field appearance without /Resources uses /DR of the form: its text stays.
    let field = save("field.pdf", &[
        (1, b"<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[6 0 R]/DR<</Font<</Helv<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>>>/XObject<</Logo 8 0 R>>>>>>>>".to_vec()),
        (2, pages.clone()),
        (3, b"<</Type/Page/Parent 2 0 R/Contents 4 0 R/Annots[6 0 R]>>".to_vec()),
        (4, data_stream("", b"0 0 9 9 re f")),
        (6, b"<</Type/Annot/Subtype/Widget/FT/Tx/T(name)/Rect[10 10 90 30]/AP<</N 7 0 R>>>>".to_vec()),
        (7, data_stream("/Type/XObject/Subtype/Form/BBox[0 0 80 20]", b"BT /Helv 10 Tf 2 5 Td (FieldText) Tj ET q /Logo Do Q")),
        (8, data_stream("/Type/XObject/Subtype/Form/BBox[0 0 10 10]", b"0 0 5 5 re f")),
    ]);
    let file = run(&dir, "clean", &[&field], &[]).unwrap().remove(0);
    // Without resources the filter drops an operator that uses one, such as Do.
    let found = content(&file);
    assert!(
        found.contains("FieldText") && found.contains("/Logo Do"),
        "{found}"
    );
    // A page outside the page tree with two content parts: one filter cannot see both, so the job stops.
    let parts = save(
        "parts.pdf",
        &[
            (
                1,
                b"<</Type/Catalog/Pages 2 0 R/OpenAction[8 0 R/Fit]>>".to_vec(),
            ),
            (2, pages.clone()),
            (3, page.clone()),
            (4, data_stream("", b"0 0 9 9 re f")),
            (
                8,
                b"<</Type/Page/MediaBox[0 0 50 50]/Resources<<>>/Contents[9 0 R 10 0 R]>>".to_vec(),
            ),
            (9, data_stream("", b"q 1 0 0 rg")),
            (10, data_stream("", b"0 0 9 9 re f Q")),
        ],
    );
    assert_eq!(
        run(&dir, "clean", &[&parts], &[]),
        Err(ErrorCode::UnsupportedFile)
    );
    assert!(is_clean(&dir));
}

/// A very large inline image needs more memory than the limit (small here): the job stops quickly.
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release build has no RINGUS_CONTENT_MEMORY"
)]
#[test]
fn the_content_has_a_memory_limit() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("content memory");
    let worker = write(
        &dir,
        "worker",
        format!("#!/bin/sh\nRINGUS_CONTENT_MEMORY=67108864 exec '{APP}' \"$@\"\n"),
    );
    fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
    let mut jobs = Jobs::new(worker.into());
    jobs.log_dir = dir.join("logs");
    jobs.config_dir = dir.join("config");
    let mut huge = b"%PDF-1.7\n1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj\n2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 100 100]>> endobj\n3 0 obj <</Type/Page/Parent 2 0 R/Contents 4 0 R>> endobj\n4 0 obj ".to_vec();
    huge.extend(data_stream(
        "",
        b"BI /W 10000 /H 10000 /CS /RGB /BPC 8 ID x EI",
    ));
    huge.extend(b" endobj\ntrailer <</Root 1 0 R>>\n");
    let huge = write(&dir, "huge.pdf", huge);
    assert_eq!(
        jobs.run(job("clean", &[&huge], &[]), |_| {}),
        Err(ErrorCode::FileTooLarge)
    );
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    assert!(
        log.lines().last().unwrap().contains("memory limit"),
        "{log}"
    );
    assert!(is_clean(&dir));
}

/// The decoded data of all the inline images of a job has a limit. The test makes the limit small.
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release build has no RINGUS_INLINE_BUDGET"
)]
#[test]
fn inline_images_have_a_total_limit() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("inline total");
    let jpeg = fs::read(photo(&dir, "inline.jpg", 1)).unwrap();
    // 64 x 64 RGB pixels are 12288 bytes. The limit permits one image, not two.
    let worker = write(
        &dir,
        "worker",
        format!("#!/bin/sh\nRINGUS_INLINE_BUDGET=20000 exec '{APP}' \"$@\"\n"),
    );
    fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
    let mut jobs = Jobs::new(worker.into());
    jobs.log_dir = dir.join("logs");
    jobs.config_dir = dir.join("config");
    let image = [
        &b"q 40 0 0 40 0 0 cm BI /W 64 /H 64 /CS /RGB /BPC 8 /F /DCT ID "[..],
        &jpeg,
        b" EI Q ",
    ]
    .concat();
    let one = small_pdf(
        &dir,
        "one.pdf",
        ["", "/Annots[12 0 R]", ""],
        &[
            (
                12,
                b"<</Type/Annot/Subtype/Square/Rect[0 0 40 40]/AP<</N 10 0 R>>>>".to_vec(),
            ),
            (10, form_stream(&image)),
        ],
    );
    assert!(jobs.run(job("clean", &[&one], &[]), |_| {}).is_ok());
    let two = small_pdf(
        &dir,
        "two.pdf",
        ["", "/Annots[12 0 R]", ""],
        &[
            (
                12,
                b"<</Type/Annot/Subtype/Square/Rect[0 0 40 40]/AP<</N 10 0 R>>>>".to_vec(),
            ),
            (10, form_stream(&[&image[..], &image].concat())),
        ],
    );
    assert_eq!(
        jobs.run(job("clean", &[&two], &[]), |_| {}),
        Err(ErrorCode::FileTooLarge)
    );
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    assert!(
        log.lines().last().unwrap().contains("inline images total"),
        "{log}"
    );
}

/// A cancel that comes during a step stops the chain before the next worker starts.
#[cfg(unix)]
#[test]
fn a_queued_cancel_starts_no_worker() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("chain cancel queue");
    let input = pdf(&dir, "a.pdf", &["uno"]);
    let (starts, ended) = (dir.join("starts"), dir.join("ended"));
    let worker = write(
        &dir,
        "worker",
        format!(
            "#!/bin/sh\necho x >> '{}'\n'{APP}' \"$@\"\necho x >> '{}'\n",
            starts.display(),
            ended.display()
        ),
    );
    fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
    for _ in 0..2 {
        let _ = fs::remove_file(&starts);
        let _ = fs::remove_file(&ended);
        let mut jobs = Jobs::new(worker.clone().into());
        jobs.log_dir = dir.join("logs");
        jobs.config_dir = dir.join("config");
        let job = chain("repair", &[&input], &[("compress", &[]), ("clean", &[])]);
        // The cancel comes when the worker of the first step has ended. The app can read the cancel before
        // or after the result of that step: in the two cases, no second worker starts.
        let first = Cell::new(true);
        let result = jobs.run(job, |_| {
            if first.replace(false) {
                let start = Instant::now();
                while !ended.exists() {
                    assert!(start.elapsed() < Duration::from_secs(20));
                    std::thread::sleep(Duration::from_millis(5));
                }
                jobs.cancel("1");
            }
        });
        assert_eq!(result, Err(ErrorCode::Cancelled));
        assert_eq!(fs::read_to_string(&starts).unwrap().lines().count(), 1);
    }
    assert!(is_clean(&dir));
}

fn ring_ids(rings: &[Ring]) -> Vec<String> {
    rings.iter().map(|ring| ring.id.clone()).collect()
}

fn ring(name: &str, steps: &[(&str, &[(&str, &str)])]) -> Ring {
    let job = chain("x", &[], steps);
    Ring {
        id: String::new(),
        command: String::new(),
        name: name.into(),
        steps: job.then.unwrap(),
    }
}

/// split with ranges gives a known number of files. A later merge fits only up to MAX_FILES files.
#[test]
fn split_then_merge_has_a_file_limit() {
    let pdf = || ringus::tools::FileInfo {
        path: String::new(),
        kind: Kind::Pdf,
        locked: false,
        restricted: false,
        other_image: false,
        no_copy: false,
    };
    let files = [pdf(), pdf()];
    let fits = |parts: usize| {
        let pages = vec!["1"; parts].join(",");
        let ring = ring(
            "x",
            &[
                ("split", &[("mode", "ranges"), ("pages", &pages)]),
                ("merge", &[]),
            ],
        );
        ringus::tools::ring_fits(&files, &ring)
    };
    // 2 files x 500 parts: exactly MAX_FILES files. 2 x 501: more.
    assert!(fits(MAX_FILES / 2));
    assert!(!fits(MAX_FILES / 2 + 1));
}

/// A job with a ring ID runs only the current steps of the ring. An old screen cannot run an old version.
#[test]
fn a_job_of_a_ring_runs_only_its_current_steps() {
    let dir = folder("ring current");
    let input = pdf(&dir, "a.pdf", &["uno"]);
    let jobs = jobs(&dir);
    let saved = jobs
        .save_ring(ring("Safe", &[("compress", &[]), ("clean", &[])]))
        .unwrap();
    let of_ring = |ring: &str, first: &[(&str, &str)], then: &[(&str, &[(&str, &str)])]| Job {
        ring: Some(ring.into()),
        options: first
            .iter()
            .map(|(id, value)| (id.to_string(), value.to_string()))
            .collect(),
        ..chain("compress", &[&input], then)
    };
    // The current steps run. A missing option and its default value are the same.
    let current = of_ring(&saved.id, &[("level", "medium")], &[("clean", &[])]);
    assert!(jobs.run(current, |_| {}).is_ok());
    // A program that does not exist: a worker that starts gives "internal", not "ring_changed".
    let mut no_worker = Jobs::new(dir.join("no worker"));
    no_worker.log_dir = dir.join("logs");
    no_worker.config_dir = dir.join("config");
    let old = of_ring(&saved.id, &[], &[]);
    assert_eq!(no_worker.run(old, |_| {}), Err(ErrorCode::RingChanged));
    let other = of_ring(&saved.id, &[("level", "high")], &[("clean", &[])]);
    assert_eq!(no_worker.run(other, |_| {}), Err(ErrorCode::RingChanged));
    let unknown = of_ring("nope", &[], &[("clean", &[])]);
    assert_eq!(no_worker.run(unknown, |_| {}), Err(ErrorCode::RingChanged));
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    let refused: Vec<_> = log
        .lines()
        .filter(|line| line.contains(r#""event":"ring_changed""#))
        .collect();
    assert_eq!(refused.len(), 3);
    assert!(refused[0].contains(&saved.id) && refused[2].contains(r#""ring":"unknown""#));
    assert!(!log.contains("nope") && !log.contains(".pdf"), "{log}");

    let causes: Vec<_> = ["different", "different", "missing"]
        .iter()
        .map(|cause| format!(r#""cause":"{cause}""#))
        .collect();
    for (line, cause) in refused.iter().zip(&causes) {
        assert!(line.contains(cause.as_str()), "{line}");
    }

    // The job ID goes into the log: only ASCII letters, digits and "-", at most 64.
    for (id, valid) in [
        ("../x", false),
        ("a b", false),
        (&*"1".repeat(65), false),
        ("12-34-ab", true),
        ("", true),
    ] {
        let job = Job {
            id: id.into(),
            ..of_ring(&saved.id, &[], &[("clean", &[])])
        };
        let result = jobs.run(job, |_| {});
        assert_eq!(result.is_ok(), valid, "{id:?}: {result:?}");
        if !valid {
            assert_eq!(result, Err(ErrorCode::InvalidOption));
        }
    }

    // A rings file that the app cannot read (a newer version, or too large): the job stops (fail closed).
    let file = dir.join("config/rings.json");
    let saved_file = fs::read_to_string(&file).unwrap();
    let empty = dir.join("out");
    fs::create_dir_all(&empty).unwrap();
    for text in [
        r#"{"version": 99, "rings": []}"#.to_owned(),
        " ".repeat((1 << 20) + 1),
    ] {
        fs::write(&file, text).unwrap();
        let job = Job {
            output_dir: Some(empty.to_str().unwrap().into()),
            ..of_ring(&saved.id, &[], &[("clean", &[])])
        };
        assert_eq!(jobs.run(job, |_| {}), Err(ErrorCode::RingChanged));
        assert_eq!(fs::read_dir(&empty).unwrap().count(), 0);
        let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
        let line = log
            .lines()
            .rev()
            .find(|line| line.contains(r#""event":"ring_changed""#))
            .unwrap();
        assert!(
            line.contains(r#""cause":"unreadable""#)
                && line.contains(r#""error":"unsupported_file""#),
            "{line}"
        );
        // Without a readable file, the ring ID is not known: it is not in the line.
        assert!(line.contains(r#""ring":"unknown""#), "{line}");
    }
    fs::write(&file, saved_file).unwrap();

    // A password option comes at run time: it is not part of the ring.
    let protect = jobs
        .save_ring(ring("Closed", &[("compress", &[]), ("protect", &[])]))
        .unwrap();
    let job = of_ring(
        &protect.id,
        &[],
        &[("protect", &[("new_password", "1234")])],
    );
    assert!(jobs.run(job, |_| {}).is_ok());
}

#[test]
fn each_ring_has_a_command() {
    let dir = folder("ring commands");
    let jobs = jobs(&dir);
    // The presets: the command comes from the name, in the language of the system.
    for preset in jobs.list_rings().unwrap() {
        assert!(
            [
                "ready-to-send",
                "listo-para-mandar",
                "photos-to-a-light-pdf",
                "fotos-a-pdf-liviano",
                "share-without-traces",
                "compartir-sin-rastros",
                "confidential",
                "confidencial"
            ]
            .contains(&preset.command.as_str()),
            "{}",
            preset.command
        );
    }
    let save = |name: &str, command: &str| {
        let ring = Ring {
            command: command.into(),
            ..ring(name, &[("compress", &[])])
        };
        jobs.save_ring(ring).map(|ring| ring.command)
    };
    assert_eq!(
        save("Ñandú  Más Rápido!", ""),
        Ok("nandu-mas-rapido".into())
    );
    assert_eq!(
        save("Ñandú más rápido", ""),
        Ok("nandu-mas-rapido-2".into())
    );
    assert_eq!(save("中文", ""), Ok("ring".into()));
    assert_eq!(save("x", "my_ring-1"), Ok("my_ring-1".into()));
    assert_eq!(
        save(&"Long name ".repeat(6), ""),
        Ok("long-name-long-name-long-name-long-name".into())
    );
    for wrong in ["my_ring-1", "-x", "_x", "Big", "a b", "é", &"a".repeat(41)] {
        assert_eq!(save("y", wrong), Err(ErrorCode::InvalidOption), "{wrong}");
    }
    // A change keeps the command, and a ring can keep its own command.
    let mut first = jobs
        .list_rings()
        .unwrap()
        .into_iter()
        .find(|ring| ring.command == "my_ring-1")
        .unwrap();
    first.name = "Other name".into();
    assert_eq!(jobs.save_ring(first.clone()).unwrap().command, "my_ring-1");

    // A file of an earlier build has no commands: they come from the names.
    let file = dir.join("config/rings.json");
    fs::write(&file, r#"{"version":1,"rings":[{"id":"a1","name":"Mío","steps":[{"tool":"compress","options":{}}]},{"id":"a2","name":"mio","steps":[{"tool":"clean","options":{}}]}]}"#).unwrap();
    let commands: Vec<_> = jobs
        .list_rings()
        .unwrap()
        .into_iter()
        .map(|ring| ring.command)
        .collect();
    assert_eq!(commands, ["mio", "mio-2"]);
    // A command that is not valid, or two rings with one command: the file is damaged for that ring.
    fs::write(&file, r#"{"version":1,"rings":[{"id":"a1","command":"x","name":"A","steps":[{"tool":"compress","options":{}}]},{"id":"a2","command":"x","name":"B","steps":[{"tool":"clean","options":{}}]},{"id":"a3","command":"Bad","name":"C","steps":[{"tool":"clean","options":{}}]}]}"#).unwrap();
    assert_eq!(jobs.list_rings().unwrap().len(), 1);
}

#[test]
fn rings_are_saved_and_examined() {
    let dir = folder("rings");
    let jobs = jobs(&dir);
    let presets = jobs.list_rings().unwrap();
    let names: Vec<_> = presets.iter().map(|ring| ring.name.as_str()).collect();
    let tools = |ring: &Ring| {
        ring.steps
            .iter()
            .map(|step| step.tool.clone())
            .collect::<Vec<_>>()
            .join("+")
    };
    assert_eq!(names.len(), 4);
    assert_eq!(
        presets.iter().map(tools).collect::<Vec<_>>(),
        [
            "merge+compress",
            "image_to_pdf+compress",
            "clean+compress",
            "clean+protect"
        ]
    );
    // A light PDF: compress with the level high. The other presets use the defaults.
    let level = HashMap::from([("level".to_owned(), "high".to_owned())]);
    let options: Vec<_> = presets
        .iter()
        .flat_map(|ring| &ring.steps)
        .map(|step| &step.options)
        .collect();
    assert_eq!(
        options.iter().filter(|options| options.is_empty()).count(),
        7
    );
    assert_eq!(presets[1].steps[1].options, level);

    // list_rings does not write. The presets keep their IDs until the first change.
    let file = dir.join("config/rings.json");
    assert!(!file.exists());
    assert_eq!(jobs.list_rings().unwrap(), presets);

    let new = jobs
        .save_ring(ring(
            " Mine ",
            &[
                ("rotate", &[("angle", "180")]),
                ("restrict", &[("print", "yes")]),
            ],
        ))
        .unwrap();
    assert!(new.id.len() >= 16 && new.name == "Mine");
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved["version"], 1);
    let mut changed = new.clone();
    changed.name = "Other".into();
    assert_eq!(jobs.save_ring(changed.clone()).unwrap(), changed);
    let all = jobs.list_rings().unwrap();
    assert_eq!((all.len(), all[4].name.as_str()), (5, "Other"));

    for wrong in [
        ring("x", &[("protect", &[("new_password", "1")])]),
        ring("x", &[("restrict", &[("owner_password", "1")])]),
        ring("x", &[("other", &[])]),
        ring("x", &[("rotate", &[("level", "high")])]),
        ring("x", &[("rotate", &[("angle", "45")])]),
        ring("x", &[("organize", &[])]),
        ring("x", &[("protect", &[]), ("compress", &[])]),
        ring("x", &[("compress", &[]), ("unlock", &[])]),
        ring("x", &[("pdf_to_image", &[]), ("split", &[])]),
        ring("x", &[]),
        ring("", &[("compress", &[])]),
        ring(&"x".repeat(61), &[("compress", &[])]),
        ring("Other", &[("compress", &[])]),
        Ring {
            id: "unknown".into(),
            ..ring("y", &[("compress", &[])])
        },
    ] {
        assert_eq!(
            jobs.save_ring(wrong.clone()).err(),
            Some(ErrorCode::InvalidOption),
            "{:?}",
            wrong.name
        );
    }
    let many = vec![("compress", &[][..]); 11];
    assert!(jobs.save_ring(ring("long", &many)).is_err());

    // Inspection: the rings whose steps fit the files.
    let (a, b) = (pdf(&dir, "a.pdf", &["a"]), pdf(&dir, "b.pdf", &["b"]));
    let photo = image(&dir, "photo.png", 20);
    let ids = |rings: &[Ring], names: &[&str]| -> Vec<String> {
        names
            .iter()
            .map(|name| {
                rings
                    .iter()
                    .find(|ring| ring.name == *name)
                    .unwrap()
                    .id
                    .clone()
            })
            .collect()
    };
    let all = jobs.list_rings().unwrap();
    let found = jobs.inspect(vec![a.clone(), b.clone()]).unwrap();
    assert_eq!(
        ring_ids(&found.rings),
        ids(&all, &[&all[0].name, &all[2].name, &all[3].name, "Other"])
    );
    // inspect gives the full rings, with their steps, in the order of list_rings().
    assert_eq!(found.rings[0], all[0]);
    assert!(!found.rings[0].steps.is_empty());
    let json = serde_json::to_value(&found).unwrap();
    assert_eq!(
        json["rings"][0]["steps"],
        serde_json::to_value(&all[0].steps).unwrap()
    );
    // A photo after clean is not a PDF, so compress and protect cannot follow.
    let found = jobs.inspect(vec![photo.clone()]).unwrap();
    assert_eq!(ring_ids(&found.rings), ids(&all, &[&all[1].name]));

    // next_tools obeys the order rules.
    let next = |paths: &[&String], steps: &[&str]| {
        let paths = paths.iter().map(|path| path.to_string()).collect();
        jobs.next_tools(paths, steps.iter().map(|step| step.to_string()).collect())
    };
    assert_eq!(
        next(&[&a, &b], &[]).unwrap(),
        jobs.inspect(vec![a.clone(), b.clone()]).unwrap().tools
    );
    let after = next(&[&a, &b], &["merge"]).unwrap();
    assert_eq!(after[0], "compress");
    assert!(
        after.contains(&"protect")
            && after.contains(&"organize")
            && !after.contains(&"merge")
            && !after.contains(&"unlock")
    );
    assert_eq!(next(&[&a], &["protect"]).unwrap(), Vec::<&str>::new());
    assert_eq!(next(&[&a], &["to_markdown"]).unwrap(), Vec::<&str>::new());
    assert!(next(&[&a], &["split"]).unwrap().contains(&"merge"));
    assert_eq!(next(&[&a], &["merge"]), Err(ErrorCode::InvalidOption));
    assert_eq!(next(&[&a], &["unlock"]), Err(ErrorCode::InvalidOption));
    assert_eq!(
        next(&[&photo], &["pdf_to_image"]),
        Err(ErrorCode::InvalidOption)
    );
    // Without files (the editor of a ring): the tools that can follow for some files.
    let any = next(&[], &[]).unwrap();
    assert!(any.contains(&"unlock") && any.contains(&"merge") && any.contains(&"image_to_pdf"));
    let any = next(&[], &["pdf_to_image"]).unwrap();
    assert!(any.contains(&"merge") && any.contains(&"clean"));
    assert!(!any.contains(&"split") && !any.contains(&"image_to_pdf"));
    assert!(!next(&[], &["merge"]).unwrap().contains(&"unlock"));
    assert_eq!(
        next(&[], &["clean", "protect"]).unwrap(),
        Vec::<&str>::new()
    );
    assert_eq!(
        next(&[], &["compress", "unlock"]),
        Err(ErrorCode::InvalidOption)
    );
    assert_eq!(next(&[], &["other"]), Err(ErrorCode::InvalidOption));
    // A tool is only one time in a chain, and a step does not undo the previous step.
    let after = next(&[&photo], &["image_to_pdf"]).unwrap();
    assert!(
        !after.contains(&"pdf_to_image")
            && !after.contains(&"image_to_pdf")
            && after.contains(&"compress")
    );
    assert!(
        !next(&[], &["pdf_to_image"])
            .unwrap()
            .contains(&"image_to_pdf")
    );
    assert!(
        !next(&[&a], &["compress", "clean"])
            .unwrap()
            .contains(&"compress")
    );
    assert!(next(&[&a, &b], &["merge"]).unwrap().contains(&"split"));
    for wrong in [
        &["compress", "compress"][..],
        &["compress", "clean", "compress"],
        &["image_to_pdf", "pdf_to_image"],
        &["pdf_to_image", "image_to_pdf"],
    ] {
        assert_eq!(next(&[], wrong), Err(ErrorCode::InvalidOption), "{wrong:?}");
        let steps: Vec<_> = wrong.iter().map(|tool| (*tool, &[][..])).collect();
        assert!(jobs.save_ring(ring("Wrong", &steps)).is_err(), "{wrong:?}");
    }

    jobs.delete_ring(&new.id).unwrap();
    assert_eq!(jobs.list_rings().unwrap().len(), 4);
    jobs.delete_ring("unknown").unwrap();

    // A damaged file does not stop the app. The first change keeps it in a new file, and no backup is lost.
    fs::write(&file, "{").unwrap();
    assert_eq!(jobs.list_rings().unwrap().len(), 4);
    assert_eq!(fs::read_to_string(&file).unwrap(), "{");
    jobs.delete_ring("unknown").unwrap();
    fs::write(&file, "[").unwrap();
    jobs.save_ring(ring("Again", &[("compress", &[])])).unwrap();
    let read = |name: &str| fs::read_to_string(dir.join("config").join(name)).unwrap();
    assert_eq!(
        (read("rings.damaged.json"), read("rings.damaged-2.json")),
        ("{".into(), "[".into())
    );
    let names: Vec<_> = fs::read_dir(dir.join("config"))
        .unwrap()
        .map(|file| file.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 3, "{names:?}");

    // A ring that is not valid also goes into a backup, so that the next change does not lose it.
    fs::remove_file(dir.join("config/rings.damaged.json")).unwrap();
    let mixed = r#"{"version":1,"rings":[{"id":"a1","name":"Good","steps":[{"tool":"compress","options":{}}]},{"id":"a2","name":"Bad","steps":[{"tool":"future","options":{}}]}]}"#;
    fs::write(&file, mixed).unwrap();
    assert_eq!(jobs.list_rings().unwrap().len(), 1);
    jobs.delete_ring("unknown").unwrap();
    assert_eq!(read("rings.damaged.json"), mixed);
    assert_eq!(jobs.list_rings().unwrap().len(), 1);
    // Two rings with one ID: the second one does not go to the app, and the next change keeps a backup.
    fs::remove_file(dir.join("config/rings.damaged.json")).unwrap();
    let twice = r#"{"version":1,"rings":[{"id":"a1","name":"One","steps":[{"tool":"merge","options":{}}]},{"id":"a1","name":"Two","steps":[{"tool":"compress","options":{}}]}]}"#;
    fs::write(&file, twice).unwrap();
    let rings = jobs.list_rings().unwrap();
    assert_eq!((rings.len(), rings[0].name.as_str()), (1, "One"));
    jobs.delete_ring("unknown").unwrap();
    assert_eq!(read("rings.damaged.json"), twice);
    // A file larger than the limit can be of a newer version: it is an error, and it stays.
    let large = vec![b' '; (1 << 20) + 1];
    fs::write(&file, &large).unwrap();
    assert_eq!(jobs.list_rings(), Err(ErrorCode::UnsupportedFile));
    assert!(jobs.delete_ring("x").is_err());
    assert_eq!(fs::read(&file).unwrap(), large);

    // The rings of a newer version of the app stay as they are.
    let newer = r#"{"version":2,"rings":[],"other":1}"#;
    fs::write(&file, newer).unwrap();
    assert_eq!(jobs.list_rings(), Err(ErrorCode::UnsupportedFile));
    assert!(jobs.save_ring(ring("New", &[("compress", &[])])).is_err());
    assert!(jobs.delete_ring("x").is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), newer);
    assert!(jobs.inspect(vec![a.clone()]).unwrap().rings.is_empty());
    let log = fs::read_to_string(dir.join("logs/jobs.log")).unwrap();
    assert!(log.contains("newer version"), "{log}");

    // The size of the file and of each value has a limit.
    fs::remove_file(&file).unwrap();
    let long = "1,".repeat(MAX_VALUE / 2 + 1);
    let long = &long[..long.len() - 1];
    assert!(
        jobs.save_ring(ring("Long", &[("rotate", &[("pages", long)])]))
            .is_err()
    );
    // The longest rings fit into the file: the number of rings stops first.
    let pages = "1,".repeat(MAX_VALUE / 2 - 1) + "1";
    let pages = [("pages", pages.as_str())];
    let ranges = [("mode", "ranges"), ("pages", pages[0].1)];
    let steps = [
        ("organize", &pages[..]),
        ("extract", &pages[..]),
        ("remove", &pages[..]),
        ("rotate", &pages[..]),
        ("split", &ranges[..]),
    ];
    let mut saved = jobs.list_rings().unwrap().len();
    while saved < 100 {
        jobs.save_ring(ring(&format!("Ring {saved}"), &steps))
            .unwrap();
        saved += 1;
    }
    assert_eq!(
        jobs.save_ring(ring("One more", &[("compress", &[])])),
        Err(ErrorCode::InvalidOption)
    );
    assert!(fs::metadata(&file).unwrap().len() <= 1 << 20);
    assert_eq!(jobs.list_rings().unwrap().len(), 100);
}

#[test]
fn chains_and_rings_on_the_command_line() {
    let dir = folder("cli chains");
    pdf(&dir, "a.pdf", &["uno"]);
    pdf(&dir, "b.pdf", &["dos"]);
    let ringus = |args: &[&str], input: &str| {
        let mut command = app(&dir);
        command
            .args(args)
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command.env("LANG", "es_AR.UTF-8");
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
    let (code, output, errors) = ringus(
        &[
            "--chain", "merge", "compress", "--level", "high", "clean", "-f", "a.pdf", "b.pdf",
        ],
        "",
    );
    assert_eq!((code, errors.as_str()), (0, ""));
    assert!(
        output.trim().ends_with("a-merged-compressed-cleaned.pdf"),
        "{output}"
    );
    assert_eq!(texts(output.trim()), ["uno", "dos"]);
    // The short form, and one tool with -f.
    let (code, _, errors) = ringus(
        &[
            "-c", "rotate", "--angle", "180", "clean", "--files", "a.pdf",
        ],
        "",
    );
    assert_eq!((code, errors.as_str()), (0, ""));
    let (code, output, _) = ringus(&["compress", "-f", "b.pdf"], "");
    assert!(
        code == 0 && output.trim().ends_with("b-compressed.pdf"),
        "{output}"
    );

    // The list shows the command and the name. The language of the presets depends on the system.
    let (code, output, _) = ringus(&["rings"], "");
    assert_eq!(code, 0);
    let first: Vec<_> = output.lines().next().unwrap().split('\t').collect();
    assert!(
        matches!(
            first[..],
            ["ready-to-send", "Ready to send", ..] | ["listo-para-mandar", "Listo para mandar", ..]
        ),
        "{output}"
    );
    let command = first[0].to_owned();
    let (code, output, errors) = ringus(&["ring", &command, "-f", "a.pdf", "b.pdf"], "");
    assert_eq!((code, errors.as_str()), (0, ""));
    assert!(
        output.trim().ends_with("a-merged-compressed.pdf"),
        "{output}"
    );
    // The command line sends the ID of the ring, so run() checks the steps again: the log says "ring":true.
    let log_file = if cfg!(target_os = "macos") {
        dir.join("Library/Logs/io.github.chareca.ringus/jobs.log")
    } else {
        dir.join("io.github.chareca.ringus/logs/jobs.log")
    };
    let last_job = || {
        let log = fs::read_to_string(&log_file).unwrap();
        let line = log
            .lines()
            .rev()
            .find(|line| line.contains(r#""event":"job""#));
        line.unwrap().to_owned()
    };
    assert!(last_job().contains(r#""ring":true"#), "{}", last_job());
    assert_eq!(ringus(&["compress", "a.pdf"], "").0, 0);
    assert!(last_job().contains(r#""ring":false"#), "{}", last_job());
    assert!(ringus(&["rings", "--json"], "").1.contains("\"command\""));

    // The password of a step comes from stdin, never from an argument.
    let (code, output, _) = ringus(
        &[
            "-c",
            "compress",
            "protect",
            "-f",
            "a.pdf",
            "--password-stdin",
        ],
        "1234\n",
    );
    assert_eq!(code, 0);
    let locked = output.trim().to_owned();
    let mut pdf = PdfDocument::open(&locked).unwrap();
    assert!(pdf.needs_password().unwrap() && pdf.authenticate("1234").unwrap());
    // First the password of the input, then the password of each step, in the order of the steps.
    let (code, output, errors) = ringus(
        &["-c", "unlock", "protect", "-f", &locked, "--password-stdin"],
        "1234\n5678\n",
    );
    assert_eq!((code, errors.as_str()), (0, ""));
    let mut pdf = PdfDocument::open(output.trim()).unwrap();
    assert!(pdf.needs_password().unwrap() && pdf.authenticate("5678").unwrap());
    // A file with restrictions that opens without a password: unlock reads no password from stdin.
    let restricted = dir.join("restricted.pdf").to_str().unwrap().to_owned();
    let mut options = mupdf::pdf::PdfWriteOptions::default();
    options
        .set_encryption(mupdf::pdf::Encryption::Aes256)
        .set_owner_password("owner")
        .set_permissions(mupdf::pdf::Permission::PRINT);
    let source = PdfDocument::open(dir.join("a.pdf").to_str().unwrap()).unwrap();
    source.save_with_options(&restricted, options).unwrap();
    let (code, output, errors) = ringus(&["unlock", &restricted, "--password-stdin"], "");
    assert_eq!((code, errors.as_str()), (0, ""));
    let pdf = PdfDocument::open(output.trim()).unwrap();
    assert!(!pdf.needs_password().unwrap() && pdf.permissions().is_all());
    // In a chain, the first line is the new password of protect.
    let (code, output, errors) = ringus(
        &[
            "-c",
            "unlock",
            "protect",
            "-f",
            &restricted,
            "--password-stdin",
        ],
        "9012\n",
    );
    assert_eq!((code, errors.as_str()), (0, ""));
    let mut pdf = PdfDocument::open(output.trim()).unwrap();
    assert!(pdf.needs_password().unwrap() && pdf.authenticate("9012").unwrap());
    let (code, output, _) = ringus(
        &["-c", "compress", "clean", "-f", &locked, "--password-stdin"],
        "1234\n",
    );
    assert_eq!(code, 0);
    let mut pdf = PdfDocument::open(output.trim()).unwrap();
    assert!(pdf.needs_password().unwrap() && pdf.authenticate("1234").unwrap());
    let help = ringus(&["--help"], "").1;
    assert!(help.contains("the password of the input first") && help.contains("ringus --chain"));
    assert!(help.contains("ringus ring ") && !help.contains(" + "));
    // A chain or a ring without passwords does not read stdin.
    let (code, _, errors) = ringus(
        &["-c", "compress", "clean", "-f", "a.pdf", "--password-stdin"],
        "",
    );
    assert_eq!((code, errors.as_str()), (0, ""));
    let (code, _, errors) = ringus(
        &["ring", &command, "-f", "a.pdf", "b.pdf", "--password-stdin"],
        "",
    );
    assert_eq!((code, errors.as_str()), (0, ""));

    // Clear messages, before the question for a password.
    for (args, message) in [
        (
            &["merge", "a.pdf", "b.pdf", "+", "compress"][..],
            "\"+\" is not a file",
        ),
        (
            &["-c", "merge", "a.pdf", "-f", "b.pdf"],
            "write the files after -f",
        ),
        (
            &["-c", "merge", "other", "-f", "a.pdf"],
            "The tool \"other\" does not exist",
        ),
        (&["other", "a.pdf"], "The tool \"other\" does not exist"),
        (
            &["-c", "--level", "high", "compress", "clean", "-f", "a.pdf"],
            "The option --level must follow a tool",
        ),
        (
            &["-c", "compress", "rotate", "--level", "high", "-f", "a.pdf"],
            "The option --level does not exist for rotate",
        ),
        (
            &[
                "-c",
                "compress",
                "protect",
                "--new_password",
                "1",
                "-f",
                "a.pdf",
            ],
            "The option --new_password does not exist for protect",
        ),
        (
            &["-c", "compress", "clean", "a.pdf"],
            "write the files after -f",
        ),
        (&["-c", "compress", "clean"], "A chain needs -f"),
        (
            &["-c", "compress", "-f", "a.pdf"],
            "A chain needs at least 2 tools",
        ),
        (
            &["-c", "compress", "clean", "-f", "a.pdf", "--level", "high"],
            "Write the options of a tool before -f",
        ),
        (&["ring", "-f", "a.pdf"], "Write the command of a ring"),
        (&["merge"], "Write the name of a file"),
        (
            &["split", "a.pdf", "--pages", "1"],
            "--pages works only with --mode ranges",
        ),
        (
            &[
                "-c", "split", "--mode", "each", "--pages", "1", "merge", "-f", "a.pdf",
            ],
            "--pages works only with --mode ranges",
        ),
        (
            &["-c", "protect", "compress", "-f", "a.pdf"],
            "protect can only be the last step",
        ),
        (
            &["-c", "to_markdown", "compress", "-f", "a.pdf"],
            "to_markdown can only be the last step",
        ),
        (
            &["-c", "compress", "unlock", "-f", "a.pdf"],
            "unlock can only be the first step",
        ),
        (
            &["-c", "compress", "compress", "-f", "a.pdf"],
            "compress cannot follow compress",
        ),
        (
            &["-c", "compress", "clean", "compress", "-f", "a.pdf"],
            "compress can be only one time in a chain",
        ),
        (
            &["-c", "pdf_to_image", "image_to_pdf", "-f", "a.pdf"],
            "image_to_pdf cannot follow pdf_to_image",
        ),
    ] {
        let (code, output, errors) = ringus(args, "");
        assert_eq!(code, 2, "{args:?}: {errors}");
        assert!(
            errors.contains(message) && !errors.contains("New password") && output.is_empty(),
            "{args:?}: {errors}"
        );
    }
    let (code, _, errors) = ringus(&["ring", "no-ring", "-f", "a.pdf"], "");
    assert!(code == 1 && errors.contains("ringus rings"), "{errors}");
}

/// The frontend (src/commands.ts) tests the same file: the two sides must give the same command names.
#[test]
fn command_names_agree_with_the_frontend() {
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("../../src/command-cases.json")).unwrap();
    let none = std::collections::HashSet::new();
    for case in cases["fromName"].as_array().unwrap() {
        let (name, expected) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
        assert_eq!(ringus::tools::command_from(name, &none), expected, "{name}");
    }
    for (key, valid) in [("valid", true), ("invalid", false)] {
        for command in cases[key].as_array().unwrap() {
            let command = command.as_str().unwrap();
            assert_eq!(ringus::tools::valid_command(command), valid, "{command}");
        }
    }
}
