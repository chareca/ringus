//! MuPDF writes each content stream of a PDF again with its content filter.
//! Each inline image (BI ... ID ... EI) gets new data from its pixels.
//! The filter writes only the operators that MuPDF reads. Thus no EXIF, XMP or JPEG 2000 box of an inline
//! image stays, and no bytes after a syntax error stay (pdf-interpret.c). See the known limits below.
//!
//! mupdf-rs does not expose the image callback of the sanitize filter, so this module uses mupdf-sys.
//! Rules for the unsafe code:
//! - It uses its own MuPDF context. The context of mupdf-rs does not change.
//! - It calls only `mupdf_*` wrappers and functions that cannot throw (keep, drop, getters).
//!   The wrappers catch MuPDF errors with fz_try, so no longjmp goes over a Rust frame.
//! - Each wrapper call gets a new error pointer (`call`). A wrapper writes it only on failure.
//! - The image callback runs inside the fz_try of MuPDF. It calls only wrappers.
//!   A panic in an `extern "C"` function stops the process, so no panic goes into C.
//! - Each reference has an owner (Obj, Pixmap, Page, Annot, Session), so each path drops it.
//!   Some wrappers keep their result (for example mupdf_pdf_dict_get). mupdf_pdf_annot_obj does not.
//! - Known limit: an inline image mask keeps its compressed bytes (see image_callback).
//! - Known limit: a form or an appearance without its own /Resources, that no page filter reaches first,
//!   goes through the filter without resources. Then operators that use resources go from it.
//! - Known limit: the last check (check_decoded) stops the job for any MuPDF warning during a decode,
//!   also a warning after all the data (for example a wrong zlib checksum).
//! - Known limit: the filter writes a tag (BDC) only when content follows, so an empty marked sequence goes.
//! - Known limit: the form recursion of MuPDF has no depth limit. A very deep chain of forms can stop
//!   the worker. Then the job fails, and the app continues.

use std::{
    alloc::{self, Layout},
    cell::Cell,
    ffi::{CStr, CString, c_char, c_void},
    ptr,
};

use mupdf_sys::*;

use crate::tools::{ErrorCode, Failure};

/// The memory limit of a context. The tests can make it smaller.
fn memory_limit() -> usize {
    #[cfg(debug_assertions)]
    if let Some(limit) = std::env::var("RINGUS_CONTENT_MEMORY")
        .ok()
        .and_then(|limit| limit.parse().ok())
    {
        return limit;
    }
    MAX_CONTEXT_BYTES
}

/// The limit of the pixels of one inline image, the same as for a page.
const MAX_PIXELS: f64 = 100_000_000.0;
/// The limit of the decoded data of all the inline images of one file. The memory goes between files.
/// The writer writes 8-bit pixels, so a small file can give a very large one.
/// 400 MB is the size of the largest single image (100 M pixels, 4 components).
pub const MAX_INLINE_BYTES: u64 = 400_000_000;

type Error = *mut mupdf_error_t;

/// Calls a wrapper with a new error pointer. The log gets only the type of the error: its message can
/// contain a path.
unsafe fn call<T>(work: impl FnOnce(*mut Error) -> T) -> Result<T, Failure> {
    let mut error: Error = ptr::null_mut();
    let value = work(&mut error);
    if error.is_null() {
        return Ok(value);
    }
    // SAFETY: the wrapper made the error, and only this function has it.
    let kind = unsafe {
        let kind = (*error).type_;
        mupdf_drop_error(error);
        kind
    };
    // FZ_ERROR_SYSTEM (a file operation, or a failed allocation: fitz/memory.c) is CannotWrite, the same as
    // `From<mupdf::Error>` in worker.rs. Each other type is UnsupportedFile, where worker.rs gives DamagedFile:
    // here the file opened, and repair cannot make MuPDF read this content.
    let code = if kind == FZ_ERROR_SYSTEM as i32 {
        ErrorCode::CannotWrite
    } else {
        ErrorCode::UnsupportedFile
    };
    Err(Failure::new(code, format!("content (MuPDF error {kind})")))
}

/// Owns one reference to a PDF object.
struct Obj(*mut fz_context, *mut pdf_obj);

impl Drop for Obj {
    fn drop(&mut self) {
        // SAFETY: pdf_drop_obj accepts null and does not throw.
        unsafe { pdf_drop_obj(self.0, self.1) };
    }
}

/// Owns a loaded page.
struct Page(*mut fz_context, *mut fz_page);

impl Drop for Page {
    fn drop(&mut self) {
        // SAFETY: fz_drop_page accepts null and does not throw.
        unsafe { fz_drop_page(self.0, self.1) };
    }
}

/// Owns a reference to an annotation.
struct Annot(*mut fz_context, *mut pdf_annot);

