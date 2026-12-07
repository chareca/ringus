//! Removes the metadata of PDF files and photos. The pages and the pixels stay, without a new encoding.
//! clean refuses an encrypted PDF with a /Crypt filter on a stream that is not XMP (has_crypt_filter), and
//! an encrypted result that still has a /Crypt stream (streams_to_check).

use mupdf::{
    Buffer,
    pdf::{PdfDocument, PdfObject},
};

use std::collections::{BTreeMap, HashMap, HashSet};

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
        return Ok(());
    };
    let clean: fn(&[u8]) -> Option<Vec<u8>> = match last.as_name()?.as_slice() {
        // MuPDF also reads /DCT on a stream (pdf-stream.c). JPXDecode has no short name.
        b"DCTDecode" | b"DCT" => jpeg_in_pdf,
        b"JPXDecode" => jpx,
        _ => return Ok(()),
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

/// The keys whose value is a stream of data, not content (ISO 32000-2): font programs and character maps,
/// images, masks and JBIG2 globals, color profiles, functions, halftones and shadings, metadata and private
/// data, scripts and form data, sounds and other media, 3D data, and the data of signatures (DSS, VRI).
/// A stream under one of these keys keeps its bytes. Its role does not come from its own keys, which a person
/// can write as they like.
const DATA_KEYS: [&str; 55] = [
    // Fonts.
    "FontFile",
    "FontFile2",
    "FontFile3",
    "ToUnicode",
    "CIDToGIDMap",
    "CIDSet",
    "Encoding",
    "UseCMap",
    // Images and masks.
    "SMask",
    "Mask",
    "JBIG2Globals",
    "Image",
    "Alternates",
    // Color.
    "DestOutputProfile",
    "Lookup",
    // Functions, halftones and shadings.
    "Function",
    "Functions",
    "TR",
    "TR2",
    "BG",
    "BG2",
    "UCR",
    "UCR2",
    "HT",
    "TransferFunction",
    "SpotFunction",
    "Shading",
    // Metadata and private data.
    "Metadata",
    "Thumb",
    "Private",
    "Data",
    "PieceInfo",
    // Scripts, form data and text values.
    "JS",
    "XFA",
    "V",
    "DV",
    "RV",
    "PS",
    // Media and 3D. D is content in /AP (see CONTENT_PARENTS). Elsewhere it is data, for example in a media clip.
    "Sound",
    "Poster",
    "D",
    "3DD",
    "Stream",
    "Asset",
    // Signatures and their validation data.
    "Certs",
    "OCSPs",
    "CRLs",
    "Cert",
    "OCSP",
    "CRL",
    "TS",
    "Reference",
    // The rich text of comments.
    "RC",
    // Embedded files.
    "EmbeddedFile",
    "AF",
];
/// The dictionaries whose values are data: embedded files, related files, the colorants of a halftone.
const DATA_PARENTS: [&str; 3] = ["EF", "RF", "HT"];
/// The places where a stream is content: contents of pages, icons of fields and groups of soft masks.
const CONTENT_KEYS: [&str; 5] = ["I", "RI", "IX", "G", "Contents"];
/// Appearances and their states ("AP state": a dictionary under /N, /R or /D of /AP), and Type 3 letters.
const CONTENT_PARENTS: [&str; 4] = ["AP", "AP state", "MK", "CharProcs"];
/// In these dictionaries of resources, the author selects the names. The stream itself gives the role.
const RESOURCE_MAPS: [&str; 7] = [
    "XObject",
    "Pattern",
    "Font",
    "ExtGState",
    "ColorSpace",
    "Shading",
    "Properties",
];
/// The limit of the different places of one object (see content_streams).
const MAX_PLACES: usize = 256;
/// The limit of direct nesting: arrays and dictionaries in one object, not references.
/// A structure tree uses references, so a real file stays far below this limit.
/// 256 levels use well below 1 MB of stack.
const MAX_DEPTH: usize = 256;

/// The streams that MuPDF writes again in the second pass: those that an object uses as content, or in a role
/// that this code does not know, but that the first pass did not reach. A stream of an unknown role keeps
/// only what MuPDF reads as content (usually nothing). A stream that nothing uses goes when the file is saved.
pub struct Content {
    /// Contents of pages first, then letters of Type 3 fonts, then the other streams. The filter of a page
    /// also gives /Resources to the forms that the page uses, before their own turn.
    pub streams: Vec<i32>,
    /// Streams that use the resources of their owner, with these resources: contents of pages (also
    /// inherited resources) and letters of Type 3 fonts.
    pub letters: Vec<(i32, PdfObject)>,
}

/// All the streams of a content role. The second pass does not skip a stream that the first pass wrote:
/// a model of the first pass in this code could be wrong (for example after a repair).
pub fn content_streams(pdf: &PdfDocument) -> Result<Content> {
    // The first walk notes each place (key and parent key) that references an object that is not a stream.
    // The second walk reads each such object in each of its places, so a role goes through references.
    let mut first = Roles::default();
    for number in 1..pdf.count_objects()? as i32 {
        if let Some(value) = resolve(pdf, number)? {
            first.walk(&value, None, None, 0)?;
        }
    }
    let places = first.places;
    // A hostile file can give an object many places, and each place is a new walk of the object.
    if places.values().any(|places| places.len() > MAX_PLACES) {
        return Err(Failure::new(ErrorCode::UnsupportedFile, "content (places)"));
    }
    let mut roles = Roles::default();
    // The pages of the page tree: MuPDF uses them also without /Type (pdf-page.c). Their contents get the
    // resources of the page, also inherited ones.
    let mut tree = Vec::new();
    for index in 0..crate::worker::count(pdf)? {
        let page = pdf.find_page(index as i32)?;
        if let Some(resources) = page.get_dict_inheritable("Resources")? {
            for part in items_or_one(page.get_dict("Contents")?)? {
                if part.is_indirect()? {
                    tree.push((part.as_indirect()?, resources.clone()));
                }
            }
        }
    }
    for number in 1..pdf.count_objects()? as i32 {
        let Some(value) = resolve(pdf, number)? else {
            continue;
        };
        match places.get(&number) {
            Some(places) => {
                for (key, parent) in places {
                    roles.walk(&value, key.as_deref(), parent.as_deref(), 0)?;
                }
            }
            None => roles.walk(&value, None, None, 0)?,
        }
    }
    let mut found = Vec::new();
    for number in &roles.content {
        if pdf.new_indirect(*number, 0)?.is_stream()? {
            found.push(*number);
        }
    }
    found.sort_unstable();
    let letters: Vec<_> = tree
        .into_iter()
        .chain(roles.pages)
        .chain(roles.letters)
        .filter(|(number, _)| found.binary_search(number).is_ok())
        .collect();
    // The streams with resources of their owner come first, in the sequence that the walk found them.
    let mut streams: Vec<i32> = Vec::new();
    let mut first: HashSet<i32> = HashSet::new();
    for (number, _) in &letters {
        if first.insert(*number) {
            streams.push(*number);
        }
    }
    streams.extend(found.into_iter().filter(|number| !first.contains(number)));
    Ok(Content { streams, letters })
}

/// The value of an object. An object that does not exist is None. An error stops the job.
fn resolve(pdf: &PdfDocument, number: i32) -> Result<Option<PdfObject>> {
    pdf.new_indirect(number, 0)?
        .resolve()
        .map_err(|_| Failure::new(ErrorCode::UnsupportedFile, "content (object)"))
}

/// Gives each content stream without /Resources the resources that a viewer uses for it, before the
/// first pass. MuPDF filters such a stream with the resources of its first use and writes the result
/// into the stream, with the resources of that use. So a stream that places with different resources
/// share gets one copy for each set of resources.
/// - An appearance: /DR of the form for a field, the resources of the page for another annotation that
///   one page lists. ponytail: an annotation that several pages list gets no resources.
/// - A form in an /XObject map: the resources dictionary that lists it.
///   ponytail: a group of a soft mask or a pattern without /Resources keeps the resources of its first use.
pub fn give_resources(pdf: &mut PdfDocument) -> Result<()> {
    let mut copies = Copies::default();
    // The text of each set of resources goes one time into `contexts`; the maps use its index.
    let mut contexts = Contexts::default();
    // The appearances. For each stream and set of resources: its copy (None: the stream).
    let mut streams: HashMap<(i32, u32), Option<i32>> = HashMap::new();
    let mut first: HashSet<i32> = HashSet::new();
    let (mut annots, looks) = appearances(pdf)?;
    for look in looks {
        let mut stream = look.stream;
        if !stream.is_indirect()? {
            stream.dict_put("Resources", look.resources)?;
            continue;
        }
        let number = stream.as_indirect()?;
        let context = contexts.id(&look.resources, &mut copies)?;
        if first.insert(number) {
            streams.insert((number, context), None);
            stream.dict_put("Resources", look.resources)?;
            continue;
        }
        let copy = match streams.get(&(number, context)) {
            Some(None) => continue,
            Some(Some(copy)) => pdf.new_indirect(*copy, 0)?,
            None => {
                let mut copy = copies.copy(pdf, &stream)?;
                copy.dict_put("Resources", look.resources)?;
                streams.insert((number, context), Some(copy.as_indirect()?));
                copy
            }
        };
        // The annotation gets its own /AP (and state dictionary), so the other annotations do not change.
        let annot = &mut annots[look.annot];
        let mut looks = annot
            .get_dict("AP")?
            .ok_or_else(|| Failure::new(ErrorCode::Internal, "content (appearance)"))?
            .copy_dict()?;
        match look.state {
            Some(state) => {
                let mut states = looks
                    .get_dict(look.key.clone())?
                    .ok_or_else(|| Failure::new(ErrorCode::Internal, "content (appearance)"))?
                    .copy_dict()?;
                states.dict_put(state, copy)?;
                looks.dict_put(look.key, states)?;
            }
            None => looks.dict_put(look.key, copy)?,
        }
        annot.dict_put("AP", looks)?;
    }
    // The forms: for each form without /Resources, each resources dictionary that lists it, in the
    // sequence of the file.
    let count = pdf.count_objects()? as i32;
    let mut forms: BTreeMap<i32, (Vec<u32>, HashSet<u32>)> = BTreeMap::new();
    let mut walk = |value: &mut PdfObject| -> Result<()> {
        let found = forms_without_resources(value)?;
        if found.is_empty() {
            return Ok(());
        }
        let context = contexts.id(value, &mut copies)?;
        for (_, form) in found {
            let (sequence, uses) = forms.entry(form).or_default();
            if uses.insert(context) {
                sequence.push(context);
            }
        }
        Ok(())
    };
    for number in 1..count {
        if let Some(mut value) = resolve(pdf, number)? {
            each_resources(&mut value, &mut walk, 0)?;
        }
    }
    forms.retain(|_, (sequence, _)| sequence.len() > 1);
    if forms.is_empty() {
        return Ok(());
    }
    // The first set of resources keeps the form. Each other set gets a copy.
    let mut made: HashMap<(i32, u32), i32> = HashMap::new();
    for (form, (sequence, _)) in &forms {
        let original = pdf.new_indirect(*form, 0)?;
        for context in &sequence[1..] {
            let copy = copies.copy(pdf, &original)?;
            made.insert((*form, *context), copy.as_indirect()?);
        }
    }
    let target: &PdfDocument = pdf;
    let mut change = |value: &mut PdfObject| -> Result<()> {
        let found = forms_without_resources(value)?;
        if !found.iter().any(|(_, form)| forms.contains_key(form)) {
            return Ok(());
        }
        let context = contexts.id(value, &mut copies)?;
        let mut changes = Vec::new();
        for (name, form) in found {
            if let Some(copy) = made.get(&(form, context)) {
                changes.push((name, *copy));
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        // The map gets its own copy: other resources can share it. The copy counts in the limits.
        // The copy is direct, so its text is the dictionary (a shared map is an indirect reference).
        let mut map = value
            .get_dict("XObject")?
            .ok_or_else(|| Failure::new(ErrorCode::Internal, "content (form)"))?
            .copy_dict()?;
        copies.add(map.to_string().len())?;
        for (name, copy) in changes {
            map.dict_put(name, target.new_indirect(copy, 0)?)?;
        }
        value.dict_put("XObject", map)?;
        Ok(())
    };
    for number in 1..count {
        if let Some(mut value) = resolve(pdf, number)? {
            each_resources(&mut value, &mut change, 0)?;
        }
    }
    Ok(())
}

/// The sets of resources: each text one time, with its index. The texts count in the byte limit of the copies.
#[derive(Default)]
struct Contexts(HashMap<String, u32>);

impl Contexts {
    /// The index of a set of resources. Two dictionaries with the same text give the same result.
    fn id(&mut self, resources: &PdfObject, copies: &mut Copies) -> Result<u32> {
        let text = resources
            .resolve()?
            .map(|resources| resources.to_string())
            .unwrap_or_default();
        let next = self.0.len() as u32;
        if !self.0.contains_key(&text) {
            copies.charge(text.len())?;
        }
        Ok(*self.0.entry(text).or_insert(next))
    }
}

/// An appearance stream without /Resources: its annotation, its place in /AP, and its resources.
struct Look {
    /// The index of the annotation in the list of annotations.
    annot: usize,
    key: PdfObject,
    state: Option<PdfObject>,
    stream: PdfObject,
    resources: PdfObject,
}

fn appearances(pdf: &PdfDocument) -> Result<(Vec<PdfObject>, Vec<Look>)> {
    let form = pdf.catalog()?.get_dict("AcroForm")?;
    let fields = form.map(|form| form.get_dict("DR")).transpose()?.flatten();
    // The annotations of the pages: the number of pages that list each one, and the resources of the last.
    let mut listed: HashMap<i32, (usize, Option<PdfObject>)> = HashMap::new();
    let mut direct = Vec::new();
    for index in 0..crate::worker::count(pdf)? {
        let page = pdf.find_page(index as i32)?;
        let resources = page.get_dict_inheritable("Resources")?;
        for annot in items_or_one(page.get_dict("Annots")?)? {
            if annot.is_indirect()? {
                let entry = listed.entry(annot.as_indirect()?).or_insert((0, None));
                entry.0 += 1;
                entry.1 = resources.clone();
            } else {
                direct.push((annot, resources.clone()));
            }
        }
    }
    let mut annots = direct;
    for number in 1..pdf.count_objects()? as i32 {
        let Some(value) = resolve(pdf, number)? else {
            continue;
        };
        if !value.is_dict()? || value.get_dict("AP")?.is_none() {
            continue;
        }
        let resources = match listed.get(&number) {
            Some((1, resources)) => resources.clone(),
            _ => None,
        };
        annots.push((pdf.new_indirect(number, 0)?, resources));
    }
    let mut found = Vec::new();
    let mut handles = Vec::new();
    for (annot, page) in annots {
        let widget = name(&annot, "Subtype")?.as_deref() == Some("Widget");
        let Some(resources) = (if widget { fields.clone() } else { page }) else {
            continue;
        };
        let Some(looks) = annot.get_dict("AP")? else {
            continue;
        };
        for index in 0..looks.dict_len()? as i32 {
            let (Some(key), Some(look)) = (looks.get_dict_key(index)?, looks.get_dict_val(index)?)
            else {
                continue;
            };
            let mut streams = vec![(None, look.clone())];
            if !look.is_stream()? && look.is_dict()? {
                streams = Vec::new();
                for index in 0..look.dict_len()? as i32 {
                    if let (Some(state), Some(stream)) =
                        (look.get_dict_key(index)?, look.get_dict_val(index)?)
                    {
                        streams.push((Some(state), stream));
                    }
                }
            }
            for (state, stream) in streams {
                if stream.is_stream()? && stream.get_dict("Resources")?.is_none() {
                    found.push(Look {
                        annot: handles.len(),
                        key: key.clone(),
                        state,
                        stream,
                        resources: resources.clone(),
                    });
                }
            }
        }
        handles.push(annot);
    }
    Ok((handles, found))
}

/// Each dictionary with an /XObject map in a value and its direct values.
fn each_resources(
    value: &mut PdfObject,
    found: &mut impl FnMut(&mut PdfObject) -> Result<()>,
    depth: usize,
) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(Failure::new(ErrorCode::UnsupportedFile, "content (depth)"));
    }
    if depth > 0 && value.is_indirect()? {
        return Ok(());
    }
    if value.is_array()? {
        for index in 0..value.len()? as i32 {
            if let Some(mut item) = value.get_array(index)? {
                each_resources(&mut item, found, depth + 1)?;
            }
        }
    } else if value.is_dict()? {
        if value
            .get_dict("XObject")?
            .is_some_and(|map| map.is_dict().unwrap_or(false))
        {
            found(value)?;
        }
        for index in 0..value.dict_len()? as i32 {
            if let Some(mut item) = value.get_dict_val(index)? {
                each_resources(&mut item, found, depth + 1)?;
            }
        }
    }
    Ok(())
}

/// The forms without /Resources of the /XObject map of a resources dictionary: name and number.
fn forms_without_resources(resources: &PdfObject) -> Result<Vec<(PdfObject, i32)>> {
    let mut found = Vec::new();
    let Some(map) = resources.get_dict("XObject")? else {
        return Ok(found);
    };
    for index in 0..map.dict_len()? as i32 {
        let (Some(key), Some(form)) = (map.get_dict_key(index)?, map.get_dict_val(index)?) else {
            continue;
        };
        if form.is_indirect()?
            && form.is_stream()?
            && name(&form, "Subtype")?.as_deref() == Some("Form")
            && form.get_dict("Resources")?.is_none()
        {
            found.push((key, form.as_indirect()?));
        }
    }
    Ok(found)
}

/// The limits of the copies of give_resources: bytes (data and dictionaries) and number.
const MAX_COPIED_BYTES: usize = 256 << 20;
const MAX_COPIES: usize = 10_000;

/// The copies of give_resources, with their limits. The tests can make the limits smaller.
struct Copies {
    bytes: usize,
    count: usize,
    max_bytes: usize,
    max_count: usize,
}

impl Default for Copies {
    fn default() -> Self {
        let (mut max_bytes, mut max_count) = (MAX_COPIED_BYTES, MAX_COPIES);
        #[cfg(debug_assertions)]
        {
            let read = |name| {
                std::env::var(name)
                    .ok()
                    .and_then(|value| value.parse().ok())
            };
            max_bytes = read("RINGUS_COPY_BYTES").unwrap_or(max_bytes);
            max_count = read("RINGUS_COPY_COUNT").unwrap_or(max_count);
        }
        Self {
            bytes: 0,
            count: 0,
            max_bytes,
            max_count,
        }
    }
}

impl Copies {
    /// Counts bytes in the limit.
    fn charge(&mut self, bytes: usize) -> Result<()> {
        self.bytes = self.bytes.saturating_add(bytes);
        if self.bytes > self.max_bytes {
            return Err(Failure::new(ErrorCode::FileTooLarge, "content (copies)"));
        }
        Ok(())
    }

    /// Counts one more copy of this number of bytes.
    fn add(&mut self, bytes: usize) -> Result<()> {
        self.count += 1;
        if self.count > self.max_count {
            return Err(Failure::new(ErrorCode::FileTooLarge, "content (copies)"));
        }
        self.charge(bytes)
    }

    /// A new stream with the dictionary and the raw data of a stream.
    fn copy(&mut self, pdf: &mut PdfDocument, stream: &PdfObject) -> Result<PdfObject> {
        let too_large = || Failure::new(ErrorCode::FileTooLarge, "content (copies)");
        self.add(0)?;
        let dict = stream.copy_dict()?;
        self.charge(dict.to_string().len())?;
        // The length before the read: the read reserves it. The data can be longer (MuPDF finds endstream).
        let length = stream
            .get_dict("Length")?
            .filter(|length| length.is_int().unwrap_or(false))
            .map(|length| length.as_int())
            .transpose()?
            .unwrap_or(0)
            .max(0) as usize;
        if self.bytes.saturating_add(length) > self.max_bytes {
            return Err(too_large());
        }
        let data = stream.read_raw_stream()?;
        self.bytes += data.len();
        if self.bytes > self.max_bytes {
            return Err(too_large());
        }
        Ok(pdf.add_stream(&Buffer::from_copied_bytes(&data)?, Some(&dict), true)?)
    }
}

/// Markers of photo metadata: EXIF, XMP (two forms) and IPTC (Photoshop).
const MARKERS: [&[u8]; 5] = [
    b"Exif\0\0",
    b"<x:xmpmeta",
    b"<?xpacket begin",
    b"http://ns.adobe.com/xap/1.0/\0",
    b"Photoshop 3.0\0",
];
/// Filters without loss and without a format of their own. Their decoded bytes are also searched.
const PLAIN_FILTERS: [&[u8]; 10] = [
    b"FlateDecode",
    b"Fl",
    b"LZWDecode",
    b"LZW",
    b"ASCIIHexDecode",
    b"AHx",
    b"ASCII85Decode",
    b"A85",
    b"RunLengthDecode",
    b"RL",
];

/// The streams for the last check of clean, independent of the roles. The check searches them for markers
/// of photo metadata. Attachments stay as they are, so their streams are not searched.
///
/// The list has the decoded bytes of the streams with filters without loss (not images), the JPEG or
/// JPEG 2000 data of images, and then the raw bytes of all the streams.
pub fn streams_to_check(pdf: &PdfDocument) -> Result<Vec<crate::inline::Decode>> {
    let mut attachments = HashSet::new();
    for number in 1..pdf.count_objects()? as i32 {
        if let Some(value) = resolve(pdf, number)? {
            find_attachments(&value, &mut attachments, 0)?;
        }
    }
    let encrypted = pdf.trailer()?.get_dict("Encrypt")?.is_some();
    let (mut decode, mut raw) = (Vec::new(), Vec::new());
    for number in 1..pdf.count_objects()? as i32 {
        let object = pdf.new_indirect(number, 0)?;
        if attachments.contains(&number) || !object.is_stream()? {
            continue;
        }
        // The raw bytes: no filter. The check reads them with its memory and size limits.
        raw.push(crate::inline::Decode {
            number,
            prefix: Some(0),
        });
        let image = name(&object, "Subtype")?.as_deref() == Some("Image");
        let mut filters = Vec::new();
        match object.get_dict("Filter")? {
            Some(filter) if filter.is_array()? => {
                for index in 0..filter.len()? as i32 {
                    filters.extend(filter.get_array(index)?);
                }
            }
            filter => filters.extend(filter),
        }
        let mut names = Vec::new();
        for filter in &filters {
            names.push(if filter.is_name()? {
                filter.as_name()?
            } else {
                Vec::new()
            });
        }
        // MuPDF does not decrypt a stream with a /Crypt filter, so the check cannot read its bytes.
        if encrypted && names.iter().any(|name| name == b"Crypt") {
            return Err(Failure::new(
                ErrorCode::UnsupportedFile,
                "metadata check (crypt filter)",
            ));
        }
        let plain = |names: &[Vec<u8>]| {
            names
                .iter()
                .all(|name| PLAIN_FILTERS.contains(&name.as_slice()))
        };
        // JPEG or JPEG 2000 data (in any stream): the pixels are not searched, but the data is, in the raw
        // bytes or after the filters without loss before DCTDecode or JPXDecode.
        let encoded = names
            .last()
            .is_some_and(|last| matches!(last.as_slice(), b"DCTDecode" | b"DCT" | b"JPXDecode"));
        if encoded {
            let first = &names[..names.len() - 1];
            if !first.is_empty() && plain(first) {
                decode.push(crate::inline::Decode {
                    number,
                    prefix: Some(first.len()),
                });
            }
        } else if !image && !names.is_empty() && plain(&names) {
            decode.push(crate::inline::Decode {
                number,
                prefix: None,
            });
        }
    }
    // The raw reads come last: each read removes filters of its stream in the session of the check.
    decode.extend(raw);
    Ok(decode)
}

/// True if the data has a marker of photo metadata. One pass over the data.
pub fn has_marker(data: &[u8]) -> bool {
    (0..data.len()).any(|at| {
        let rest = &data[at..];
        b"E<hP".contains(&rest[0]) && MARKERS.iter().any(|marker| rest.starts_with(marker))
    })
}

/// The streams of embedded files (/EF) and related files (/RF).
fn find_attachments(value: &PdfObject, found: &mut HashSet<i32>, depth: usize) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(Failure::new(ErrorCode::UnsupportedFile, "content (depth)"));
    }
    if value.is_indirect()? {
        return Ok(());
    }
    if value.is_array()? {
        for index in 0..value.len()? as i32 {
            if let Some(item) = value.get_array(index)? {
                find_attachments(&item, found, depth + 1)?;
            }
        }
    } else if value.is_dict()? {
        for key in ["EF", "RF"] {
            let Some(files) = value.get_dict(key)? else {
                continue;
            };
            for index in 0..files.dict_len()? as i32 {
                for file in items_or_one(files.get_dict_val(index)?)? {
                    if file.is_indirect()? && file.is_stream()? {
                        found.insert(file.as_indirect()?);
                    }
                }
            }
        }
        for index in 0..value.dict_len()? as i32 {
            if let Some(item) = value.get_dict_val(index)? {
                find_attachments(&item, found, depth + 1)?;
            }
        }
    }
    Ok(())
}

