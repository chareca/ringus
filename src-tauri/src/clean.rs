//! Removes the metadata of PDF files and photos. The pages and the pixels stay, without a new encoding.

use mupdf::{
    Buffer,
    pdf::{PdfDocument, PdfObject},
};

use crate::{
    tools::{ErrorCode, Failure},
    worker::Result,
};

/// The comments that have an author (T) in a PDF.
const MARKUP: [&str; 18] = [
    "Popup",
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
        // These keys are metadata only in these objects. In a dictionary of resources, they are names of fonts,
        // images...
        let (kind, subtype) = (name(&object, "Type")?, name(&object, "Subtype")?);
        let (kind, subtype) = (kind.as_deref(), subtype.as_deref());
        if matches!(kind, Some("Catalog" | "Page")) || subtype == Some("Form") {
            object.dict_delete("PieceInfo")?;
            object.dict_delete("LastModified")?;
        }
        match kind {
            Some("Page") => object.dict_delete("Thumb")?,
            Some("Catalog") => object.dict_delete("SpiderInfo")?,
            _ => {}
        }
        if let Some(metadata) = object.get_dict("Metadata")?
            && metadata.is_stream()?
            && (name(&metadata, "Type")?.as_deref() == Some("Metadata")
                || name(&metadata, "Subtype")?.as_deref() == Some("XML"))
        {
            object.dict_delete("Metadata")?;
        }
        if let Some(kind) = subtype
            && object
                .get_dict("Rect")?
                .is_some_and(|rect| rect.is_array().unwrap_or(false))
        {
            for key in ["M", "CreationDate", "NM", "Subj"] {
                object.dict_delete(key)?;
            }
            // In a field (Widget), T is the name of the field, not the author.
            if MARKUP.contains(&kind) {
                object.dict_delete("T")?;
            }
        }
        if object.is_stream()? {
            // The dates of an attached file. The file itself stays as it is.
            if let Some(mut params) = object.get_dict("Params")? {
                params.dict_delete("CreationDate")?;
                params.dict_delete("ModDate")?;
            }
            image(pdf, &mut object)?;
        }
    }
    Ok(())
}

/// JPEG and JPEG 2000 images can contain metadata. An image that this code cannot clean stops the job.
fn image(pdf: &PdfDocument, object: &mut PdfObject) -> Result<()> {
    let mut filters = Vec::new();
    match object.get_dict("Filter")? {
        Some(filter) if filter.is_array()? => {
            for index in 0..filter.len()? as i32 {
                filters.extend(filter.get_array(index)?);
            }
        }
        filter => filters.extend(filter),
    }
    let Some(last) = filters.pop() else {
        return inline(object);
    };
    let clean: fn(&[u8]) -> Option<Vec<u8>> = match last.as_name()?.as_slice() {
        b"DCTDecode" => jpeg,
        b"JPXDecode" => jpx,
        _ => return inline(object),
    };
    let data = if filters.is_empty() {
        object.read_raw_stream()?
    } else {
        // For a moment the stream has only the other filters. Then MuPDF decodes them, and not the image.
        let parameters = object.get_dict("DecodeParms")?;
        let (mut first, mut list) = (pdf.new_array()?, pdf.new_array()?);
        for (index, filter) in filters.into_iter().enumerate() {
            first.array_push(filter)?;
            if let Some(parameters) = &parameters
                && parameters.is_array()?
            {
                let value = parameters.get_array(index as i32)?;
                list.array_push(value.unwrap_or_else(PdfObject::new_null))?;
            }
        }
        let last_parameters = match &parameters {
            Some(parameters) if parameters.is_array()? => {
                parameters.get_array(parameters.len()? as i32 - 1)?
            }
            _ => None,
        };
        object.dict_put("Filter", first)?;
        object.dict_put("DecodeParms", list)?;
        let data = object.read_stream()?;
        object.dict_put("Filter", last)?;
        match last_parameters.filter(|value| !value.is_null().unwrap_or(true)) {
            Some(value) => object.dict_put("DecodeParms", value)?,
            None => object.dict_delete("DecodeParms")?,
        }
        data
    };
    let clean =
        clean(&data).ok_or_else(|| Failure::new(ErrorCode::DamagedFile, "image metadata"))?;
    object.write_raw_stream_buffer(&Buffer::from_copied_bytes(&clean)?)?;
    Ok(())
}