impl Drop for Annot {
    fn drop(&mut self) {
        // SAFETY: pdf_drop_annot accepts null and does not throw.
        unsafe { pdf_drop_annot(self.0, self.1) };
    }
}

/// Owns a pixmap.
struct Pixmap(*mut fz_context, *mut fz_pixmap);

impl Drop for Pixmap {
    fn drop(&mut self) {
        // SAFETY: fz_drop_pixmap accepts null and does not throw.
        unsafe { fz_drop_pixmap(self.0, self.1) };
    }
}

/// A name object, for example /AP.
fn name(ctx: *mut fz_context, text: &CStr) -> Result<Obj, Failure> {
    // SAFETY: the wrapper catches MuPDF errors.
    unsafe { call(|error| Obj(ctx, mupdf_pdf_new_name(ctx, text.as_ptr(), error))) }
}

/// The memory limit of the MuPDF context of clean. MuPDF decodes an inline image before the image
/// callback (fitz/image.c), so only the allocator can stop a very large one.
pub const MAX_CONTEXT_BYTES: usize = 1 << 30;
/// The version of the MuPDF headers. fz_new_context_imp refuses a different library version. The bindings
/// do not contain FZ_VERSION (mupdf-sys removes it in build.rs). Change it with the rev in Cargo.toml.
const MUPDF_VERSION: &CStr = c"1.27.2";
const HEADER: usize = 16;

/// The memory that the MuPDF context uses, with a limit. `over`: an allocation was over the limit.
struct Memory {
    used: Cell<usize>,
    limit: Cell<usize>,
    over: Cell<bool>,
    /// The most memory in use since the last reset.
    peak: Cell<usize>,
    /// An allocation was refused since the last reset, also when a later one succeeded.
    refused: Cell<bool>,
    /// MuPDF gave a warning since the last reset. A read error of a stream is only a warning (fz_available).
    warned: Cell<bool>,
}

unsafe extern "C" fn memory_warning(user: *mut c_void, _message: *const c_char) {
    // SAFETY: `user` is the Memory of the session, which lives longer than the context.
    unsafe { (*user.cast::<Memory>()).warned.set(true) };
}

impl Memory {
    /// A successful allocation. MuPDF retries a refused allocation after it frees its cache
    /// (fitz/memory.c), so a success after a refusal means that the refusal did not stop the work.
    fn add(&self, size: usize) {
        self.used.set(self.used.get() + size);
        self.peak.set(self.peak.get().max(self.used.get()));
        self.over.set(false);
    }

    fn refuse(&self) {
        self.over.set(true);
        self.refused.set(true);
    }
}

/// Each block starts with its size, so free and realloc know it.
unsafe extern "C" fn memory_malloc(user: *mut c_void, size: usize) -> *mut c_void {
    // SAFETY: `user` is the Memory of the session, which lives longer than the context.
    unsafe {
        let memory = &*user.cast::<Memory>();
        if memory.used.get().saturating_add(size) > memory.limit.get() {
            memory.refuse();
            return ptr::null_mut();
        }
        let Some(layout) = size
            .checked_add(HEADER)
            .and_then(|total| Layout::from_size_align(total, HEADER).ok())
        else {
            return ptr::null_mut();
        };
        let block = alloc::alloc(layout);
        if block.is_null() {
            return ptr::null_mut();
        }
        block.cast::<usize>().write(size);
        memory.add(size);
        block.add(HEADER).cast()
    }
}

unsafe extern "C" fn memory_free(user: *mut c_void, pointer: *mut c_void) {
    if pointer.is_null() {
        return;
    }
    // SAFETY: memory_malloc or memory_realloc made the block, with its size before it.
    unsafe {
        let memory = &*user.cast::<Memory>();
        let block = pointer.cast::<u8>().sub(HEADER);
        let size = block.cast::<usize>().read();
        alloc::dealloc(
            block,
            Layout::from_size_align_unchecked(size + HEADER, HEADER),
        );
        memory.used.set(memory.used.get() - size);
    }
}

unsafe extern "C" fn memory_realloc(
    user: *mut c_void,
    pointer: *mut c_void,
    size: usize,
) -> *mut c_void {
    // SAFETY: as in memory_malloc and memory_free.
    unsafe {
        if pointer.is_null() {
            return memory_malloc(user, size);
        }
        if size == 0 {
            memory_free(user, pointer);
            return ptr::null_mut();
        }
        let memory = &*user.cast::<Memory>();
        let block = pointer.cast::<u8>().sub(HEADER);
        let old = block.cast::<usize>().read();
        if (memory.used.get() - old).saturating_add(size) > memory.limit.get() {
            memory.refuse();
            return ptr::null_mut();
        }
        let Some(total) = size.checked_add(HEADER) else {
            return ptr::null_mut();
        };
        let layout = Layout::from_size_align_unchecked(old + HEADER, HEADER);
        let block = alloc::realloc(block, layout, total);
        if block.is_null() {
            return ptr::null_mut();
        }
        block.cast::<usize>().write(size);
        memory.used.set(memory.used.get() - old);
        memory.add(size);
        block.add(HEADER).cast()
    }
}

