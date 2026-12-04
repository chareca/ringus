//! Copies pages into a new document. The new document has only what this code copies on purpose.

use std::collections::{HashMap, HashSet};

use mupdf::{
    Outline,
    pdf::{PdfDocument, PdfGraftMap, PdfObject},
};

use crate::{
    tools::{ErrorCode, Page},
    worker::{Result, count},
};

/// The parts of a page and of an action that the new document gets.
const PAGE: &str = "Contents Resources MediaBox CropBox BleedBox TrimBox ArtBox Rotate UserUnit Group Trans Dur Tabs VP Annots";
const ACTION: &str = "S URI IsMap D F NewWindow N JS T H Fields Flags Next State PreserveRB";

/// A document that gives its pages.
pub struct Source {
    pdf: PdfDocument,
    catalog: PdfObject,
    outlines: Vec<Outline>,
    files: PdfObject,
    /// Each page: its place in the document, and its data.
    pages: Vec<(PdfObject, PdfObject)>,
    /// The data of the links, the comments and the fields.
    notes: HashMap<i32, PdfObject>,
    /// The layers that a link shows or hides. The document has an empty list in their place.
    states: HashMap<i32, Vec<PdfObject>>,
    /// The forms and patterns without the resources of other pages.
    cleaned: HashSet<i32>,
}

impl Source {
    /// Takes the catalog, the pages, the comments and the fields out of the document, and leaves empty objects.
    /// Then a reference in a copied object cannot bring a page or a field that must not be in the new document.
    pub fn new(mut pdf: PdfDocument) -> Result<Self> {
        let end = pdf.count_objects()? as i32;
        for number in 1..end {
            if let Ok(Some(object)) = pdf.new_indirect(number, 0)?.resolve() {
                remove_missing(object, end)?;
            }
        }
        let root = pdf.catalog()?;
        let catalog = root.copy_dict()?;
        let dests = [
            Some(pdf.load_name_tree(PdfObject::new_name("Dests")?)?),
            catalog.get_dict("Dests")?,
        ];
        let mut found = Vec::new();
        if let Some(form) = catalog.get_dict("AcroForm")? {
            found.extend(items(&form, "Fields")?);
        }
        let (mut pages, mut places) = (Vec::new(), vec![root]);
        for index in 0..count(&pdf)? {
            let page = pdf.find_page(index as i32)?;
            let mut data = pdf.new_dict()?;
            data.dict_put("Type", PdfObject::new_name("Page")?)?;
            for key in PAGE.split(' ') {
                if let Some(value) = page.get_dict_inheritable(key)? {
                    data.dict_put(key, value)?;
                }
            }
            found.extend(items(&data, "Annots")?);
            places.push(page.clone());
            pages.push((page, data));
        }
        let (mut notes, mut states) = (HashMap::new(), HashMap::new());
        while let Some(note) = found.pop() {
            let number = note.as_indirect()?;
            if notes.contains_key(&number)
                || !note.is_dict()?
                || is(&note, "Type", "Page")?
                || is(&note, "Type", "Pages")?
            {
                continue;
            }
            found.extend(items(&note, "Kids")?);
            found.extend(note.get_dict("Parent")?);
            let mut data = if number == 0 { note } else { note.copy_dict()? };
            resolve_names(&mut pdf, &mut data, &dests, &mut states, 0)?;
            data.dict_delete("Kids")?;
            if is(&data, "FT", "Sig")? {
                data.dict_delete("V")?; // a signature is not valid in a different file
            }
            if number != 0 {
                notes.insert(number, data);
                places.push(pdf.new_indirect(number, 0)?);
            }
        }
        let source = Self {
            outlines: pdf.outlines()?,
            files: pdf.load_name_tree(PdfObject::new_name("EmbeddedFiles")?)?,
            pdf,
            catalog,
            pages,
            notes,
            states,
            cleaned: HashSet::new(),
        };
        for mut place in places {
            place.write_object(&source.pdf.new_dict()?)?;
        }
        Ok(source)
    }