/// A content stream can contain an image (BI ... ID ... EI). A JPEG or JPEG 2000 inline image can contain
/// metadata, and its removal must change the content stream. This is rare, so the job stops.
fn inline(object: &PdfObject) -> Result<()> {
    let (kind, subtype) = (name(object, "Type")?, name(object, "Subtype")?);
    if matches!(kind.as_deref(), Some("EmbeddedFile" | "Metadata"))
        || subtype.as_deref() == Some("Image")
    {
        return Ok(());
    }
    match inline_problem(&object.read_stream()?) {
        Some(Problem::Jpeg) => Err(Failure::new(ErrorCode::UnsupportedFile, "image metadata")),
        // repair does not help here, so this is not a damaged file.
        Some(Problem::Boundary) => Err(Failure::new(
            ErrorCode::UnsupportedFile,
            "inline image boundary",
        )),
        None => Ok(()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Problem {
    /// A JPEG or JPEG 2000 inline image.
    Jpeg,
    /// An inline image whose end is not certain.
    Boundary,
}

#[cfg(test)]
fn jpeg_inline(content: &[u8]) -> bool {
    inline_problem(content).is_some()
}

/// True if the content has a JPEG or JPEG 2000 inline image, or an inline image whose end is not certain.
/// The data of an inline image is binary, so this code never guesses its end: after an uncertain image,
/// a later image could be a JPEG.
fn inline_problem(content: &[u8]) -> Option<Problem> {
    let mut at = 0;
    while let Some(token) = next_token(content, &mut at) {
        if token != b"BI" {
            continue;
        }
        let mut dictionary = Vec::new();
        loop {
            match next_token(content, &mut at) {
                Some(b"ID") => break,
                Some(token) => dictionary.push(token),
                None => return Some(Problem::Boundary),
            }
        }
        match image_end(&dictionary, content, at) {
            Ok(end) => at = end,
            Err(problem) => return Some(problem),
        }
    }
    None
}

const SPACE: &[u8] = b"\0\t\n\x0c\r ";

/// The next token of a content stream: a name, a number, an operator, "[", "]", "<<", ">>", "{", "}",
/// "()" for a literal string and "<>" for a hex string. Comments do not give a token.
fn next_token<'a>(content: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    let delimiter = |byte: u8| b"()<>[]{}/%".contains(&byte);
    let end = content.len();
    loop {
        let byte = *content.get(*at)?;
        let start = *at;
        *at += 1;
        match byte {
            _ if SPACE.contains(&byte) => {}
            b'%' => {
                let line = content[*at..]
                    .iter()
                    .position(|next| b"\r\n".contains(next));
                *at = line.map_or(end, |line| *at + line);
            }
            b'(' => {
                // Nested parentheses, and a backslash escapes the next byte.
                let mut depth = 1;
                while *at < end && depth > 0 {
                    match content[*at] {
                        b'\\' => *at += 1,
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        _ => {}
                    }
                    *at += 1;
                }
                return Some(b"()");
            }
            b'<' | b'>' if content.get(*at) == Some(&byte) => {
                *at += 1;
                return Some(&content[start..*at]);
            }
            b'<' => {
                let close = content[*at..].iter().position(|next| *next == b'>');
                *at = close.map_or(end, |close| *at + close + 1);
                return Some(b"<>");
            }
            _ if byte == b'/' || !delimiter(byte) => {
                while *at < end && !SPACE.contains(&content[*at]) && !delimiter(content[*at]) {
                    *at += 1;
                }
                return Some(&content[start..*at]);
            }
            _ => return Some(&content[start..*at]),
        }
    }
}

/// The end of the data of an inline image, if it is certain. `at` is the place after "ID".
/// None: a JPEG or JPEG 2000 image, or an end that only a decoder can find (for example Flate without /L).
fn image_end(
    dictionary: &[&[u8]],
    content: &[u8],
    at: usize,
) -> std::result::Result<usize, Problem> {
    let filters = filters(dictionary);
    let jpeg = [&b"/DCT"[..], b"/DCTDecode", b"/JPX", b"/JPXDecode"];
    if filters.iter().any(|filter| jpeg.contains(filter)) {
        return Err(Problem::Jpeg);
    }
    data_end(dictionary, &filters, content, at).ok_or(Problem::Boundary)
}

fn filters<'a>(dictionary: &[&'a [u8]]) -> Vec<&'a [u8]> {
    let key = dictionary
        .iter()
        .position(|token| matches!(*token, b"/F" | b"/Filter"));
    let Some(key) = key else {
        return Vec::new();
    };
    let value = &dictionary[key + 1..];
    match value.first().copied() {
        Some([b'[']) => value[1..]
            .iter()
            .take_while(|token| **token != b"]")
            .copied()
            .collect(),
        Some(name) if name.starts_with(b"/") => vec![name],
        _ => Vec::new(),
    }
}