/// Owns the context, its memory and the document.
struct Session {
    ctx: *mut fz_context,
    doc: *mut fz_document,
    pdf: *mut pdf_document,
    memory: Box<Memory>,
    _allocator: Box<fz_alloc_context>,
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the pointers come from MuPDF, are dropped one time, and the drop functions do not throw.
        // The memory and the allocator go after the context.
        unsafe {
            if !self.doc.is_null() {
                fz_drop_document(self.ctx, self.doc);
            }
            fz_drop_context(self.ctx);
        }
    }
}

impl Session {
    fn open(input: &str, password: Option<&str>) -> Result<Self, Failure> {
        let failed = || Failure::new(ErrorCode::UnsupportedFile, "content (path)");
        let input = CString::new(input).map_err(|_| failed())?;
        let password = password
            .map(CString::new)
            .transpose()
            .map_err(|_| failed())?;
        let memory = Box::new(Memory {
            used: Cell::new(0),
            limit: Cell::new(memory_limit()),
            over: Cell::new(false),
            peak: Cell::new(0),
            refused: Cell::new(false),
            warned: Cell::new(false),
        });
        let allocator = Box::new(fz_alloc_context {
            user: ptr::from_ref(&*memory).cast_mut().cast(),
            malloc: Some(memory_malloc),
            realloc: Some(memory_realloc),
            free: Some(memory_free),
        });
        // SAFETY: see the rules at the top of this module. The context gets no locks: one thread uses it.
        unsafe {
            // FZ_STORE_DEFAULT: the cache of MuPDF stays far below the memory limit.
            let store = FZ_STORE_DEFAULT as usize;
            let ctx = fz_new_context_imp(&*allocator, ptr::null(), store, MUPDF_VERSION.as_ptr());
            if ctx.is_null() {
                return Err(Failure::new(ErrorCode::Internal, "context"));
            }
            let mut session = Self {
                ctx,
                doc: ptr::null_mut(),
                pdf: ptr::null_mut(),
                memory,
                _allocator: allocator,
            };
            // These calls do not throw: the context has its list of handlers, and the list has space for all
            // the handlers (fitz/document.c). The messages go nowhere, as in mupdf_new_base_context.
            fz_register_document_handlers(ctx);
            let user = ptr::from_ref(&*session.memory).cast_mut().cast();
            fz_set_warning_callback(ctx, Some(memory_warning), user);
            fz_set_error_callback(ctx, None, ptr::null_mut());
            session.doc = call(|error| mupdf_open_document(ctx, input.as_ptr(), error))?;
            if let Some(password) = &password {
                let doc = session.doc;
                if !call(|error| mupdf_authenticate_password(ctx, doc, password.as_ptr(), error))? {
                    return Err(Failure::new(ErrorCode::WrongPassword, "content"));
                }
            }
            session.pdf = pdf_document_from_fz_document(ctx, session.doc);
            if session.pdf.is_null() {
                return Err(failed());
            }
            Ok(session)
        }
    }

    /// An error after an allocation over the limit is a file that is too large, not a disk error.
    fn limit<T>(&self, result: Result<T, Failure>) -> Result<T, Failure> {
        match result {
            Err(_) if self.memory.over.get() => Err(Failure::new(
                ErrorCode::FileTooLarge,
                "content (memory limit)",
            )),
            result => result,
        }
    }

    fn page(&self, number: i32) -> Result<(Page, *mut pdf_page), Failure> {
        let (ctx, doc) = (self.ctx, self.doc);
        // SAFETY: the document is open. The wrapper catches MuPDF errors.
        unsafe {
            let page = Page(ctx, call(|error| mupdf_load_page(ctx, doc, number, error))?);
            let pdf_page = pdf_page_from_fz_page(ctx, page.1);
            if pdf_page.is_null() {
                return Err(Failure::new(ErrorCode::UnsupportedFile, "content (page)"));
            }
            Ok((page, pdf_page))
        }
    }

    /// Saves with garbage collection, so the old streams that nothing uses do not go into the file.
    fn save(&self, output: &str) -> Result<(), Failure> {
        let output = CString::new(output)
            .map_err(|_| Failure::new(ErrorCode::CannotWrite, "content (path)"))?;
        // SAFETY: the document is open. The wrapper catches MuPDF errors.
        unsafe {
            let mut write = pdf_default_write_options;
            write.do_encrypt = PDF_ENCRYPT_KEEP as _;
            write.do_garbage = 1;
            let (ctx, pdf) = (self.ctx, self.pdf);
            call(|error| mupdf_pdf_save_document(ctx, pdf, output.as_ptr(), write, error))
        }
    }
}