    /// Copies these pages to the end of `target`, with their links and fields. Returns their bookmarks.
    pub fn copy(&mut self, target: &mut PdfDocument, pages: &[Page]) -> Result<Vec<Outline>> {
        let first = count(target)?;
        let mut moved = HashMap::new();
        for (position, page) in pages.iter().enumerate() {
            let position = (first + position) as u32;
            moved.entry(page.number as u32 - 1).or_insert(position);
        }
        let mut copier = Copier {
            map: target.new_graft_map()?,
            target,
            placed: HashSet::new(),
        };
        // If all the pages stay, then there is nothing to remove.
        let all = moved.len() == self.pages.len();

        let mut copies = Vec::new();
        for page in pages {
            if !all {
                self.clean(page.number - 1)?;
            }
            let (place, data) = &self.pages[page.number - 1];
            let mut data = data.copy_dict()?;
            let angle = data.get_dict("Rotate")?.map_or(Ok(0), |old| old.as_int())?;
            let angle = (angle + page.rotation).rem_euclid(360);
            data.dict_put("Rotate", PdfObject::new_int(angle)?)?;
            data.dict_delete("Annots")?;
            let copy = copier.place(place, &data)?;
            let end = count(copier.target)? as i32;
            copier.target.insert_page(end, &copy)?;
            copies.push(copy);
        }
        // The fields that have no parent, and the names of their fonts.
        let (mut fields, mut fonts) = (Vec::new(), b"/Helv 0 Tf /ZaDb 0 Tf ".to_vec());
        for (page, mut copy) in pages.iter().zip(copies) {
            let mut list = copier.target.new_array()?;
            for note in items(&self.pages[page.number - 1].1, "Annots")? {
                if !note.is_dict()? {
                    continue;
                }
                let data = self.notes.get(&note.as_indirect()?).unwrap_or(&note);
                if is(data, "Subtype", "Link")? && !copier.has_page_of(data)? {
                    continue;
                }
                let mut new = copier.place(&note, data)?;
                new.dict_put("P", copy.clone())?;
                if is(data, "Subtype", "Widget")? {
                    fields.extend(self.connect(&mut copier, data, new.clone())?);
                    if let Some(style) = new.get_dict_inheritable("DA")? {
                        fonts.extend(style.as_bytes()?);
                        fonts.push(b' ');
                    }
                }
                list.array_push(new)?;
            }
            if list.len()? > 0 {
                copy.dict_put("Annots", list)?;
            }
        }
        if !fields.is_empty() {
            self.copy_form(&mut copier, fields, (!all).then_some(fonts))?;
        }
        self.copy_layers(&mut copier)?;
        Ok(move_outlines(&self.outlines, &moved))
    }

    /// Copies the files that the document contains. The numbers are the sequence that a name tree must have.
    pub fn copy_files(&self, target: &PdfDocument) -> Result<()> {
        let mut map = target.new_graft_map()?;
        for (_, file) in entries(&self.files)? {
            let mut names = child(&mut target.catalog()?, "Names", target.new_dict()?)?;
            let mut tree = child(&mut names, "EmbeddedFiles", target.new_dict()?)?;
            let mut list = child(&mut tree, "Names", target.new_array()?)?;
            list.array_push(PdfObject::new_string(&format!("{:06}", list.len()?))?)?;
            list.array_push(map.graft_object(&file)?)?;
        }
        Ok(())
    }

    /// Copies the data of the full document. Only for a new document with all the pages: the data can show a removed page.
    pub fn copy_details(&self, target: &PdfDocument) -> Result<()> {
        self.copy_files(target)?;
        if let Some(info) = self.pdf.trailer()?.get_dict("Info")? {
            let info = target.graft_object(&info)?;
            target.trailer()?.dict_put("Info", info)?;
        }
        for key in ["Lang", "ViewerPreferences"] {
            if let Some(value) = self.catalog.get_dict(key)? {
                let value = target.graft_object(&value)?;
                target.catalog()?.dict_put(key, value)?;
            }
        }
        Ok(())
    }

    /// Copies the color profile that the pages use.
    pub fn copy_colors(&self, target: &PdfDocument) -> Result<()> {
        if let Some(colors) = self.catalog.get_dict("OutputIntents")? {
            let colors = target.graft_object(&colors)?;
            target.catalog()?.dict_put("OutputIntents", colors)?;
        }
        Ok(())
    }

    /// Puts the copy of a field into the copies of its parents. Returns the top parent, if it is new.
    fn connect(
        &self,
        copier: &mut Copier,
        data: &PdfObject,
        mut copy: PdfObject,
    ) -> Result<Option<PdfObject>> {
        let mut parent = data.get_dict("Parent")?;
        while let Some(place) = parent
            && let Some(data) = self.notes.get(&place.as_indirect()?)
        {
            if copier.placed.contains(&place.as_indirect()?) {
                let mut up = copier.map.graft_object(&place)?;
                extend(copier.target, &mut up, "Kids", vec![copy])?;
                return Ok(None);
            }
            let mut up = copier.place(&place, data)?;
            extend(copier.target, &mut up, "Kids", vec![copy])?;
            (copy, parent) = (up, data.get_dict("Parent")?);
        }
        copy.dict_delete("Parent")?;
        Ok(Some(copy))
    }

