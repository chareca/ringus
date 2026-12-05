//! Removes the metadata of PDF files and photos. The pages and the pixels stay, without a new encoding.

use mupdf::{
    Buffer,
    pdf::{PdfDocument, PdfObject},
};

use crate::worker::Result;

/// The keys of hidden data in each object: XMP, the data of other programs, dates and thumbnails.
const HIDDEN: [&str; 5] = [
    "Metadata",
    "PieceInfo",
    "LastModified",
    "Thumb",
    "SpiderInfo",
];
/// The comments that have an author (T) in a PDF.
const MARKUP: [&str; 17] = [
    "Text",
    "FreeText",
    "Line",
    "Square",
    "Circle",
    "Polygon",
    "PolyLine",
    "Highlight",
    "Underline",
    "Squiggly",
    "StrikeOut",
    "Stamp",
    "Caret",
    "Ink",
    "FileAttachment",
    "Sound",
    "Redact",
];
/// The PNG chunks that the image needs. Text, EXIF, times and unknown chunks do not stay.
const PNG_CHUNKS: [&[u8]; 18] = [
    b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"cHRM", b"gAMA", b"iCCP", b"sBIT", b"sRGB",
    b"cICP", b"mDCV", b"cLLI", b"bKGD", b"pHYs", b"acTL", b"fcTL", b"fdAT",
];

/// Removes the document information, the XMP and the hidden data of all the objects.
/// An encrypted document keeps its ID, because the key uses it.
pub fn pdf(pdf: &mut PdfDocument, encrypted: bool) -> Result<()> {
    let mut trailer = pdf.trailer()?;
    trailer.dict_delete("Info")?;
    if !encrypted {
        trailer.dict_delete("ID")?;
    }
    for number in 1..pdf.count_objects()? as i32 {
        // The reference, not the resolved value: only the reference knows its stream.
        let mut object = pdf.new_indirect(number, 0)?;
        if !matches!(object.resolve(), Ok(Some(_))) || !object.is_dict()? {
            continue;
        }
        for key in HIDDEN {
            object.dict_delete(key)?;
        }
        if let Some(kind) = name(&object, "Subtype")?
            && object.get_dict("Rect")?.is_some()
        {
            object.dict_delete("M")?;
            object.dict_delete("CreationDate")?;
            // In a field (Widget), T is the name of the field, not the author.
            if MARKUP.contains(&kind.as_str()) {
                object.dict_delete("T")?;
            }
        }
        if object.is_stream()? && name(&object, "Filter")?.as_deref() == Some("DCTDecode") {
            let raw = object.read_raw_stream()?;
            if let Some(clean) = jpeg(&raw).filter(|clean| *clean != raw) {
                object.write_raw_stream_buffer(&Buffer::from_copied_bytes(&clean)?)?;
            }
        }
    }
    Ok(())
}

fn name(object: &PdfObject, key: &str) -> Result<Option<String>> {
    match object.get_dict(key)? {
        Some(value) if value.is_name()? => Ok(Some(
            String::from_utf8_lossy(&value.as_name()?).into_owned(),
        )),
        _ => Ok(None),
    }
}

/// A JPEG file without EXIF, XMP, IPTC, comments, thumbnails and the data after its end.
/// Only the orientation of the EXIF data stays, so the photo does not turn. None: the file is not complete.
pub fn jpeg(data: &[u8]) -> Option<Vec<u8>> {
    if !data.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut clean = vec![0xFF, 0xD8];
    let mut at = 2;
    loop {
        // Fill bytes (0xFF) can come before a marker.
        while data.get(at..at + 2) == Some(&[0xFF, 0xFF]) {
            at += 1;
        }
        if *data.get(at)? != 0xFF {
            return None;
        }
        let marker = *data.get(at + 1)?;
        match marker {
            0xD9 => {
                clean.extend([0xFF, 0xD9]);
                return Some(clean);
            }
            0x01 | 0xD0..=0xD7 => {
                clean.extend(&data[at..at + 2]);
                at += 2;
                continue;
            }
            _ => {}
        }
        let length = usize::from(u16::from_be_bytes([*data.get(at + 2)?, *data.get(at + 3)?]));
        let part = data.get(at..at + 2 + length).filter(|_| length >= 2)?;
        let body = &part[4..];
        match marker {
            // JFIF without its thumbnail. JFXX contains only a thumbnail.
            0xE0 if body.starts_with(b"JFIF\0") && body.len() >= 14 => {
                clean.extend(segment(0xE0, &[&body[..12], &[0, 0]].concat()));
            }
            0xE1 if body.starts_with(b"Exif\0\0") => {
                if let Some(turn) = orientation(&body[6..]).filter(|turn| *turn != 1) {
                    clean.extend(segment(0xE1, &[b"Exif\0\0", &exif(turn)[..]].concat()));
                }
            }
            0xE2 if body.starts_with(b"ICC_PROFILE\0") => clean.extend(part),
            // The color transform of Adobe.
            0xEE if body.starts_with(b"Adobe") => clean.extend(part),
            0xE0..=0xEF | 0xFE => {}
            _ => clean.extend(part),
        }
        at += part.len();
        if marker == 0xDA {
            // The compressed pixels continue until the next marker. 0xFF00 and the restart markers are part of them.
            let start = at;
            loop {
                at += data.get(at..)?.iter().position(|byte| *byte == 0xFF)?;
                match *data.get(at + 1)? {
                    0x00 | 0xD0..=0xD7 => at += 2,
                    _ => break,
                }
            }
            clean.extend(&data[start..at]);
        }
    }
}

fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
    let mut part = vec![0xFF, marker];
    part.extend(
        u16::try_from(body.len() + 2)
            .unwrap_or(u16::MAX)
            .to_be_bytes(),
    );
    part.extend(body);
    part
}

/// A PNG file with only the chunks that the image needs. An eXIf chunk keeps only the orientation.
pub fn png(data: &[u8]) -> Option<Vec<u8>> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1A\n";
    if !data.starts_with(SIGNATURE) {
        return None;
    }
    let mut clean = SIGNATURE.to_vec();
    let mut at = SIGNATURE.len();
    loop {
        let length = u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize;
        let chunk = data.get(at..at.checked_add(length)?.checked_add(12)?)?;
        let kind = &chunk[4..8];
        if kind == b"eXIf" {
            if let Some(turn) = orientation(&chunk[8..8 + length]).filter(|turn| *turn != 1) {
                let exif = exif(turn);
                clean.extend((exif.len() as u32).to_be_bytes());
                clean.extend(b"eXIf");
                clean.extend(&exif);
                clean.extend(crc(&[&b"eXIf"[..], &exif].concat()).to_be_bytes());
            }
        } else if PNG_CHUNKS.contains(&kind) {
            clean.extend(chunk);
        }
        at += chunk.len();
        if kind == b"IEND" {
            return Some(clean);
        }
    }
}

/// The orientation (EXIF tag 274) in the first list of TIFF data.
fn orientation(tiff: &[u8]) -> Option<u16> {
    let big = match tiff.get(..4)? {
        b"II*\0" => false,
        b"MM\0*" => true,
        _ => return None,
    };
    let number = |at: usize, size: usize| {
        let bytes = tiff.get(at..at.checked_add(size)?)?;
        let value = |bytes: &[u8]| {
            bytes
                .iter()
                .fold(0_usize, |sum, byte| sum << 8 | usize::from(*byte))
        };
        Some(if big {
            value(bytes)
        } else {
            value(&bytes.iter().rev().copied().collect::<Vec<_>>())
        })
    };
    let list = number(4, 4)?;
    (0..number(list, 2)?).find_map(|index| {
        let entry = list + 2 + 12 * index;
        let found = number(entry, 2)? == 0x0112 && number(entry + 2, 2)? == 3;
        found
            .then(|| number(entry + 8, 2))?
            .and_then(|turn| u16::try_from(turn).ok())
            .filter(|turn| (1..=8).contains(turn))
    })
}

/// EXIF data with only the orientation.
fn exif(orientation: u16) -> Vec<u8> {
    let mut tiff = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    tiff.extend(orientation.to_le_bytes());
    tiff.extend([0; 6]);
    tiff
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

#[test]
fn the_orientation_stays_and_an_incomplete_file_fails() {
    assert_eq!(orientation(&exif(6)), Some(6));
    let mut big = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x08\0\0\0\0\0\0".to_vec();
    assert_eq!(orientation(&big), Some(8));
    big[11] = 0x13;
    assert_eq!(orientation(&big), None);
    assert_eq!(orientation(b"II*\0\xFF\xFF\xFF\xFF"), None);
    assert_eq!(crc(b"IEND"), 0xAE42_6082);

    let jpeg_file = b"\xFF\xD8\xFF\xFE\0\x05abc\xFF\xDA\0\x02\x12\xFF\0\x34\xFF\xD3\x56\xFF\xD9xyz";
    assert_eq!(
        jpeg(jpeg_file).unwrap(),
        b"\xFF\xD8\xFF\xDA\0\x02\x12\xFF\0\x34\xFF\xD3\x56\xFF\xD9"
    );
    for end in 0..jpeg_file.len() - 4 {
        assert_eq!(jpeg(&jpeg_file[..end]), None, "{end}");
    }
    assert_eq!(jpeg(b"\xFF\xD8\xFF\xE1\0\x00"), None);
    assert_eq!(png(b"\x89PNG\r\n\x1A\n\xFF\xFF\xFF\xFFIEND"), None);
}