/// The first failure of the image callback.
struct Images {
    failure: Option<Failure>,
    /// The bytes of decoded data that the next inline images can use.
    budget: u64,
}

/// Runs `work` with filter options that send each image to the callback.
fn with_filter<T>(
    images: &mut Images,
    work: impl FnOnce(&mut pdf_filter_options) -> Result<T, Failure>,
) -> Result<T, Failure> {
    let mut sanitize = pdf_sanitize_filter_options {
        opaque: ptr::from_mut(images).cast(),
        image_filter: Some(image_callback),
        text_filter: None,
        after_text_object: None,
        culler: None,
    };
    let mut factories = [
        pdf_filter_factory {
            filter: Some(pdf_new_sanitize_filter),
            options: (&raw mut sanitize).cast(),
        },
        pdf_filter_factory {
            filter: None,
            options: ptr::null_mut(),
        },
    ];
    // recurse: also forms, tiling patterns, soft masks and the letters of Type 3 fonts.
    let mut options = pdf_filter_options {
        recurse: 1,
        instance_forms: 0,
        ascii: 0,
        no_update: 0,
        opaque: ptr::null_mut(),
        complete: None,
        filters: factories.as_mut_ptr(),
        newlines: 0,
    };
    let result = work(&mut options);
    match images.failure.take() {
        Some(failure) => Err(failure),
        None => result,
    }
}

/// Reads `input` and writes the content of the pages and of their comments and fields again.
/// Then it saves the result to `output`. The encryption stays. The result is the budget that remains.
pub fn rewrite(
    input: &str,
    password: Option<&str>,
    output: &str,
    budget: u64,
) -> Result<u64, Failure> {
    let session = Session::open(input, password)?;
    let result = rewrite_pages(&session, output, budget);
    session.limit(result)
}

fn rewrite_pages(session: &Session, output: &str, budget: u64) -> Result<u64, Failure> {
    let (ctx, pdf) = (session.ctx, session.pdf);
    let mut images = Images {
        failure: None,
        budget,
    };
    // SAFETY: the session owns the context and the document. The wrappers catch MuPDF errors.
    unsafe {
        let doc = session.doc;
        let pages = call(|error| mupdf_document_page_count(ctx, doc, error))?;
        with_filter(&mut images, |options| {
            for number in 0..pages {
                let (_page, page) = session.page(number)?;
                call(|error| mupdf_pdf_filter_page_contents(ctx, page, options, error))?;
                // MuPDF keeps the comments and the fields (widgets) in two lists.
                // It does not load links and popups (pdf-annot.c): the second pass writes them.
                let mut annot = pdf_first_annot(ctx, page);
                while !annot.is_null() {
                    filter_appearances(ctx, pdf, annot, options)?;
                    annot = pdf_next_annot(ctx, annot);
                }
                let mut widget = pdf_first_widget(ctx, page);
                while !widget.is_null() {
                    filter_appearances(ctx, pdf, widget, options)?;
                    widget = pdf_next_widget(ctx, widget);
                }
            }
            Ok(())
        })?;
    }
    session.save(output)?;
    Ok(images.budget)
}

/// Writes these streams again as content: for example icons of fields, unused forms and soft masks.
/// Bytes that MuPDF does not read as content do not stay.
/// The streams go into the appearance of a new comment on the first page. Then the comment goes.
pub fn rewrite_streams(
    input: &str,
    password: Option<&str>,
    streams: &[i32],
    output: &str,
    budget: u64,
) -> Result<(), Failure> {
    let session = Session::open(input, password)?;
    let result = rewrite_listed(&session, streams, output, budget);
    session.limit(result)
}