/// The end of the data, if it is certain.
fn data_end(dictionary: &[&[u8]], filters: &[&[u8]], content: &[u8], at: usize) -> Option<usize> {
    // The entries: a key, then one value, or a list or a dictionary.
    let mut entries: Vec<(&[u8], Vec<&[u8]>)> = Vec::new();
    let mut tokens = dictionary.iter();
    while let Some(key) = tokens.next() {
        let mut value = Vec::new();
        let mut depth = 0_i32;
        for token in tokens.by_ref() {
            value.push(*token);
            depth += match *token {
                b"[" | b"<<" => 1,
                b"]" | b">>" => -1,
                _ => 0,
            };
            if depth <= 0 {
                break;
            }
        }
        entries.push((key, value));
    }
    let get = |keys: [&[u8]; 2]| {
        let found = entries.iter().find(|(key, _)| keys.contains(key));
        found.map_or(&[][..], |(_, value)| &value[..])
    };
    let number = |keys: [&[u8]; 2]| match get(keys) {
        [value] => std::str::from_utf8(value).ok()?.parse::<usize>().ok(),
        _ => None,
    };
    // One space follows "ID". Then the data starts.
    let start = at + usize::from(SPACE.contains(content.get(at)?));
    let end = if let Some(length) = number([b"/L", b"/Length"]) {
        start.checked_add(length)?
    } else {
        match filters.first().copied() {
            Some(b"/AHx" | b"/ASCIIHexDecode") => {
                start + content[start..].iter().position(|byte| *byte == b'>')? + 1
            }
            Some(b"/A85" | b"/ASCII85Decode") => {
                start + content[start..].windows(2).position(|pair| pair == b"~>")? + 2
            }
            Some(b"/Fl" | b"/FlateDecode") => start + zlib_length(&content[start..])?,
            Some(_) => return None,
            None => {
                let mask = get([b"/IM", b"/ImageMask"]) == [b"true"];
                let (bits, components) = if mask {
                    (1, 1)
                } else {
                    let components = match get([b"/CS", b"/ColorSpace"]) {
                        [b"/G" | b"/DeviceGray"] => 1,
                        [b"/RGB" | b"/DeviceRGB"] => 3,
                        [b"/CMYK" | b"/DeviceCMYK"] => 4,
                        [b"[", b"/I" | b"/Indexed", ..] => 1,
                        _ => return None,
                    };
                    (number([b"/BPC", b"/BitsPerComponent"])?, components)
                };
                let (width, height) = (number([b"/W", b"/Width"])?, number([b"/H", b"/Height"])?);
                let row = width
                    .checked_mul(bits)?
                    .checked_mul(components)?
                    .div_ceil(8);
                start.checked_add(row.checked_mul(height)?)?
            }
        }
    };
    (end <= content.len()).then_some(end)
}

/// The length of a zlib stream: the decoder stops at its end. None: damaged data, or more than 256 MB of pixels.
fn zlib_length(data: &[u8]) -> Option<usize> {
    let mut decoder = flate2::Decompress::new(true);
    let mut output = vec![0; 64 * 1024];
    loop {
        let (read, written) = (decoder.total_in(), decoder.total_out());
        let status = decoder
            .decompress(
                &data[read as usize..],
                &mut output,
                flate2::FlushDecompress::None,
            )
            .ok()?;
        match status {
            flate2::Status::StreamEnd => return usize::try_from(decoder.total_in()).ok(),
            _ if decoder.total_out() > 256 << 20 => return None,
            // No progress: the data ends before the end of the stream.
            _ if (decoder.total_in(), decoder.total_out()) == (read, written) => return None,
            _ => {}
        }
    }
}