    /// Adds these fields to the form of the new document. `fonts` is the text that names the necessary fonts.
    fn copy_form(
        &mut self,
        copier: &mut Copier,
        mut fields: Vec<PdfObject>,
        fonts: Option<Vec<u8>>,
    ) -> Result<()> {
        let Some(old) = self.catalog.get_dict("AcroForm")? else {
            return Ok(());
        };
        let mut old = old.copy_dict()?;
        if let Some(mut fonts) = fonts {
            if let Some(style) = old.get_dict("DA")? {
                fonts.extend(style.as_bytes()?);
            }
            self.resources(&mut old, "DR", fonts)?;
        }
        let Copier { target, map, .. } = copier;
        for field in &mut fields {
            for key in ["DA", "Q"] {
                if let (None, Some(value)) = (field.get_dict(key)?, old.get_dict(key)?) {
                    field.dict_put(key, map.graft_object(&value)?)?;
                }
            }
        }
        let mut catalog = target.catalog()?;
        if catalog.get_dict("AcroForm")?.is_some() {
            // Fields with the same name share their value. A parent with a new name keeps them separate.
            let name = format!("file{}", count(target)?);
            let mut parent = target.new_dict()?;
            parent.dict_put("T", PdfObject::new_string(&name)?)?;
            let mut parent = target.add_object(&parent)?;
            for field in &mut fields {
                field.dict_put("Parent", parent.clone())?;
            }
            extend(target, &mut parent, "Kids", fields)?;
            fields = vec![parent];
        }
        let mut form = child(&mut catalog, "AcroForm", target.new_dict()?)?;
        extend(target, &mut form, "Fields", fields)?;
        for field in items(&old, "CO")? {
            if copier.placed.contains(&field.as_indirect()?) {
                extend(target, &mut form, "CO", vec![map.graft_object(&field)?])?;
            }
        }
        if let Some(value) = old.get_dict("NeedAppearances")? {
            form.dict_put("NeedAppearances", map.graft_object(&value)?)?;
        }
        if let Some(new) = old.get_dict("DR")? {
            let mut fonts = child(&mut form, "DR", target.new_dict()?)?;
            add_missing(&mut fonts, &map.graft_object(&new)?, true)?;
        }
        Ok(())
    }

    /// Adds the layers that the copied pages use. A layer that is hidden in the input must stay hidden.
    fn copy_layers(&self, copier: &mut Copier) -> Result<()> {
        // The pages are complete. A layer that gets its number after this point is not on these pages.
        let end = copier.target.count_objects()? as i32;
        let Some(old) = self.catalog.get_dict("OCProperties")? else {
            return Ok(());
        };
        let all = copier.used(items(&old, "OCGs")?, end)?;
        if all.is_empty() {
            return Ok(());
        }
        let mut catalog = copier.target.catalog()?;
        let mut layers = child(&mut catalog, "OCProperties", copier.target.new_dict()?)?;
        let mut config = child(&mut layers, "D", copier.target.new_dict()?)?;
        if let Some(old) = old.get_dict("D")? {
            for key in ["OFF", "Order", "AS", "RBGroups", "Locked"] {
                let list = copier.used(items(&old, key)?, end)?;
                extend(copier.target, &mut config, key, list)?;
            }
            if old.get_dict("Intent")?.is_some() {
                config.dict_put("Intent", PdfObject::new_name("All")?)?;
            }
            // All the layers of this file are hidden, but not the layers in the list "ON".
            if is(&old, "BaseState", "OFF")? {
                let visible = copier.used(items(&old, "ON")?, end)?;
                let number = |layer: &PdfObject| layer.as_indirect().unwrap_or(0);
                let mut hidden = all.clone();
                hidden.retain(|layer| visible.iter().all(|other| number(other) != number(layer)));
                extend(copier.target, &mut config, "OFF", hidden)?;
            }
        }
        for (number, state) in &self.states {
            let mut list = copier
                .map
                .graft_object(&self.pdf.new_indirect(*number, 0)?)?;
            for item in copier.used(state.clone(), end)? {
                list.array_push(item)?;
            }
        }
        extend(copier.target, &mut layers, "OCGs", all)
    }