fn rewrite_listed(
    session: &Session,
    streams: &[i32],
    output: &str,
    budget: u64,
) -> Result<(), Failure> {
    let (ctx, pdf) = (session.ctx, session.pdf);
    let mut images = Images {
        failure: None,
        budget,
    };
    // SAFETY: the session owns the context and the document. The wrappers catch MuPDF errors.
    unsafe {
        let (_page, page) = session.page(0)?;
        // The new comment changes /Annots of the page. Then the original value comes back, also when it
        // was not there, or when it was not an array.
        let annots = name(ctx, c"Annots")?;
        let page_object = (*page).obj;
        let original = Obj(
            ctx,
            call(|error| mupdf_pdf_dict_get(ctx, page_object, annots.1, error))?,
        );
        let annot = Annot(
            ctx,
            call(|error| mupdf_pdf_create_annot(ctx, page, PDF_ANNOT_SQUARE as _, error))?,
        );
        let mut objects = Vec::new();
        for number in streams {
            objects.push(Obj(
                ctx,
                call(|error| mupdf_pdf_new_indirect(ctx, pdf, *number, 0, error))?,
            ));
        }
        let pointers: Vec<_> = objects.iter().map(|object| object.1).collect();
        let result = with_filter(&mut images, |options| {
            filter_streams(ctx, pdf, annot.1, &pointers, options)
        });
        call(|error| mupdf_pdf_delete_annot(ctx, page, annot.1, error))?;
        if original.1.is_null() {
            call(|error| mupdf_pdf_dict_delete(ctx, page_object, annots.1, error))?;
        } else {
            call(|error| mupdf_pdf_dict_put(ctx, page_object, annots.1, original.1, error))?;
        }
        result?;
    }
    session.save(output)
}

/// MuPDF filters only the appearance streams at the top of /AP. The streams of the states (for example
/// /On and /Off of a check box) are in dictionaries.
unsafe fn filter_appearances(
    ctx: *mut fz_context,
    pdf: *mut pdf_document,
    annot: *mut pdf_annot,
    options: &mut pdf_filter_options,
) -> Result<(), Failure> {
    // SAFETY: the objects come from the annotation of a loaded page. The wrappers catch MuPDF errors.
    unsafe {
        let object = call(|error| mupdf_pdf_annot_obj(ctx, annot, error))?;
        let ap = name(ctx, c"AP")?;
        // mupdf_pdf_dict_get and mupdf_pdf_dict_get_val keep their result: Obj owns it.
        // mupdf_pdf_annot_obj does not: the annotation owns its object.
        let appearance = Obj(
            ctx,
            call(|error| mupdf_pdf_dict_get(ctx, object, ap.1, error))?,
        );
        let original = appearance.1;
        if original.is_null() || !call(|error| mupdf_pdf_is_dict(ctx, original, error))? {
            return Ok(());
        }
        // The owners of the streams, until the filter is complete.
        let mut streams = Vec::new();
        let entries = call(|error| mupdf_pdf_dict_len(ctx, original, error))?;
        for index in 0..entries {
            let value = Obj(
                ctx,
                call(|error| mupdf_pdf_dict_get_val(ctx, original, index, error))?,
            );
            if call(|error| mupdf_pdf_is_stream(ctx, value.1, error))? {
                streams.push(value);
            } else if call(|error| mupdf_pdf_is_dict(ctx, value.1, error))? {
                let states = call(|error| mupdf_pdf_dict_len(ctx, value.1, error))?;
                for state in 0..states {
                    let stream = Obj(
                        ctx,
                        call(|error| mupdf_pdf_dict_get_val(ctx, value.1, state, error))?,
                    );
                    if call(|error| mupdf_pdf_is_stream(ctx, stream.1, error))? {
                        streams.push(stream);
                    }
                }
            }
        }
        let pointers: Vec<_> = streams.iter().map(|stream| stream.1).collect();
        filter_streams(ctx, pdf, annot, &pointers, options)
    }
}

/// For a moment, the /AP of `annot` has the streams at its top, so the filter of MuPDF writes them again.
/// Then the original /AP comes back, also after an error of the filter.
unsafe fn filter_streams(
    ctx: *mut fz_context,
    pdf: *mut pdf_document,
    annot: *mut pdf_annot,
    streams: &[*mut pdf_obj],
    options: &mut pdf_filter_options,
) -> Result<(), Failure> {
    // SAFETY: the annotation is on a loaded page, and the streams are objects of its document.
    unsafe {
        let object = call(|error| mupdf_pdf_annot_obj(ctx, annot, error))?;
        let ap = name(ctx, c"AP")?;
        // mupdf_pdf_dict_get keeps its result: Obj owns it.
        let original = Obj(
            ctx,
            call(|error| mupdf_pdf_dict_get(ctx, object, ap.1, error))?,
        );
        let flat = Obj(ctx, call(|error| mupdf_pdf_new_dict(ctx, pdf, 8, error))?);
        for (index, stream) in streams.iter().enumerate() {
            let key = name(ctx, &CString::new(format!("S{index}")).unwrap_or_default())?;
            call(|error| mupdf_pdf_dict_put(ctx, flat.1, key.1, *stream, error))?;
        }
        call(|error| mupdf_pdf_dict_put(ctx, object, ap.1, flat.1, error))?;
        let result = call(|error| mupdf_pdf_filter_annot_contents(ctx, annot, options, error));
        let restored = if original.1.is_null() {
            call(|error| mupdf_pdf_dict_delete(ctx, object, ap.1, error))
        } else {
            call(|error| mupdf_pdf_dict_put(ctx, object, ap.1, original.1, error))
        };
        result.and(restored)
    }
}

