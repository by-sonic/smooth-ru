//! The library Windows itself opens archives with: libarchive, as `archiveint.dll`. Explorer and `tar.exe` use it, so it is always there
//! and kept up to date, and it costs us nothing. It takes one file after the other, on one core.
use crate::out::{with_writers, Out, Source, CHUNK};
use crate::{damaged, names, Contents, Effort, Entry, Job, Kind, Result, Wrong};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, OnceLock};
use windows::core::{s, w, HSTRING, PCSTR};
use windows::Win32::Globalization::{WideCharToMultiByte, WC_NO_BEST_FIT_CHARS};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

type A = *mut c_void;
type E = *mut c_void;

macro_rules! library {
    ($($name:ident: fn($($t:ty),*) -> $r:ty;)*) => {
        #[allow(non_snake_case)]
        struct Library { $($name: unsafe extern "C" fn($($t),*) -> $r,)* }
        impl Library {
            fn load() -> Option<Library> {
                unsafe {
                    let m = LoadLibraryExW(w!("archiveint.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
                    Some(Library { $($name: std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn($($t),*) -> $r>(GetProcAddress(m, PCSTR(concat!("archive_", stringify!($name), "\0").as_ptr()))?),)* })
                }
            }
        }
    };
}
library! {
    read_new: fn() -> A;
    read_free: fn(A) -> c_int;
    read_support_format_all: fn(A) -> c_int;
    read_support_format_raw: fn(A) -> c_int;
    read_support_filter_all: fn(A) -> c_int;
    read_set_options: fn(A, *const c_char) -> c_int;
    read_add_passphrase: fn(A, *const c_char) -> c_int;
    read_open_filenames_w: fn(A, *const *const u16, usize) -> c_int;
    read_open_memory: fn(A, *const c_void, usize) -> c_int;
    read_next_header: fn(A, *mut E) -> c_int;
    read_data: fn(A, *mut c_void, usize) -> isize;
    read_has_encrypted_entries: fn(A) -> c_int;
    filter_bytes: fn(A, c_int) -> i64;
    filter_count: fn(A) -> c_int;
    format: fn(A) -> c_int;
    error_string: fn(A) -> *const c_char;
    entry_pathname_w: fn(E) -> *const u16;
    entry_hardlink_w: fn(E) -> *const u16;
    entry_filetype: fn(E) -> u16;
    entry_mtime: fn(E) -> i64;
    entry_mtime_is_set: fn(E) -> c_int;
    entry_size: fn(E) -> i64;
    entry_size_is_set: fn(E) -> c_int;
    entry_is_encrypted: fn(E) -> c_int;
    entry_new: fn() -> E;
    entry_free: fn(E) -> ();
    entry_clear: fn(E) -> E;
    entry_copy_pathname_w: fn(E, *const u16) -> ();
    entry_set_size: fn(E, i64) -> ();
    entry_set_filetype: fn(E, u32) -> ();
    entry_set_perm: fn(E, u16) -> ();
    entry_set_mtime: fn(E, i64, i32) -> ();
    write_new: fn() -> A;
    write_free: fn(A) -> c_int;
    write_close: fn(A) -> c_int;
    write_set_format_zip: fn(A) -> c_int;
    write_set_options: fn(A, *const c_char) -> c_int;
    write_set_passphrase: fn(A, *const c_char) -> c_int;
    write_open_filename_w: fn(A, *const u16) -> c_int;
    write_header: fn(A, E) -> c_int;
    write_data: fn(A, *const c_void, usize) -> isize;
}
const EOF: c_int = 1;
/// Something is odd, but it goes on.
const WARN: c_int = -20;
const FOLDER: u16 = 0o040000;
const FILE: u16 = 0o100000;
/// No archive at all, only something that is packed.
const RAW: c_int = 0x90000;

fn library() -> Result<&'static Library> {
    static L: OnceLock<Option<Library>> = OnceLock::new();
    L.get_or_init(Library::load).as_ref().ok_or(Wrong::Unknown)
}

/// Every byte has a sign of its own on this page. So a name in an alphabet nobody knows can be asked for as if it was in this one, and
/// taken back to what it was.
const PAGE: u32 = 437;
/// What somebody else may have taken them for before us, when the archive was made.
const WEST: u32 = 1252;
fn bytes(s: &[u16], page: u32) -> Option<Vec<u8>> {
    let mut b = vec![0u8; s.len() + 1];
    let mut lost = false.into();
    let n = unsafe { WideCharToMultiByte(page, WC_NO_BEST_FIT_CHARS, s, Some(&mut b), PCSTR::null(), Some(&mut lost)) };
    b.truncate(n.max(0) as usize);
    (!lost.as_bool() && b.len() == s.len()).then_some(b)
}
/// How to read the names of an archive: as they are given, or by way of the page they were taken for.
enum Names {
    Given,
    Through(u32, u32),
}
impl Names {
    fn of(all: &[Vec<u16>]) -> Names {
        let odd: Vec<&Vec<u16>> = all.iter().filter(|n| n.iter().any(|c| *c > 127)).collect();
        // What does not fit on that page has not come from it.
        let back = |page| odd.iter().map(|n| bytes(n, page)).collect::<Option<Vec<_>>>();
        if odd.is_empty() {
            return Names::Given;
        }
        if let Some(b) = back(PAGE) {
            return Names::Through(PAGE, names::page(b.iter().map(|b| b.as_slice())));
        }
        let text = |v: Vec<String>| v.join("/");
        if let Some(b) = back(WEST) {
            let page = names::page(b.iter().map(|b| b.as_slice()));
            if names::better(&text(b.iter().map(|b| names::read(b, page)).collect()), &text(odd.iter().map(|n| String::from_utf16_lossy(n)).collect())) {
                return Names::Through(WEST, page);
            }
        }
        Names::Given
    }
    fn read(&self, s: &[u16]) -> String {
        match self {
            Names::Through(from, to) => bytes(s, *from).map(|b| names::read(&b, *to)),
            Names::Given => None,
        }
        .unwrap_or_else(|| String::from_utf16_lossy(s))
    }
}
unsafe fn wide(p: *const u16) -> Option<Vec<u16>> {
    if p.is_null() {
        return None;
    }
    let n = (0..32_768).take_while(|&i| unsafe { *p.add(i) } != 0).count();
    Some(unsafe { std::slice::from_raw_parts(p, n) }.to_vec())
}

struct Open {
    l: &'static Library,
    a: A,
    given: bool,
    /// The last one that was read.
    e: E,
}
impl Drop for Open {
    fn drop(&mut self) {
        unsafe { (self.l.read_free)(self.a) };
    }
}
impl Open {
    fn new(at: &Path, password: Option<&str>) -> Result<Open> {
        let l = library()?;
        let path = HSTRING::from(at);
        let list = [path.as_ptr(), std::ptr::null()];
        unsafe {
            let o = Open { l, a: (l.read_new)(), given: password.is_some(), e: std::ptr::null_mut() };
            (l.read_support_filter_all)(o.a);
            (l.read_support_format_all)(o.a);
            (l.read_support_format_raw)(o.a);
            (l.read_set_options)(o.a, s!("hdrcharset=CP437").0 as _);
            if let Some(p) = password.and_then(|p| CString::new(p).ok()) {
                (l.read_add_passphrase)(o.a, p.as_ptr());
            }
            if (l.read_open_filenames_w)(o.a, list.as_ptr(), CHUNK) < WARN {
                // It may be somebody else's, or not there at all.
                std::fs::File::open(at)?;
                return Err(o.wrong());
            }
            Ok(o)
        }
    }
    fn wrong(&self) -> Wrong {
        let s = unsafe {
            let p = (self.l.error_string)(self.a);
            if p.is_null() {
                String::new()
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        };
        let low = s.to_lowercase();
        match () {
            _ if low.contains("unrecognized archive") => Wrong::Unknown,
            _ if low.contains("passphrase") => Wrong::Password { given: self.given },
            _ if low.contains("encrypt") => Wrong::Locked,
            _ => Wrong::Damaged(s),
        }
    }
    /// What comes next, and its name as it is given.
    fn next(&mut self, at: &Path) -> Result<Option<(Entry, Vec<u16>)>> {
        let l = self.l;
        unsafe {
            match (l.read_next_header)(self.a, &mut self.e) {
                EOF => return Ok(None),
                r if r < WARN => return Err(self.wrong()),
                _ => {}
            }
            if (l.format)(self.a) & 0xff0000 == RAW {
                // Everything is raw data, if one does not look closely.
                if (l.filter_count)(self.a) < 2 {
                    return Err(Wrong::Unknown);
                }
                // What it is packed in is all there is: `text.txt.gz`.
                let name = names::stem(at);
                return Ok(Some((Entry { path: name.clone(), ..Default::default() }, name.encode_utf16().collect())));
            }
            let kind = (l.entry_filetype)(self.e) & 0o170000;
            let name = wide((l.entry_pathname_w)(self.e)).unwrap_or_default();
            let folder = kind == FOLDER || name.ends_with(&[b'/' as u16]);
            let e = Entry {
                path: String::new(),
                size: if folder || (l.entry_size_is_set)(self.e) == 0 { 0 } else { (l.entry_size)(self.e).max(0) as u64 },
                time: ((l.entry_mtime_is_set)(self.e) != 0).then(|| (l.entry_mtime)(self.e)),
                folder,
                locked: (l.entry_is_encrypted)(self.e) > 0,
                link: !folder && (kind != FILE && kind != 0 || !(l.entry_hardlink_w)(self.e).is_null()),
            };
            Ok(Some((e, name)))
        }
    }
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        let n = unsafe { (self.l.read_data)(self.a, b.as_mut_ptr() as _, b.len()) };
        usize::try_from(n).map_err(|_| self.wrong())
    }
    /// How much of the file has been read: the only thing known about how far it is.
    fn eaten(&self) -> u64 {
        unsafe { (self.l.filter_bytes)(self.a, -1) }.max(0) as u64
    }
    fn called(&self) -> &'static str {
        match unsafe { (self.l.format)(self.a) } & 0xff0000 {
            0x10000 => "CPIO",
            0x30000 => "TAR",
            0x40000 => "ISO",
            0x50000 => "ZIP",
            0x70000 => "AR",
            0xb0000 => "LHA",
            0xc0000 => "CAB",
            0xe0000 => "7z",
            0xa0000 => "XAR",
            _ => "",
        }
    }
}

