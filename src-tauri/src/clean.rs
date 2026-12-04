//! Deletes the data of removed pages that other parts of the PDF still use or name.

use std::collections::HashSet;

use mupdf::pdf::{PdfDocument, PdfObject};

use crate::worker::Result;

type Names = HashSet<(&'static str, Vec<u8>)>;

/// `kept` are the pages of the new file. `removed` has the object numbers of the other pages.
pub fn clean(pdf: &mut PdfDocument, kept: &[PdfObject], removed: &HashSet<i32>) -> Result<()> {
    let mut catalog = pdf.catalog()?;
    // Tags, articles, private data of other programs and the sources of captured web pages.
    for key in ["StructTreeRoot", "Threads", "PieceInfo", "SpiderInfo"] {
        catalog.dict_delete(key)?;
    }
    if let Some(data) = catalog.get_dict("Metadata")?
        && data.is_stream()?
        && String::from_utf8_lossy(&data.read_stream()?).contains("Thumbnails")
    {
        catalog.dict_delete("Metadata")?;
    }
    if let Some(mut dests) = catalog.get_dict("Dests")? {
        for entry in dests
            .dict_iter()?
            .collect::<std::result::Result<Vec<_>, _>>()?
        {
            if opens(&entry.1, removed)? {
                dests.dict_delete(entry.0)?;
            }
        }
    }
    if let Some(mut names) = catalog.get_dict("Names")? {
        for key in ["IDS", "URLS", "Pages", "Templates"] {
            names.dict_delete(key)?;
        }
        if let Some(tree) = names.get_dict("Dests")? {
            let mut list = pdf.new_array()?;
            copy_names(&tree, removed, &mut list, 0)?;
            let mut tree = pdf.new_dict()?;
            tree.dict_put("Names", list)?;
            names.dict_put("Dests", tree)?;
        }
    }
    if let Some(root) = catalog.get_dict("Pages")? {
        delete_inherited(root, 0)?;
    }

    let mut cleaner = Cleaner {
        pdf,
        seen: HashSet::new(),
        layers: HashSet::new(),
    };
    let mut fields = b"/Helv 0 Tf /ZaDb 0 Tf ".to_vec();
    for page in kept {
        let mut page = page.clone();
        for key in ["B", "PieceInfo"] {
            page.dict_delete(key)?;
        }
        let mut text = Vec::new();
        if let Some(contents) = page.get_dict("Contents")? {
            if contents.is_array()? {
                for part in contents.array_iter()? {
                    read(&part?, &mut text)?;
                }
            } else {
                read(&contents, &mut text)?;
            }
        }
        if let Some(notes) = page.get_dict("Annots")? {
            for note in notes
                .array_iter()?
                .flatten()
                .filter(|note| note.is_dict().unwrap_or(false))
            {
                if let Some(style) = note.get_dict_inheritable("DA")? {
                    fields.extend(style.as_bytes()?);
                    fields.push(b' ');
                }
                cleaner.layer(&note)?;
                for key in ["AP", "MK"] {
                    if let Some(looks) = note.get_dict(key)? {
                        cleaner.looks(&looks, &mut text, 0)?;
                    }
                }
            }
        }
        cleaner.resources(&mut page, "Resources", text)?;
    }
    let layers = cleaner.layers;
    if let Some(mut form) = catalog.get_dict("AcroForm")? {
        if let Some(style) = form.get_dict("DA")? {
            fields.extend(style.as_bytes()?);
        }
        Cleaner {
            pdf,
            seen: HashSet::new(),
            layers: HashSet::new(),
        }
        .resources(&mut form, "DR", fields)?;
    }
    // The layer stays in the list, because the list also keeps hidden layers hidden. Only its name goes.
    if let Some(list) = catalog
        .get_dict("OCProperties")?
        .map(|list| list.get_dict("OCGs"))
        .transpose()?
        .flatten()
    {
        for layer in list.array_iter()? {
            let mut layer = layer?;
            if layer.is_dict()? && !layers.contains(&number(&layer)?) {
                layer.dict_put("Name", PdfObject::new_string("-")?)?;
            }
        }
    }
    Ok(())
}

/// 0: the object is a part of another object.
fn number(object: &PdfObject) -> Result<i32> {
    Ok(if object.is_indirect()? {
        object.as_indirect()?
    } else {
        0
    })
}

fn read(stream: &PdfObject, text: &mut Vec<u8>) -> Result<()> {
    if stream.is_stream()? {
        text.extend(stream.read_stream()?);
        text.push(b'\n');
    }
    Ok(())
}

/// True if the destination opens one of these pages.
fn opens(dest: &PdfObject, pages: &HashSet<i32>) -> Result<bool> {
    let list = if dest.is_dict()? {
        dest.get_dict("D")?
    } else {
        Some(dest.clone())
    };
    let page = match list {
        Some(list) if list.is_array()? => list.get_array(0)?,
        _ => None,
    };
    page.map_or(Ok(false), |page| Ok(pages.contains(&number(&page)?)))
}

/// A name tree becomes one list. The names of the removed pages do not go into it.
fn copy_names(
    node: &PdfObject,
    removed: &HashSet<i32>,
    list: &mut PdfObject,
    depth: usize,
) -> Result<()> {
    if let Some(names) = node.get_dict("Names")? {
        for index in (0..names.len()? as i32 - 1).step_by(2) {
            if let (Some(name), Some(dest)) = (names.get_array(index)?, names.get_array(index + 1)?)
                && !opens(&dest, removed)?
            {
                list.array_push(name)?;
                list.array_push(dest)?;
            }
        }
    }
    for kid in node
        .get_dict("Kids")?
        .iter()
        .filter(|_| depth < 50)
        .flat_map(|kids| kids.array_iter())
        .flatten()
    {
        copy_names(&kid?, removed, list, depth + 1)?;
    }
    Ok(())
}

/// Each page has its own values now. The parents must not keep the resources of removed pages.
fn delete_inherited(mut node: PdfObject, depth: usize) -> Result<()> {
    let Some(kids) = node.get_dict("Kids")? else {
        return Ok(());
    };
    node.dict_delete("Resources")?;
    for kid in kids.array_iter()?.filter(|_| depth < 50) {
        delete_inherited(kid?, depth + 1)?;
    }
    Ok(())
}

struct Cleaner<'a> {
    pdf: &'a PdfDocument,
    /// The forms and patterns that are clean.
    seen: HashSet<i32>,
    /// The layers that the pages use.
    layers: HashSet<i32>,
}