    /// Removes the resources of other pages from a page and its comments.
    fn clean(&mut self, index: usize) -> Result<()> {
        let mut page = self.pages[index].1.copy_dict()?;
        let mut text = Vec::new();
        let mut content = items(&page, "Contents")?;
        content.extend(page.get_dict("Contents")?);
        read(content, &mut text)?;
        for note in items(&page, "Annots")? {
            let data = self.notes.get(&note.as_indirect()?).unwrap_or(&note);
            for look in ["AP", "MK", "RO"].map(|key| data.get_dict(key)) {
                if let Some(mut look) = look? {
                    self.looks(&mut look, &mut text, 0)?;
                }
            }
        }
        self.resources(&mut page, "Resources", text)?;
        self.pages[index].1 = page;
        Ok(())
    }

    /// Keeps only the fonts, images... that the text of the content names.
    fn resources(&mut self, owner: &mut PdfObject, key: &str, mut text: Vec<u8>) -> Result<()> {
        let Some(old) = owner.get_dict(key)? else {
            return Ok(());
        };
        let mut new = self.pdf.new_dict()?;
        let mut copied = HashSet::new();
        // A form without resources uses the resources of its page. Then its text names more of them.
        while !text.is_empty() {
            let used = names(&text);
            text.clear();
            for group in GROUPS {
                let Some(all) = old.get_dict(group)? else {
                    continue;
                };
                for (name, mut value) in entries(&all)? {
                    let id = (group, name.as_name()?);
                    let needed = used.contains(&id)
                        || used.contains(&("", id.1.clone()))
                        || (group == "ColorSpace" && id.1.starts_with(b"Default"));
                    if needed && copied.insert(id) {
                        self.item(group, &mut value, &mut text)?;
                        child(&mut new, group, self.pdf.new_dict()?)?.dict_put(name, value)?;
                    }
                }
            }
        }
        Ok(owner.dict_put(key, new)?)
    }