pub fn look(at: &Path, password: Option<&str>) -> Result<Contents> {
    let mut o = Open::new(at, password)?;
    let (mut entries, mut names) = (vec![], vec![]);
    while let Some((e, name)) = o.next(at)? {
        entries.push(e);
        names.push(name);
    }
    if entries.is_empty() && unsafe { (o.l.read_has_encrypted_entries)(o.a) } > 0 {
        return Err(Wrong::Locked);
    }
    if entries.is_empty() {
        return Err(Wrong::Unknown);
    }
    let how = Names::of(&names);
    for (e, n) in entries.iter_mut().zip(&names) {
        let path = names::tidy(&how.read(n));
        let path = path.strip_prefix("./").unwrap_or(&path);
        // The folder everything is in keeps an empty name.
        e.path = if path == "." { String::new() } else { path.into() };
    }
    Ok(Contents { kind: Kind::Other(o.called().into()), entries })
}

/// `all` is what `look` has found, in the same order, and whether it is wanted.
pub fn unpack(at: &Path, password: Option<&str>, all: &[(&Entry, bool)], out: &Arc<Out>, job: &Job) -> Result<()> {
    let mut o = Open::new(at, password)?;
    job.done.store(0, Relaxed);
    job.total.store(at.metadata()?.len(), Relaxed);
    with_writers(out, job, |to| {
        let mut all = all.iter();
        while o.next(at)?.is_some() {
            job.go()?;
            // More than there were before: somebody has changed the file.
            let Some((e, wanted)) = all.next() else { return damaged("it has changed") };
            if e.path.is_empty() || !wanted {
                continue;
            }
            if e.folder {
                out.folder(&e.path)?;
            } else if e.link {
                out.skipped.fetch_add(1, Relaxed);
            } else {
                to.file(&e.path, e.time, false, |b| {
                    let n = o.read(b)?;
                    job.done.store(o.eaten(), Relaxed);
                    Ok(n)
                })?;
            }
        }
        Ok(())
    })
}

