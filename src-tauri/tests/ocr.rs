use std::{env, fs, path::Path};

use mupdf::{DocumentWriter, Matrix, pdf::PdfDocument};

/// A PDF with one line of text. It has no xref table, so MuPDF must also repair it.
fn pdf_with_text(text: &str) -> Vec<u8> {
    let latin1: Vec<u8> = text.chars().map(|c| u8::try_from(c).unwrap()).collect();
    let mut stream = b"BT /F 24 Tf 40 100 Td (".to_vec();
    stream.extend(latin1);
    stream.extend(b") Tj ET");
    let mut pdf = b"%PDF-1.7
1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj
2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj
3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 500 200]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>> endobj
5 0 obj <</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>> endobj
"
    .to_vec();
    pdf.extend(format!("4 0 obj <</Length {}>> stream\n", stream.len()).bytes());
    pdf.extend(stream);
    pdf.extend(b"\nendstream endobj\ntrailer <</Root 1 0 R>>\n");
    pdf
}

/// The OCR writer draws each page as an image. Thus the text that the test finds comes from the OCR.
#[test]
fn ocr_reads_spanish_from_a_folder_with_an_accent() {
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.tools/tessdata");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("José");
    fs::create_dir_all(&dir).unwrap();
    fs::copy(models.join("spa.traineddata"), dir.join("spa.traineddata"))
        .expect("run scripts/tessdata.sh first");
    // MuPDF splits its options at each comma, so a full path is not safe in the options.
    env::set_current_dir(&dir).unwrap();

    let input =
        PdfDocument::from_copied_bytes(&pdf_with_text("El niño pidió café en la montaña")).unwrap();
    let mut writer =
        DocumentWriter::with_ocr("ocr.pdf", "resolution=300,ocr-language=spa,ocr-datadir=.")
            .unwrap();
    for page in input.pages().unwrap() {
        let page = page.unwrap();
        let out = writer.begin_page(page.bounds().unwrap()).unwrap();
        page.run(&out, &Matrix::IDENTITY).unwrap();
        out.end().unwrap();
    }
    writer.close().unwrap();

    let output = PdfDocument::open("ocr.pdf").unwrap();
    let text = output
        .load_page(0)
        .unwrap()
        .text(Default::default())
        .unwrap();
    assert!(
        text.contains("niño pidió café en la montaña"),
        "OCR text: {text:?}"
    );
}