    /// Cleans an item that has its own content.
    fn item(&mut self, group: &str, value: &mut PdfObject, text: &mut Vec<u8>) -> Result<()> {
        match group {
            "XObject" if is(value, "Subtype", "Image")? => {}
            "XObject" | "Pattern" => {
                self.owner(value, vec![value.clone()], text)?;
                if let Some(mut state) = value.get_dict("ExtGState")? {
                    self.item("ExtGState", &mut state, text)?;
                }
            }
            "Font" if is(value, "Subtype", "Type3")? => {
                let letters = value.get_dict("CharProcs")?;
                let letters = letters.map_or(Ok(Vec::new()), |letters| entries(&letters))?;
                let letters = letters.into_iter().map(|(_, letter)| letter).collect();
                self.owner(value, letters, text)?;
            }
            "ExtGState" => {
                for mut font in items(value, "Font")? {
                    self.item("Font", &mut font, text)?;
                }
                if let Some(mask) = value.get_dict("SMask")?
                    && let Some(mut form) = mask.get_dict("G")?
                {
                    self.item("XObject", &mut form, text)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The content uses the resources of its owner. If it has none, it uses the resources of the page (`text`).
    fn owner(
        &mut self,
        owner: &mut PdfObject,
        content: Vec<PdfObject>,
        text: &mut Vec<u8>,
    ) -> Result<()> {
        if owner.get_dict("Resources")?.is_none() {
            return read(content, text);
        }
        let number = owner.as_indirect()?;
        if number == 0 || self.cleaned.insert(number) {
            let mut text = Vec::new();
            read(content, &mut text)?;
            self.resources(owner, "Resources", text)?;
        }
        Ok(())
    }

    /// The appearance of a field or a comment: a form, or groups of forms.
    fn looks(&mut self, look: &mut PdfObject, text: &mut Vec<u8>, depth: usize) -> Result<()> {
        if look.is_stream()? {
            return self.item("XObject", look, text);
        }
        for (_, mut look) in entries(look)?.into_iter().filter(|_| depth < 3) {
            self.looks(&mut look, text, depth + 1)?;
        }
        Ok(())
    }
}

/// Copies objects from one document to another.
struct Copier<'a> {
    target: &'a mut PdfDocument,
    map: PdfGraftMap,
    /// The pages, comments and fields that are in the new document.
    placed: HashSet<i32>,
}

impl Copier<'_> {
    /// Writes the data into the object that takes the place of `old`. If that object has data, makes a new one.
    fn place(&mut self, old: &PdfObject, data: &PdfObject) -> Result<PdfObject> {
        let data = self.map.graft_object(data)?;
        let number = old.as_indirect()?;
        if number == 0 || !self.placed.insert(number) {
            return Ok(self.target.add_object(&data)?);
        }
        let mut new = self.map.graft_object(old)?;
        new.write_object(&data)?;
        Ok(new)
    }

    /// True if the page that the link opens is in the new document.
    fn has_page_of(&self, link: &PdfObject) -> Result<bool> {
        let dest = match link.get_dict("A")? {
            Some(action) if is(&action, "S", "GoTo")? => items(&action, "D")?,
            Some(_) => return Ok(true),
            None => items(link, "Dest")?,
        };
        let page = dest.first().map_or(Ok(0), |page| page.as_indirect())?;
        Ok(self.placed.contains(&page))
    }

    /// Copies only the layers with a number before `end`, with the groups that contain them.
    fn used(&mut self, list: Vec<PdfObject>, end: i32) -> Result<Vec<PdfObject>> {
        let mut used = Vec::new();
        for item in list {
            if item.is_array()? {
                let group = self.used(elements(&item)?, end)?;
                if group.iter().any(|item| !item.is_string().unwrap_or(false)) {
                    let mut list = self.target.new_array()?;
                    for item in group {
                        list.array_push(item)?;
                    }
                    used.push(list);
                }
            } else if item.is_string()? || item.is_name()? {
                used.push(item); // the label of a group, or the "ON" and "OFF" of a link
            } else if item.get_dict("OCGs")?.is_some() {
                let layers = self.used(items(&item, "OCGs")?, end)?;
                let mut rule = self.target.new_dict()?;
                for key in ["Event", "Category"] {
                    if let Some(value) = item.get_dict(key)? {
                        rule.dict_put(key, self.map.graft_object(&value)?)?;
                    }
                }
                extend(self.target, &mut rule, "OCGs", layers)?;
                used.push(rule);
            } else {
                let layer = self.map.graft_object(&item)?;
                if (1..end).contains(&layer.as_indirect()?) {
                    used.push(layer);
                }
            }
        }
        Ok(used)
    }
}

/// MuPDF cannot copy a reference to an object that is after the end of the document. Such a reference means `null`.
fn remove_missing(mut owner: PdfObject, end: i32) -> Result<()> {
    let missing = |value: &PdfObject| -> Result<bool> {
        Ok(value.is_indirect()? && !(1..end).contains(&value.as_indirect()?))
    };
    for index in 0..owner.len()? as i32 {
        match owner.get_array(index)? {
            Some(value) if missing(&value)? => owner.array_put(index, PdfObject::new_null())?,
            Some(value) if !value.is_indirect()? => remove_missing(value, end)?,
            _ => {}
        }
    }
    for (key, value) in entries(&owner)? {
        if missing(&value)? {
            owner.dict_delete(key)?;
        } else if !value.is_indirect()? {
            remove_missing(value, end)?;
        }
    }
    Ok(())
}

/// The items of a list. `null` means that there is no item.
fn elements(list: &PdfObject) -> Result<Vec<PdfObject>> {
    let mut all = Vec::new();
    for index in 0..list.len()? {
        all.extend(list.get_array(index as i32)?);
    }
    Ok(all)
}

fn items(owner: &PdfObject, key: &str) -> Result<Vec<PdfObject>> {
    owner
        .get_dict(key)?
        .map_or(Ok(Vec::new()), |list| elements(&list))
}

fn entries(dict: &PdfObject) -> Result<Vec<(PdfObject, PdfObject)>> {
    let mut all = Vec::new();
    for index in 0..dict.dict_len()? as i32 {
        all.extend(dict.get_dict_key(index)?.zip(dict.get_dict_val(index)?));
    }
    Ok(all)
}

fn is(owner: &PdfObject, key: &str, name: &str) -> Result<bool> {
    match owner.get_dict(key)? {
        Some(value) => Ok(value.as_name()? == name.as_bytes()),
        None => Ok(false),
    }
}

/// The value of `key`. If there is none, `new` becomes the value.
fn child(owner: &mut PdfObject, key: &str, new: PdfObject) -> Result<PdfObject> {
    if let Some(old) = owner.get_dict(key)? {
        return Ok(old);
    }
    owner.dict_put(key, new)?;
    Ok(owner.get_dict(key)?.ok_or(ErrorCode::Internal)?)
}

fn extend(pdf: &PdfDocument, owner: &mut PdfObject, key: &str, new: Vec<PdfObject>) -> Result<()> {
    for item in new {
        child(owner, key, pdf.new_array()?)?.array_push(item)?;
    }
    Ok(())
}

/// A link can use a name from a list of the document. The new document does not have this list.
fn resolve_names(
    pdf: &mut PdfDocument,
    link: &mut PdfObject,
    dests: &[Option<PdfObject>],
    states: &mut HashMap<i32, Vec<PdfObject>>,
    depth: usize,
) -> Result<()> {
    let action = link.get_dict("S")?.is_some();
    for (key, _) in entries(link)?.into_iter().filter(|_| action) {
        let name = key.as_name()?;
        if !ACTION.split(' ').any(|known| known.as_bytes() == name) {
            link.dict_delete(key)?;
        }
    }
    if let Some(state) = link.get_dict("State")?.filter(|_| action)
        && !states.contains_key(&state.as_indirect()?)
    {
        let place = pdf.add_object(&pdf.new_array()?)?;
        states.insert(place.as_indirect()?, elements(&state)?);
        link.dict_put("State", place)?;
    }
    let remote = is(link, "S", "GoToR")? || is(link, "S", "GoToE")?;
    let key = if action { "D" } else { "Dest" };
    if let Some(value) = link.get_dict(key)?.filter(|_| !remote)
        && !value.is_array()?
    {
        let name = if value.is_name()? {
            String::from_utf8_lossy(&value.as_name()?).into_owned()
        } else {
            value.as_string_lossy()?
        };
        link.dict_delete(key)?;
        for dests in dests.iter().flatten() {
            if let Some(mut page) = dests.get_dict(name.as_str())? {
                page = page.get_dict("D")?.unwrap_or(page);
                if page.is_array()? {
                    link.dict_put(key, page)?;
                    break;
                }
            }
        }
    }
    let mut next = items(link, "Next")?;
    next.extend(link.get_dict("Next")?);
    next.extend(link.get_dict("A")?);
    if let Some(events) = link.get_dict("AA")? {
        next.extend(entries(&events)?.into_iter().map(|(_, action)| action));
    }
    for mut action in next.into_iter().filter(|_| depth < 10) {
        resolve_names(pdf, &mut action, dests, states, depth + 1)?;
    }
    Ok(())
}

/// Adds the fonts and the other resources that the form does not have.
/// ponytail: if two forms use one name for different fonts, the first font stays. A correction must rename the second one.
fn add_missing(old: &mut PdfObject, new: &PdfObject, groups: bool) -> Result<()> {
    for (key, value) in entries(new)? {
        match old.get_dict(key.clone())? {
            None => old.dict_put(key, value)?,
            Some(mut group) if groups => add_missing(&mut group, &value, false)?,
            _ => {}
        }
    }
    Ok(())
}

/// Keeps the bookmarks of the pages in `moved`, the web links, and the groups that are not empty.
fn move_outlines(outlines: &[Outline], moved: &HashMap<u32, u32>) -> Vec<Outline> {
    let mut kept = Vec::new();
    for outline in outlines {
        let down = move_outlines(&outline.down, moved);
        let mut dest = outline.dest;
        let uri = outline.uri.clone().filter(|uri| !uri.starts_with('#'));
        let keep = match &mut dest {
            Some(dest) => {
                let page = moved.get(&dest.loc.page_number);
                page.inspect(|page| dest.loc.page_number = **page).is_some()
            }
            None => !down.is_empty() || uri.is_some(),
        };
        if keep {
            let title = outline.title.clone();
            kept.push(Outline {
                title,
                uri,
                dest,
                down,
            });
        } else {
            kept.extend(down);
        }
    }
    kept
}

fn read(content: Vec<PdfObject>, text: &mut Vec<u8>) -> Result<()> {
    for part in content {
        if part.is_stream()? {
            text.extend(part.read_stream()?);
            text.push(b'\n');
        }
    }
    Ok(())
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
fn names(content: &[u8]) -> HashSet<(&'static str, Vec<u8>)> {
    let end = |text: &[u8]| {
        text.iter()
            .position(|byte| b"\0\t\n\x0c\r ()<>[]{}/%".contains(byte))
            .unwrap_or(text.len())
    };
    let mut names = HashSet::new();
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