impl Cleaner<'_> {
    /// Keeps only the fonts, images... that the text of the content names.
    fn resources(&mut self, owner: &mut PdfObject, key: &str, mut text: Vec<u8>) -> Result<()> {
        let Some(old) = owner
            .get_dict(key)?
            .filter(|old| old.is_dict().unwrap_or(false))
        else {
            return Ok(());
        };
        let mut new = self.pdf.new_dict()?;
        let mut copied = HashSet::new();
        // A form without resources uses the resources of its page. Then its text names more of them.
        while !text.is_empty() {
            let used = names(&text);
            text.clear();
            for entry in old.dict_iter()? {
                let (group, items) = entry?;
                let group_name = group.as_name()?;
                let Some(known) = GROUPS.iter().find(|known| known.as_bytes() == group_name) else {
                    new.dict_put(group, items)?; // ProcSet, or the encodings of a form
                    continue;
                };
                if !items.is_dict()? {
                    continue;
                }
                for item in items.dict_iter()? {
                    let (name, value) = item?;
                    let id = (*known, name.as_name()?);
                    let needed = used.contains(&id)
                        || used.contains(&("", id.1.clone()))
                        || (*known == "ColorSpace" && id.1.starts_with(b"Default"));
                    if !needed || !copied.insert(id) {
                        continue;
                    }
                    self.item(known, &value, &mut text)?;
                    if new.get_dict(*known)?.is_none() {
                        new.dict_put(*known, self.pdf.new_dict()?)?;
                    }
                    if let Some(mut items) = new.get_dict(*known)? {
                        items.dict_put(name, value)?;
                    }
                }
            }
        }
        Ok(owner.dict_put(key, new)?)
    }

    /// Cleans an item that has its own content.
    fn item(&mut self, group: &str, value: &PdfObject, text: &mut Vec<u8>) -> Result<()> {
        let kind = value
            .get_dict("Subtype")?
            .map(|kind| kind.as_name())
            .transpose()?;
        self.layer(value)?;
        match (group, kind.as_deref()) {
            ("XObject", Some(b"Image")) => Ok(()),
            ("XObject" | "Pattern", _) => self.owner(value, std::slice::from_ref(value), text),
            ("Font", Some(b"Type3")) => {
                let mut letters = Vec::new();
                for letter in value
                    .get_dict("CharProcs")?
                    .iter()
                    .flat_map(|letters| letters.dict_iter())
                    .flatten()
                {
                    letters.push(letter?.1);
                }
                self.owner(value, &letters, text)
            }
            ("ExtGState", _) => match value.get_dict("SMask")? {
                Some(mask) if mask.is_dict()? => match mask.get_dict("G")? {
                    Some(form) => self.owner(&form, std::slice::from_ref(&form), text),
                    None => Ok(()),
                },
                _ => Ok(()),
            },
            _ => Ok(()),
        }
    }

    /// `streams` use the resources of `owner`. If it has none, they use the resources of the page (`text`).
    fn owner(
        &mut self,
        owner: &PdfObject,
        streams: &[PdfObject],
        text: &mut Vec<u8>,
    ) -> Result<()> {
        let own = owner.get_dict("Resources")?.is_some();
        let number = number(owner)?;
        if own && number != 0 && !self.seen.insert(number) {
            return Ok(());
        }
        let mut content = vec![b'\n'];
        for stream in streams {
            read(stream, &mut content)?;
        }
        if own {
            return self.resources(&mut owner.clone(), "Resources", content);
        }
        text.extend(content);
        Ok(())
    }

    /// The appearance of a field or a comment: a form, or groups of forms.
    fn looks(&mut self, looks: &PdfObject, text: &mut Vec<u8>, depth: usize) -> Result<()> {
        if looks.is_stream()? {
            return self.owner(looks, std::slice::from_ref(looks), text);
        }
        if looks.is_dict()? && depth < 3 {
            for look in looks.dict_iter()? {
                self.looks(&look?.1, text, depth + 1)?;
            }
        }
        Ok(())
    }

    /// Remembers the layer of an item. The item is a layer, a group of layers, or it has a layer.
    fn layer(&mut self, item: &PdfObject) -> Result<()> {
        self.layers.insert(number(item)?);
        for layer in [Some(item.clone()), item.get_dict("OC")?]
            .into_iter()
            .flatten()
        {
            self.layers.insert(number(&layer)?);
            if let Some(group) = layer.get_dict("OCGs")? {
                self.layers.insert(number(&group)?);
                for layer in group.array_iter().into_iter().flatten() {
                    self.layers.insert(number(&layer?)?);
                }
            }
        }
        Ok(())
    }
}