/// JPEG 2000 without the boxes of metadata (XML, UUID, UUID lists, labels and associations)
/// and without the comments (COM) of the main header of the codestream.
/// ponytail: a comment in the header of a tile part stays. Its removal changes the length of the tile part.
pub fn jpx(data: &[u8]) -> Option<Vec<u8>> {
    if data.starts_with(&[0xFF, 0x4F]) {
        return codestream(data);
    }
    if !data.starts_with(b"\0\0\0\x0CjP  ") {
        return None;
    }
    let mut clean = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let size = u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize;
        let kind = data.get(at + 4..at + 8)?;
        let end = match size {
            0 => data.len(),
            1 => at.checked_add(
                usize::try_from(u64::from_be_bytes(
                    data.get(at + 8..at + 16)?.try_into().ok()?,
                ))
                .ok()?,
            )?,
            _ => at.checked_add(size)?,
        };
        let part = data
            .get(at..end)
            .filter(|part| part.len() >= 8 + 8 * usize::from(size == 1))?;
        if kind == b"jp2c" {
            let header = if size == 1 { 16 } else { 8 };
            let content = codestream(&part[header..])?;
            match u32::try_from(content.len() + 8) {
                Ok(size) => {
                    clean.extend(size.to_be_bytes());
                    clean.extend(b"jp2c");
                }
                Err(_) => {
                    clean.extend(1_u32.to_be_bytes());
                    clean.extend(b"jp2c");
                    clean.extend((content.len() as u64 + 16).to_be_bytes());
                }
            }
            clean.extend(content);
        } else if !matches!(kind, b"xml " | b"uuid" | b"uinf" | b"lbl " | b"asoc") {
            clean.extend(part);
        }
        at = end;
    }
    Some(clean)
}