/// The image callback of the sanitize filter. An inline image gets new data from its decoded pixels.
/// Other images (XObjects) stay: clean removes their metadata in its own pass.
unsafe extern "C" fn image_callback(
    ctx: *mut fz_context,
    opaque: *mut c_void,
    _ctm: fz_matrix,
    name: *const c_char,
    image: *mut fz_image,
    _scissor: fz_rect,
) -> *mut fz_image {
    // SAFETY: MuPDF gives a valid image and the opaque pointer of with_filter, which lives during the filter.
    unsafe {
        let images = &mut *opaque.cast::<Images>();
        let inline = !name.is_null() && CStr::from_ptr(name) == c"<inline>";
        // The two branches own their result in different ways (pdf-op-filter.c): pdf_filter_Do_image drops the
        // result only when it is a different image, so an XObject image goes back without a new reference.
        // pdf_filter_BI always drops the result, so an inline image goes back with one (fz_keep_image or new).
        if !inline {
            return image;
        }
        if image.is_null() {
            return ptr::null_mut();
        }
        let mut fail = |code, cause| {
            images.failure.get_or_insert(Failure::new(code, cause));
            ptr::null_mut()
        };
        let buffer = fz_compressed_image_buffer(ctx, image);
        let kind = if buffer.is_null() {
            FZ_IMAGE_UNKNOWN as i32
        } else {
            (*buffer).params.type_
        };
        // Data without a filter has only pixels, and MuPDF read exactly their length. It stays as it is, if
        // the writer can name its color space (a device color space). Thus the second pass does not decode
        // again what the first pass wrote.
        let device = [fz_device_gray(ctx), fz_device_rgb(ctx), fz_device_cmyk(ctx)];
        if kind == FZ_IMAGE_RAW as i32
            && (*image).imagemask() == 0
            && device.contains(&(*image).colorspace)
        {
            return fz_keep_image(ctx, image);
        }
        // An image mask has no pixels to copy. It stays only if its data is not JPEG or JPEG 2000.
        // Known limit: the writer copies the compressed bytes of a mask as they are (pdf_out_BI), so the bytes
        // of a Flate, LZW, RunLength or CCITT mask stay. A new 1-bit image is not possible here: the writer
        // writes a pixmap with 8 bits for each component, and /IM needs 1 bit.
        if (*image).imagemask() != 0 {
            return if kind == FZ_IMAGE_JPEG as i32 || kind == FZ_IMAGE_JPX as i32 {
                fail(ErrorCode::UnsupportedFile, "content (JPEG image mask)")
            } else {
                fz_keep_image(ctx, image)
            };
        }
        if f64::from((*image).w) * f64::from((*image).h) > MAX_PIXELS {
            return fail(ErrorCode::FileTooLarge, "content (inline image size)");
        }
        let Ok(decoded) = call(|error| mupdf_get_pixmap_from_image(ctx, image, error)) else {
            return fail(ErrorCode::UnsupportedFile, "content (inline image data)");
        };
        let mut pixmap = Pixmap(ctx, decoded);
        if pixmap.1.is_null() {
            return fail(ErrorCode::UnsupportedFile, "content (inline image data)");
        }
        // The writer names only device color spaces. Other pixels (for example CalRGB, Lab or a separation)
        // go into an RGB pixmap: the draw device converts them as a page render does.
        if !device.contains(&(*pixmap.1).colorspace) {
            let (w, h) = ((*pixmap.1).w, (*pixmap.1).h);
            match to_rgb(ctx, image, w, h) {
                Ok(rgb) => pixmap = rgb,
                Err(_) => {
                    return fail(
                        ErrorCode::UnsupportedFile,
                        "content (inline image color space)",
                    );
                }
            }
        }
        // The writer writes 8 bits for each component of each pixel of this pixmap.
        let bytes = (*pixmap.1).w.max(0) as u64
            * (*pixmap.1).h.max(0) as u64
            * u64::from((*pixmap.1).n.max(1));
        let Some(rest) = images.budget.checked_sub(bytes) else {
            return fail(ErrorCode::FileTooLarge, "content (inline images total)");
        };
        images.budget = rest;
        match call(|error| mupdf_new_image_from_pixmap(ctx, pixmap.1, error)) {
            Ok(new) if !new.is_null() => new,
            _ => fail(ErrorCode::UnsupportedFile, "content (inline image data)"),
        }
    }
}

/// Owns a device.
struct Device(*mut fz_context, *mut fz_device);

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: fz_drop_device accepts null and does not throw.
        unsafe { fz_drop_device(self.0, self.1) };
    }
}