const GROUPS: [&str; 7] = [
    "XObject",
    "Font",
    "Pattern",
    "ExtGState",
    "Shading",
    "ColorSpace",
    "Properties",
];

/// The names in a content stream, with the group of the operator that comes after each name.
/// This is not a full parser. A name without a known operator gets the group "", which means all the groups.
/// Thus it can keep too much, but not too little.
fn names(content: &[u8]) -> Names {
    let end = |text: &[u8]| {
        text.iter()
            .position(|byte| b"\0\t\n\x0c\r ()<>[]{}/%".contains(byte))
            .unwrap_or(text.len())
    };
    let mut names = Names::new();
    let mut rest = content;
    while let Some(start) = rest.iter().position(|byte| *byte == b'/') {
        rest = &rest[start + 1..];
        let (name, after) = rest.split_at(end(rest));
        rest = after;
        // The font has its size between the name and the operator.
        let skip = after
            .iter()
            .position(|byte| !b"\0\t\n\x0c\r 0123456789.+-".contains(byte));
        let operator = &after[skip.unwrap_or(after.len())..];
        let group = match &operator[..end(operator)] {
            b"Do" => "XObject",
            b"Tf" => "Font",
            b"scn" | b"SCN" => "Pattern",
            b"gs" => "ExtGState",
            b"sh" => "Shading",
            b"cs" | b"CS" => "ColorSpace",
            b"BDC" | b"DP" => "Properties",
            _ => "",
        };
        names.insert((group, decode(name)));
    }
    names
}

/// "#20" in a name is the byte 0x20.
fn decode(name: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut index = 0;
    while index < name.len() {
        let code = name
            .get(index + 1..index + 3)
            .and_then(|code| std::str::from_utf8(code).ok());
        match code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            Some(byte) if name[index] == b'#' => {
                bytes.push(byte);
                index += 3;
            }
            _ => {
                bytes.push(name[index]);
                index += 1;
            }
        }
    }
    bytes
}

#[test]
fn names_have_the_group_of_their_operator() {
    let found = names(b"/Im#201 Do/F1 -9.5 Tf 0 1 /P1 scn /Tag /M1 BDC /A %x\nDo");
    let expected: [(&str, &[u8]); 6] = [
        ("XObject", b"Im 1"),
        ("Font", b"F1"),
        ("Pattern", b"P1"),
        ("", b"Tag"),
        ("Properties", b"M1"),
        ("", b"A"),
    ];
    assert_eq!(
        found,
        expected.map(|(group, name)| (group, name.to_vec())).into()
    );
}