/// A ZIP with a password, in the way WinZip came up with and everybody else understands. Slower than ours, on one core.
pub fn pack_zip(list: &[Source], to: &Path, effort: Effort, password: &str, job: &Job) -> Result<()> {
    let l = library()?;
    struct Free(&'static Library, A, E);
    impl Drop for Free {
        fn drop(&mut self) {
            unsafe {
                (self.0.entry_free)(self.2);
                (self.0.write_free)(self.1);
            }
        }
    }
    unsafe {
        let f = Free(l, (l.write_new)(), (l.entry_new)());
        let (a, e) = (f.1, f.2);
        let fine = |r: c_int| {
            if r >= WARN {
                return Ok(());
            }
            let p = (l.error_string)(a);
            damaged(if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() })
        };
        fine((l.write_set_format_zip)(a))?;
        let level = match effort {
            Effort::Fast => 1,
            Effort::Usual => 6,
            Effort::Small => 9,
        };
        let options = CString::new(format!("zip:encryption=aes256,zip:compression-level={level},hdrcharset=UTF-8")).unwrap();
        fine((l.write_set_options)(a, options.as_ptr()))?;
        let Ok(p) = CString::new(password) else { return Err(Wrong::Password { given: true }) };
        fine((l.write_set_passphrase)(a, p.as_ptr()))?;
        fine((l.write_open_filename_w)(a, HSTRING::from(to).as_ptr()))?;
        let mut b = vec![0; CHUNK];
        for s in list {
            job.go()?;
            (l.entry_clear)(e);
            (l.entry_copy_pathname_w)(e, HSTRING::from(s.name.clone() + if s.folder { "/" } else { "" }).as_ptr());
            (l.entry_set_filetype)(e, if s.folder { FOLDER } else { FILE } as u32);
            (l.entry_set_perm)(e, if s.folder { 0o755 } else { 0o644 });
            (l.entry_set_size)(e, s.size as i64);
            if let Some(t) = s.time {
                (l.entry_set_mtime)(e, t, 0);
            }
            fine((l.write_header)(a, e))?;
            if s.folder {
                continue;
            }
            // As long as it was said to be: the header is written already.
            let mut from = std::fs::File::open(&s.from)?.take(s.size);
            let mut left = s.size;
            while left > 0 {
                let n = from.read(&mut b)?;
                if n == 0 {
                    return damaged(s.name.clone());
                }
                if (l.write_data)(a, b.as_ptr() as _, n) < 0 {
                    fine(WARN - 1)?;
                }
                left -= n as u64;
                job.add(n as u64)?;
            }
        }
        fine((l.write_close)(a))
    }
}

/// What is packed in something small, all at once: pieces of disk images are.
pub fn plain(packed: &[u8], most: usize) -> Result<Vec<u8>> {
    let l = library()?;
    unsafe {
        let mut o = Open { l, a: (l.read_new)(), given: false, e: std::ptr::null_mut() };
        (l.read_support_filter_all)(o.a);
        (l.read_support_format_raw)(o.a);
        if (l.read_open_memory)(o.a, packed.as_ptr() as _, packed.len()) < WARN || (l.read_next_header)(o.a, &mut o.e) < WARN {
            return Err(o.wrong());
        }
        let (mut out, mut n) = (vec![0; most], 0);
        while n < most {
            match o.read(&mut out[n..])? {
                0 => break,
                k => n += k,
            }
        }
        out.truncate(n);
        Ok(out)
    }
}