/// The image in an RGB pixmap of its size, on white.
unsafe fn to_rgb(
    ctx: *mut fz_context,
    image: *mut fz_image,
    w: i32,
    h: i32,
) -> Result<Pixmap, Failure> {
    // SAFETY: the image is valid during the callback. The wrappers catch MuPDF errors.
    unsafe {
        let rgb = fz_device_rgb(ctx);
        let pixmap = Pixmap(
            ctx,
            call(|error| mupdf_new_pixmap(ctx, rgb, 0, 0, w, h, false, error))?,
        );
        call(|error| mupdf_clear_pixmap_with_value(ctx, pixmap.1, 255, error))?;
        let clip = fz_irect {
            x0: 0,
            y0: 0,
            x1: w,
            y1: h,
        };
        let device = Device(
            ctx,
            call(|error| mupdf_new_draw_device(ctx, pixmap.1, clip, error))?,
        );
        let ctm = fz_matrix {
            a: w as f32,
            b: 0.0,
            c: 0.0,
            d: h as f32,
            e: 0.0,
            f: 0.0,
        };
        let colors = fz_default_color_params;
        call(|error| mupdf_fill_image(ctx, device.1, image, ctm, 1.0, colors, error))?;
        call(|error| mupdf_close_device(ctx, device.1, error))?;
        Ok(pixmap)
    }
}

/// The limit of the decoded bytes of one stream in the last check of clean.
const MAX_DECODED_BYTES: usize = 256 << 20;
/// MuPDF stops a decode as a compression bomb above 100 MB (fitz/stream-read.c, MIN_BOMB).
const MIN_BOMB: usize = 100 << 20;

/// The limits of the last check. The tests can make them smaller.
fn decode_limits() -> (usize, usize) {
    #[cfg(debug_assertions)]
    {
        let read = |name| {
            std::env::var(name)
                .ok()
                .and_then(|value| value.parse().ok())
        };
        if let (Some(decoded), Some(bomb)) =
            (read("RINGUS_DECODED_LIMIT"), read("RINGUS_BOMB_SIZE"))
        {
            return (decoded, bomb);
        }
    }
    (MAX_DECODED_BYTES, MIN_BOMB)
}

/// A stream for the last check. `prefix`: the check decodes only this number of first filters. An image
/// with filters without loss before DCTDecode or JPXDecode gives the JPEG or JPEG 2000 data. Zero gives
/// the raw bytes.
pub struct Decode {
    pub number: i32,
    pub prefix: Option<usize>,
}

/// The last check of clean: decodes these streams of the result with a memory limit, and searches the
/// decoded bytes for markers of photo metadata. A decode error stops the job: the check is not complete.
/// Known limit: any MuPDF warning during a decode stops the job, also a warning after all the data
/// (for example a wrong zlib checksum).
pub fn check_decoded(
    input: &str,
    password: Option<&str>,
    streams: &[Decode],
) -> Result<(), Failure> {
    let session = Session::open(input, password)?;
    let (ctx, pdf) = (session.ctx, session.pdf);
    let memory = &session.memory;
    let (max_decoded, bomb) = decode_limits();
    for stream in streams {
        // SAFETY: the session owns the context and the document. The wrappers catch MuPDF errors.
        let found = unsafe {
            let object = Obj(
                ctx,
                call(|error| mupdf_pdf_new_indirect(ctx, pdf, stream.number, 0, error))?,
            );
            if let Some(prefix) = stream.prefix {
                only_first_filters(ctx, pdf, object.1, prefix)?;
            }
            // The same warning two times gives one call, so the list of warnings starts again here.
            fz_flush_warnings(ctx);
            memory.warned.set(false);
            memory.refused.set(false);
            let start = memory.used.get();
            memory.peak.set(start);
            let cap = memory.limit.get();
            memory.limit.set(cap.min(start.saturating_add(max_decoded)));
            let buffer = call(|error| mupdf_pdf_read_stream(ctx, object.1, error));
            memory.limit.set(cap);
            // Too large: the limit refused memory, or MuPDF stopped a compression bomb (an error after
            // its 100 MB). A valid stream of more than 100 MB without an error passes.
            let large =
                memory.refused.get() || (buffer.is_err() && memory.peak.get() - start >= bomb);
            // A read error is a warning, and MuPDF gives the bytes before it: the check is not complete.
            let buffer = match buffer {
                _ if large => {
                    if let Ok(buffer) = buffer {
                        fz_drop_buffer(ctx, buffer);
                    }
                    return Err(Failure::new(
                        ErrorCode::FileTooLarge,
                        "metadata check (size)",
                    ));
                }
                Ok(buffer) if !buffer.is_null() && !memory.warned.get() => buffer,
                Ok(buffer) => {
                    fz_drop_buffer(ctx, buffer);
                    return Err(Failure::new(ErrorCode::UnsupportedFile, "metadata check"));
                }
                Err(_) => return Err(Failure::new(ErrorCode::UnsupportedFile, "metadata check")),
            };
            let mut data = ptr::null_mut();
            let size = fz_buffer_storage(ctx, buffer, &mut data);
            let found =
                size > 0 && crate::clean::has_marker(std::slice::from_raw_parts(data, size));
            fz_drop_buffer(ctx, buffer);
            found
        };
        if found {
            return Err(Failure::new(
                ErrorCode::UnsupportedFile,
                "metadata after clean",
            ));
        }
    }
    Ok(())
}