/// True if an encrypted file has a stream with a /Crypt filter, other than an XMP stream (clean deletes the
/// XMP of the catalog; the last check refuses a /Crypt stream that stays, with any /Type).
/// MuPDF does not decrypt such a stream when it reads it, and encrypts it again at each save. So the data
/// of the stream gets damaged, and the last check cannot read its metadata: clean refuses the file.
pub fn has_crypt_filter(pdf: &PdfDocument) -> Result<bool> {
    if pdf.trailer()?.get_dict("Encrypt")?.is_none() {
        return Ok(false);
    }
    for number in 1..pdf.count_objects()? as i32 {
        let object = pdf.new_indirect(number, 0)?;
        if !object.is_stream()? || name(&object, "Type")?.as_deref() == Some("Metadata") {
            continue;
        }
        for filter in items_or_one(object.get_dict("Filter")?)? {
            if filter.is_name()? && filter.as_name()? == b"Crypt" {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// True if a dictionary has the key "<inline>". MuPDF gives this name to inline images.
pub fn has_inline_name(pdf: &PdfDocument) -> Result<bool> {
    fn find(value: &PdfObject, depth: usize) -> Result<bool> {
        if depth > MAX_DEPTH {
            return Err(Failure::new(ErrorCode::UnsupportedFile, "content (depth)"));
        }
        if value.is_indirect()? {
            return Ok(false);
        }
        if value.is_array()? {
            for index in 0..value.len()? as i32 {
                if let Some(item) = value.get_array(index)?
                    && find(&item, depth + 1)?
                {
                    return Ok(true);
                }
            }
        } else if value.is_dict()? {
            if value.get_dict("<inline>")?.is_some() {
                return Ok(true);
            }
            for index in 0..value.dict_len()? as i32 {
                if let Some(item) = value.get_dict_val(index)?
                    && find(&item, depth + 1)?
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
    for number in 1..pdf.count_objects()? as i32 {
        if let Some(value) = resolve(pdf, number)?
            && find(&value, 0)?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The items of an array, or the value itself.
fn items_or_one(value: Option<PdfObject>) -> Result<Vec<PdfObject>> {
    match value {
        Some(value) if value.is_array()? => (0..value.len()? as i32)
            .filter_map(|index| value.get_array(index).transpose())
            .collect::<std::result::Result<_, mupdf::Error>>()
            .map_err(Into::into),
        Some(value) => Ok(vec![value]),
        None => Ok(Vec::new()),
    }
}

/// The place of a reference: its key, and the key of its dictionary.
type Place = (Option<String>, Option<String>);

#[derive(Default)]
struct Roles {
    content: HashSet<i32>,
    /// For each object that is not a stream: the places (key, parent key) that reference it.
    places: HashMap<i32, HashSet<Place>>,
    /// Each content stream of a page, with the resources of the page (also inherited).
    pages: Vec<(i32, PdfObject)>,
    /// Each letter of a Type 3 font, with the resources of its font.
    letters: Vec<(i32, PdfObject)>,
}

impl Roles {
    /// `key`: the key of this value in its dictionary. `parent`: the key of that dictionary.
    fn walk(
        &mut self,
        value: &PdfObject,
        key: Option<&str>,
        parent: Option<&str>,
        depth: usize,
    ) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(Failure::new(ErrorCode::UnsupportedFile, "content (depth)"));
        }
        if value.is_indirect()? {
            return self.reference(value, key, parent);
        }
        if value.is_array()? {
            let first = value
                .get_array(0)?
                .filter(|first| first.is_name().unwrap_or(false));
            let first = first.map(|first| first.as_name()).transpose()?;
            for index in 0..value.len()? as i32 {
                let Some(item) = value.get_array(index)? else {
                    continue;
                };
                // Color spaces: the profile of ICCBased, the function of Separation and DeviceN, the table of Indexed.
                let data = match first.as_deref() {
                    Some(b"ICCBased") => index == 1,
                    Some(b"Separation" | b"DeviceN" | b"Indexed" | b"I") => index == 3,
                    _ => false,
                };
                if data && item.is_indirect()? {
                    continue;
                }
                self.walk(&item, key, parent, depth + 1)?;
            }
        } else if value.is_dict()? {
            // The contents of a page use the resources of the page, also inherited ones.
            if matches!(name(value, "Type")?.as_deref(), Some("Page" | "Template"))
                && let Some(resources) = value.get_dict_inheritable("Resources")?
            {
                // The first pass gives each page of the page tree one content stream. A page outside the tree
                // can have parts that share a state; the filter of one part cannot see the others.
                let parts = items_or_one(value.get_dict("Contents")?)?;
                if parts.len() > 1 {
                    return Err(Failure::new(
                        ErrorCode::UnsupportedFile,
                        "content (page parts)",
                    ));
                }
                for part in parts {
                    if part.is_indirect()? {
                        self.pages.push((part.as_indirect()?, resources.clone()));
                    }
                }
            }
            if name(value, "Subtype")?.as_deref() == Some("Type3")
                && let Some(letters) = value.get_dict("CharProcs")?
            {
                let resources = value.get_dict("Resources")?;
                for index in 0..letters.dict_len()? as i32 {
                    if let (Some(letter), Some(resources)) =
                        (letters.get_dict_val(index)?, &resources)
                        && letter.is_indirect()?
                    {
                        self.letters
                            .push((letter.as_indirect()?, resources.clone()));
                    }
                }
            }
            for index in 0..value.dict_len()? as i32 {
                let (Some(name), Some(item)) =
                    (value.get_dict_key(index)?, value.get_dict_val(index)?)
                else {
                    continue;
                };
                let name = String::from_utf8_lossy(&name.as_name()?).into_owned();
                // A dictionary under /N, /R or /D of /AP has the states of an appearance.
                let place = match (key, parent) {
                    (Some("N" | "R" | "D"), Some("AP")) => Some("AP state"),
                    _ => key,
                };
                self.walk(&item, Some(&name), place, depth + 1)?;
            }
        }
        Ok(())
    }

    fn reference(
        &mut self,
        value: &PdfObject,
        key: Option<&str>,
        parent: Option<&str>,
    ) -> Result<()> {
        // In a dictionary of resources the key is a name, not a role.
        let named = parent.is_some_and(|parent| RESOURCE_MAPS.contains(&parent));
        let content = !named
            && (key.is_some_and(|key| CONTENT_KEYS.contains(&key))
                || parent.is_some_and(|parent| CONTENT_PARENTS.contains(&parent)));
        let data = !named
            && (key.is_some_and(|key| DATA_KEYS.contains(&key))
                || parent.is_some_and(|parent| DATA_PARENTS.contains(&parent)));
        if !value.is_stream()? {
            if value.is_dict()? || value.is_array()? {
                let place = (key.map(str::to_owned), parent.map(str::to_owned));
                let places = self.places.entry(value.as_indirect()?).or_default();
                places.insert(place);
            }
            return Ok(());
        }
        if !content && data {
            return Ok(());
        }
        // Without a known place: a stream that claims to be data is data, if no content place uses it.
        let claims = |key: &str| value.get_dict(key).map(|value| value.is_some());
        let claims_data = matches!(
            name(value, "Subtype")?.as_deref(),
            Some("Image" | "PS" | "XML" | "Type1C" | "CIDFontType0C" | "OpenType" | "3D")
        ) || matches!(
            name(value, "Type")?.as_deref(),
            Some("EmbeddedFile" | "Metadata" | "ObjStm" | "XRef" | "3D" | "Halftone")
        ) || claims("ShadingType")?
            || claims("FunctionType")?
            || claims("HalftoneType")?
            || claims("Length1")?
            || claims("N")?;
        // A form is content, also with other keys of data.
        let form = name(value, "Subtype")?.as_deref() == Some("Form") || claims("BBox")?;
        if content || form || !claims_data {
            self.content.insert(value.as_indirect()?);
        }
        Ok(())
    }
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
    jpeg_with(data, true)
}

/// A JPEG image in a PDF file. A PDF reader does not use the EXIF orientation (MuPDF reads it only for
/// image files, fitz/image.c), so nothing of EXIF stays.
fn jpeg_in_pdf(data: &[u8]) -> Option<Vec<u8>> {
    jpeg_with(data, false)
}

fn jpeg_with(data: &[u8], orientation_stays: bool) -> Option<Vec<u8>> {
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
                let turn = orientation(&body[6..]).filter(|turn| *turn != 1 && orientation_stays);
                if let Some(turn) = turn {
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
}

/// Each stream under a data key keeps its bytes. This list is a copy on purpose: if a key goes from
/// DATA_KEYS, this test fails, and the reason must be clear.
#[test]
fn the_streams_of_data_are_not_content() {
    let keys = [
        "FontFile",
        "FontFile2",
        "FontFile3",
        "ToUnicode",
        "CIDToGIDMap",
        "CIDSet",
        "Encoding",
        "UseCMap",
        "SMask",
        "Mask",
        "JBIG2Globals",
        "Image",
        "Alternates",
        "DestOutputProfile",
        "Lookup",
        "Function",
        "Functions",
        "TR",
        "TR2",
        "BG",
        "BG2",
        "UCR",
        "UCR2",
        "HT",
        "TransferFunction",
        "SpotFunction",
        "Shading",
        "Metadata",
        "Thumb",
        "Private",
        "Data",
        "PieceInfo",
        "JS",
        "XFA",
        "V",
        "DV",
        "RV",
        "PS",
        "Sound",
        "Poster",
        "D",
        "3DD",
        "Stream",
        "Asset",
        "Certs",
        "OCSPs",
        "CRLs",
        "Cert",
        "OCSP",
        "CRL",
        "TS",
        "Reference",
        "RC",
        "EmbeddedFile",
        "AF",
    ];
    let places = keys
        .iter()
        .map(|key| format!("/{key} 5 0 R"))
        .chain(
            [
                "/EF<</F 5 0 R>>",
                "/RF<</F[(a) 5 0 R]>>",
                "/HT<</Type/Halftone/HalftoneType 5/Cyan 5 0 R>>",
                // A script of an action: /D here is an event, not an appearance.
                "/AA<</D<</S/JavaScript/JS 5 0 R>>>>",
                // An indirect dictionary of embedded files, and a file without /Type.
                "/EF 6 0 R",
            ]
            .map(String::from),
        )
        .chain(
            [
                "/CS[/ICCBased 5 0 R]",
                "/CS[/Separation/S/DeviceGray 5 0 R]",
                "/CS[/Indexed/DeviceRGB 1 5 0 R]",
            ]
            .map(String::from),
        );
    let content = |place: &str| {
        let pdf = format!(
            "%PDF-1.7\n1 0 obj <</Type/Catalog/Pages 2 0 R/Extra<<{place}>>>> endobj\n2 0 obj <</Type/Pages/Kids[]/Count 0>> endobj\n5 0 obj <</Length 4>> stream\nBI x\nendstream endobj\n{}trailer <</Root 1 0 R>>\n",
            match place {
                "/XFA 6 0 R" | "/DSS<</Certs 6 0 R>>" => "6 0 obj [(template) 5 0 R] endobj\n",
                "/DR<</XObject 6 0 R>>" => "6 0 obj <</D 5 0 R>> endobj\n",
                _ if place.contains("6 0 R") => "6 0 obj <</F 5 0 R>> endobj\n",
                _ => "",
            }
        );
        let pdf = PdfDocument::from_copied_bytes(pdf.as_bytes()).unwrap();
        content_streams(&pdf).unwrap().streams
    };
    for place in places {
        assert_eq!(content(&place), Vec::<i32>::new(), "{place}");
    }
    // A stream under an unknown key, or under a content key, is content.
    assert_eq!(content("/Unknown 5 0 R"), [5]);
    assert_eq!(content("/AP<</D 5 0 R>>"), [5]);
    assert_eq!(content("/MK<</I 5 0 R>>"), [5]);
    assert_eq!(content("/AP<</N<</On 5 0 R>>>>"), [5]);
    // A role goes through references to dictionaries and arrays.
    assert_eq!(content("/XFA 6 0 R"), Vec::<i32>::new());
    assert_eq!(content("/DSS<</Certs 6 0 R>>"), Vec::<i32>::new());
    assert_eq!(content("/DR<</XObject 6 0 R>>"), [5]);
    // In a dictionary of resources the name is not a role: a form stays content.
    assert_eq!(content("/XObject<</Image 5 0 R/D 5 0 R>>"), [5]);
}

/// A file with very deep nesting, or with one object under very many names, stops the job.
#[test]
fn deep_or_wide_files_stop() {
    let roles = |place: &str, extra: &str| {
        let pdf = format!(
            "%PDF-1.7\n1 0 obj <</Type/Catalog/Pages 2 0 R/Extra<<{place}>>>> endobj\n2 0 obj <</Type/Pages/Kids[]/Count 0>> endobj\n5 0 obj <</Length 4>> stream\nBI x\nendstream endobj\n{extra}trailer <</Root 1 0 R>>\n"
        );
        let pdf = PdfDocument::from_copied_bytes(pdf.as_bytes()).unwrap();
        content_streams(&pdf)
            .map(|_| ())
            .map_err(|failure| failure.cause)
    };
    // MuPDF does not parse more than about 245 levels in a file, so the deep object is made in memory.
    let pdf = PdfDocument::from_copied_bytes(
        b"%PDF-1.7\n1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj\n2 0 obj <</Type/Pages/Kids[]/Count 0>> endobj\ntrailer <</Root 1 0 R>>\n",
    )
    .unwrap();
    let mut deep = pdf.new_array().unwrap();
    for _ in 0..300 {
        let mut outer = pdf.new_array().unwrap();
        outer.array_push(deep).unwrap();
        deep = outer;
    }
    pdf.catalog().unwrap().dict_put("Extra", deep).unwrap();
    let result = content_streams(&pdf)
        .map(|_| ())
        .map_err(|failure| failure.cause);
    assert_eq!(result, Err("content (depth)".to_owned()));
    let wide: String = (0..257).map(|index| format!("/K{index} 6 0 R")).collect();
    let object = "6 0 obj <</X 5 0 R>> endobj\n";
    assert_eq!(roles(&wide, object), Err("content (places)".to_owned()));
    let enough: String = (0..256).map(|index| format!("/K{index} 6 0 R")).collect();
    assert_eq!(roles(&enough, object), Ok(()));
}