/// A codestream without the comments of its main header. The main header ends at the first tile part (SOT).
/// Its segments contain no offsets, so the removal of a segment does not change the other data.
fn codestream(data: &[u8]) -> Option<Vec<u8>> {
    let mut clean = data
        .get(..2)
        .filter(|start| *start == [0xFF, 0x4F])?
        .to_vec();
    let mut at = 2;
    // The main header must end with a tile part. If not, the codestream has no image data.
    loop {
        if data.get(at..at + 2)? == [0xFF, 0x90] {
            clean.extend(&data[at..]);
            break;
        }
        let length = usize::from(u16::from_be_bytes([*data.get(at + 2)?, *data.get(at + 3)?]));
        let part = data
            .get(at..at + 2 + length)
            .filter(|_| length >= 2 && data[at] == 0xFF)?;
        if part[1] != 0x64 {
            clean.extend(part);
        }
        at += part.len();
    }
    Some(clean)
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
                // Fill bytes (0xFF) can come before a restart marker.
                let mut next = at + 1;
                while data.get(next) == Some(&0xFF) {
                    next += 1;
                }
                match *data.get(next)? {
                    0x00 | 0xD0..=0xD7 => at = next + 1,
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

    let head = b"\0\0\0\x0CjP  \r\n\x87\n";
    let large = b"\0\0\0\x01xml \0\0\0\0\0\0\0\x11x";
    let rest = b"\0\0\0\0jp2c\xFF\x4F\xFF\x64\0\x05\0\x01x\xFF\x90\xFF\x64";
    let clean = b"\0\0\0\x0Ejp2c\xFF\x4F\xFF\x90\xFF\x64";
    assert_eq!(
        jpx(&[&head[..], large, rest].concat()).unwrap(),
        [&head[..], clean].concat()
    );
    assert_eq!(jpx(b"\xFF\x4F\xFF\x64\0\x09"), None);
    assert_eq!(jpx(&[&head[..], &large[..15]].concat()), None);
    assert_eq!(jpx(&[&head[..], b"\0\0\0\x05xml "].concat()), None);
    let tile = b"\xFF\x4F\xFF\x51\0\x02\xFF\x90";
    assert_eq!(jpx(tile).unwrap(), tile);
    // A codestream that ends before its first tile part has no image data.
    assert_eq!(jpx(b"\xFF\x4F\xFF\x51\0\x02"), None);
    assert_eq!(jpx(b"\xFF\x4F\xFF\x51"), None);
    // A restart marker with fill bytes is part of the compressed pixels.
    let restart = b"\xFF\xD8\xFF\xDA\0\x02\x12\xFF\xFF\xD0\x34\xFF\xD9";
    assert_eq!(jpeg(restart).unwrap(), restart);
    assert!(jpeg_inline(b"q BI /W 1 /H 1 /F /DCT ID \xFF\xD8 EI Q"));
    assert!(jpeg_inline(b"BI/F[/AHx/JPXDecode]ID x EI"));
    // Text, hex strings and comments that look like an inline image are not one.
    assert!(!jpeg_inline(
        b"BT (Use BI /F /DCTDecode ID as an example) Tj ET"
    ));
    assert!(!jpeg_inline(
        b"BT (a \\) (b) BI /F /DCT ID) Tj (c\\\\) Tj ET"
    ));
    assert!(!jpeg_inline(
        b"BT <4249202F4443> Tj ET % BI /F /DCT ID\nq Q"
    ));
    assert!(jpeg_inline(
        b"BT (x (y) z) Tj ET % note\nBI /W 1 /F /JPX ID \x00 EI"
    ));
    assert!(!jpeg_inline(
        b"q BI /W 1 /H 1 /CS /G /BPC 8 ID \x80 EI Q BT (BIG /DCT text ID) Tj ET"
    ));
    // The pixels of an image without a filter can contain " EI (". The length of the data is exact,
    // so the JPEG image after it stops the job.
    let tricky = b"q BI /W 8 /H 1 /CS /G /BPC 8 ID \x00\x20\x45\x49\x20\x28\x01\x02 EI Q ";
    assert!(!jpeg_inline(tricky));
    let jpeg_after = [
        &tricky[..],
        b"q BI /W 1 /H 1 /CS /RGB /BPC 8 /F /DCT ID \xFF\xD8\xFF\xE1 EI Q",
    ]
    .concat();
    assert!(jpeg_inline(&jpeg_after));
    // Rows round up to whole bytes. An image mask has 1 bit for each pixel.
    assert!(!jpeg_inline(
        b"BI /W 9 /H 2 /IM true ID \x45\x49\x20\x28 EI BI /W 1 /H 1 /CS /G /BPC 8 ID x EI"
    ));
    assert!(!jpeg_inline(
        b"BI /W 2 /H 1 /CS [/I /RGB 1 <00FF00 0000FF>] /BPC 8 ID \x01\x00 EI"
    ));
    // ASCIIHex and ASCII85 data end at their own markers. A length (PDF 2.0) is exact for each filter.
    assert!(!jpeg_inline(
        b"BI /W 2 /H 1 /CS /G /BPC 8 /F /AHx ID 20 E0> EI"
    ));
    assert!(!jpeg_inline(
        b"BI /W 2 /H 1 /CS /G /BPC 8 /F [/A85 /Fl] ID 9jqo^~> EI"
    ));
    assert!(!jpeg_inline(
        b"BI /W 2 /H 1 /CS /G /BPC 8 /F /Fl /L 3 ID \x20EI EI"
    ));
    // The end is not certain: the job stops.
    for unknown in [
        &b"BI /W 2 /H 1 /CS /G /BPC 8 /F /Fl ID xy EI"[..],
        b"BI /W 2 /H 1 /CS /CS0 /BPC 8 ID xy EI",
        b"BI /W 2 /H 1 /CS /G ID xy EI",
        b"BI /W 2 /H 1 /CS /G /BPC 8 ID x",
        b"BI /W 2 /H 1 /CS /G /BPC 8",
        b"BI /W 99999999999 /H 99999999999 /CS /G /BPC 8 ID xy EI",
    ] {
        assert!(jpeg_inline(unknown), "{}", String::from_utf8_lossy(unknown));
    }
    // Flate data has an exact end: the end of the zlib stream, also with " EI (" in the data.
    use std::io::Write;
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::none());
    zlib.write_all(b"\x00\x20\x45\x49\x20\x28\x01\x02").unwrap();
    let flate = [
        &b"q BI /W 8 /H 1 /CS /G /BPC 8 /F /Fl ID "[..],
        &zlib.finish().unwrap(),
        b" EI Q ",
    ]
    .concat();
    assert_eq!(inline_problem(&flate), None);
    let jpeg_after = [&flate[..], b"BI /W 1 /H 1 /F /DCT ID \xFF\xD8 EI"].concat();
    assert_eq!(inline_problem(&jpeg_after), Some(Problem::Jpeg));
    // Damaged Flate data, LZW and RunLength: the end is not certain.
    for unknown in [
        &b"BI /W 2 /H 1 /CS /G /BPC 8 /F /Fl ID xy EI"[..],
        b"BI /W 2 /H 1 /CS /G /BPC 8 /F /LZW ID xy EI",
        b"BI /W 2 /H 1 /CS /G /BPC 8 /F /RL ID xy EI",
    ] {
        assert_eq!(inline_problem(unknown), Some(Problem::Boundary));
    }
}