/// The stream keeps only its first `count` filters (in this session; the document is not saved).
unsafe fn only_first_filters(
    ctx: *mut fz_context,
    pdf: *mut pdf_document,
    object: *mut pdf_obj,
    count: usize,
) -> Result<(), Failure> {
    // SAFETY: the object is a stream of the open document. The wrappers catch MuPDF errors.
    unsafe {
        let (filter, parameters) = (name(ctx, c"Filter")?, name(ctx, c"DecodeParms")?);
        let old = Obj(
            ctx,
            call(|error| mupdf_pdf_dict_get(ctx, object, filter.1, error))?,
        );
        let new = Obj(ctx, call(|error| mupdf_pdf_new_array(ctx, pdf, 4, error))?);
        for index in 0..count as i32 {
            let item = Obj(
                ctx,
                call(|error| mupdf_pdf_array_get(ctx, old.1, index, error))?,
            );
            call(|error| mupdf_pdf_array_push(ctx, new.1, item.1, error))?;
        }
        call(|error| mupdf_pdf_dict_put(ctx, object, filter.1, new.1, error))?;
        // The parameters of the first filters stay (a predictor of Flate needs them). The parameters of
        // the image filter go.
        let old = Obj(
            ctx,
            call(|error| mupdf_pdf_dict_get(ctx, object, parameters.1, error))?,
        );
        if !old.1.is_null() && call(|error| mupdf_pdf_is_array(ctx, old.1, error))? {
            let new = Obj(ctx, call(|error| mupdf_pdf_new_array(ctx, pdf, 4, error))?);
            for index in 0..count as i32 {
                let item = Obj(
                    ctx,
                    call(|error| mupdf_pdf_array_get(ctx, old.1, index, error))?,
                );
                let item = if item.1.is_null() {
                    Obj(ctx, mupdf_pdf_new_null())
                } else {
                    item
                };
                call(|error| mupdf_pdf_array_push(ctx, new.1, item.1, error))?;
            }
            call(|error| mupdf_pdf_dict_put(ctx, object, parameters.1, new.1, error))?;
        } else if !old.1.is_null() {
            call(|error| mupdf_pdf_dict_delete(ctx, object, parameters.1, error))?;
        }
        Ok(())
    }
}

/// The last check decodes only the filters without loss in front of DCTDecode, and finds EXIF in the JPEG.
/// ASCIIHex hides the marker in the raw bytes.
#[test]
fn the_check_reads_the_jpeg_data_of_an_image() {
    let jpeg = b"\xFF\xD8\xFF\xE1\x00\x0AExif\x00\x00\x00\x00\xFF\xD9";
    let mut hex: String = jpeg.iter().map(|byte| format!("{byte:02X}")).collect();
    hex.push('>');
    let hex = hex.into_bytes();
    let mut pdf = b"%PDF-1.7\n1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj\n2 0 obj <</Type/Pages/Kids[]/Count 0>> endobj\n".to_vec();
    pdf.extend(
        format!("5 0 obj <</Type/XObject/Subtype/Image/Width 1/Height 1/ColorSpace/DeviceGray/BitsPerComponent 8/Filter[/ASCIIHexDecode/DCTDecode]/Length {}>> stream\n", hex.len())
            .bytes(),
    );
    pdf.extend(&hex);
    pdf.extend(b"\nendstream endobj\ntrailer <</Root 1 0 R>>\n");
    let path = std::env::temp_dir().join(format!("ringus-check-{}.pdf", std::process::id()));
    std::fs::write(&path, pdf).unwrap();
    let path_text = path.to_str().unwrap();
    let document = mupdf::pdf::PdfDocument::open(path_text).unwrap();
    let decode = crate::clean::streams_to_check(&document).unwrap();
    let decode_list: Vec<_> = decode
        .iter()
        .map(|item| (item.number, item.prefix))
        .collect();
    assert_eq!(decode_list, [(5, Some(1)), (5, Some(0))]);
    let result = check_decoded(path_text, None, &decode);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(
        result.map_err(|failure| failure.cause),
        Err("metadata after clean".to_owned())
    );
}
