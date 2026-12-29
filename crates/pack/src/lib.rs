//! Archives: what is in them, getting it out and putting something in.
//!
//! ZIP (`zip`) and 7z (`seven`) are done here, on all cores. Disk images of a Mac (`image`) are too, because nobody else on Windows
//! opens them. For the rest there is the library Windows itself uses for them (`library`): RAR, CAB, ISO, TAR in all its wrappings.
mod apfs;
mod hfs;
mod image;
mod library;
pub mod names;
mod out;
mod rar;
mod seven;
mod zip;

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

use out::Out;
pub use out::{free, unused};

/// One file or folder in an archive.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// With `/` between the folders, as it is written down there. Only `out` turns it into a place on this computer.
    pub path: String,
    pub size: u64,
    /// Seconds since 1970, in UTC.
    pub time: Option<i64>,
    pub folder: bool,
    /// Needs a password.
    pub locked: bool,
    /// Points somewhere else instead of having anything in it. Such ones are left out.
    pub link: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Zip,
    Seven,
    Rar,
    /// A disk of a Mac.
    Image,
    /// By its name in the library of Windows.
    Other(&'static str),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Contents {
    pub kind: Kind,
    pub entries: Vec<Entry>,
}

/// What can go wrong. The words for it are up to whoever shows it.
#[derive(Debug)]
pub enum Wrong {
    /// It needs a password, or another one than was given.
    Password {
        given: bool,
    },
    /// Not an archive, or none that is known here.
    Unknown,
    /// Locked in a way nothing here can open.
    Locked,
    /// It is in several parts, and this one is not there.
    Missing(usize),
    Damaged(String),
    /// So many bytes are needed, so many are free.
    NoRoom(u64, u64),
    Stopped,
    Io(std::io::Error),
}
impl From<std::io::Error> for Wrong {
    fn from(e: std::io::Error) -> Self {
        match e.raw_os_error() {
            // ERROR_HANDLE_DISK_FULL, ERROR_DISK_FULL
            Some(39 | 112) => Wrong::NoRoom(0, 0),
            _ => Wrong::Io(e),
        }
    }
}
impl std::fmt::Display for Wrong {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
pub type Result<T> = std::result::Result<T, Wrong>;
fn damaged<T>(why: impl Into<String>) -> Result<T> {
    Err(Wrong::Damaged(why.into()))
}

/// How far something is, and the wish to stop it. Shared between those who work and whoever watches.
#[derive(Clone, Debug, Default)]
pub struct Job {
    pub done: Arc<AtomicU64>,
    pub total: Arc<AtomicU64>,
    pub stop: Arc<AtomicBool>,
}
impl Job {
    pub fn part(&self) -> f32 {
        let total = self.total.load(Relaxed);
        if total == 0 {
            0.0
        } else {
            (self.done.load(Relaxed) as f64 / total as f64).min(1.0) as f32
        }
    }
    fn add(&self, n: u64) -> Result<()> {
        self.done.fetch_add(n, Relaxed);
        self.go()
    }
    fn go(&self) -> Result<()> {
        if self.stop.load(Relaxed) {
            Err(Wrong::Stopped)
        } else {
            Ok(())
        }
    }
}

/// What came of getting things out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unpacked {
    /// The folder or the only file.
    pub at: PathBuf,
    pub files: u64,
    /// Links and the like, which are left out.
    pub skipped: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Opens everywhere.
    Zip,
    /// The smallest.
    Seven,
}
impl Format {
    pub fn ending(self) -> &'static str {
        match self {
            Format::Zip => "zip",
            Format::Seven => "7z",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effort {
    Fast,
    Usual,
    Small,
}

fn workers() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 32)
}

enum Reader {
    Zip,
    Seven,
    Rar,
    Image,
    Library,
}
fn reader(at: &Path) -> Result<Reader> {
    let mut f = std::fs::File::open(at)?;
    let mut b = [0u8; 8];
    let n = f.read(&mut b)?;
    if b[..n].starts_with(b"7z\xbc\xaf\x27\x1c") {
        return Ok(Reader::Seven);
    }
    if b[..n].starts_with(b"Rar!\x1a\x07") {
        return Ok(Reader::Rar);
    }
    f.seek(SeekFrom::Start(0))?;
    // A program that unpacks itself has the archive at its end.
    if b.starts_with(b"PK") || b.starts_with(b"MZ") && zip::is_one(&f) {
        return Ok(Reader::Zip);
    }
    if b.starts_with(b"MZ") && rar::is_one(at) {
        return Ok(Reader::Rar);
    }
    // A disc for both kinds of computers is better read as one for ours.
    if !at.extension().is_some_and(|e| e.eq_ignore_ascii_case("iso")) && image::is_one(at) {
        return Ok(Reader::Image);
    }
    Ok(Reader::Library)
}

/// Files come from anywhere, and are read by many hands. One that trips somebody up counts as damaged and takes nothing else with it.
fn safely<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|why| {
        let text = why.downcast_ref::<String>().map(String::as_str).or(why.downcast_ref::<&str>().copied());
        Err(Wrong::Damaged(text.unwrap_or("it could not be read").into()))
    })
}

/// What is in an archive.
pub fn look(at: &Path, password: Option<&str>) -> Result<Contents> {
    safely(|| look_in(at, password))
}
fn look_in(at: &Path, password: Option<&str>) -> Result<Contents> {
    match reader(at)? {
        Reader::Zip => zip::look(at).or_else(|e| if matches!(e, Wrong::Io(_)) { Err(e) } else { library::look(at, password) }),
        Reader::Seven => seven::look(at, password),
        Reader::Rar => rar::look(at, password),
        Reader::Image => image::look(at),
        Reader::Library => library::look(at, password),
    }
}

/// Which entries are wanted, by their place in `Contents`. `None` is all of them.
pub type Wanted<'a> = Option<&'a [usize]>;

/// Get everything out, or only what is wanted, into a folder. Nothing that is there is written over: what comes out gets a name of its own.
/// If it does not work out, nothing is left behind.
pub fn unpack(at: &Path, password: Option<&str>, wanted: Wanted, to: &Path, job: &Job) -> Result<Unpacked> {
    safely(|| unpack_to(at, password, wanted, to, job))
}
fn unpack_to(at: &Path, password: Option<&str>, wanted: Wanted, to: &Path, job: &Job) -> Result<Unpacked> {
    let c = look_in(at, password)?;
    let is_wanted = |i: usize| wanted.is_none_or(|w| w.contains(&i));
    let need: u64 = c.entries.iter().enumerate().filter(|(i, _)| is_wanted(*i)).map(|(_, e)| e.size).fold(0, u64::saturating_add);
    let free = out::free(to);
    if free.is_some_and(|f| need > f) {
        return Err(Wrong::NoRoom(need, free.unwrap_or(0)));
    }
    if password.is_none() && c.entries.iter().enumerate().any(|(i, e)| e.locked && is_wanted(i)) {
        return Err(Wrong::Password { given: false });
    }
    let out = Arc::new(Out::new(to, at)?);
    let all: Vec<bool> = (0..c.entries.len()).map(is_wanted).collect();
    match c.kind {
        Kind::Zip => zip::unpack(at, password, &all, &out, job)?,
        Kind::Seven => seven::unpack(at, password, &c.entries, &all, &out, job)?,
        Kind::Rar => rar::unpack(at, password, &c.entries, &all, &out, job)?,
        Kind::Image => image::unpack(at, &all, &out, job)?,
        Kind::Other(_) => library::unpack(at, password, &c.entries.iter().zip(all).collect::<Vec<_>>(), &out, job)?,
    }
    job.go()?;
    out.settle(&names::stem(at))
}

/// Put files and folders into a new archive. Its name has to be free.
pub fn pack(what: &[PathBuf], to: &Path, format: Format, effort: Effort, password: Option<&str>, job: &Job) -> Result<()> {
    let list = out::gather(what)?;
    job.total.store(list.iter().map(|s| s.size).sum(), Relaxed);
    let part = to.with_extension(format!("{}.part", format.ending()));
    let done = safely(|| match (format, password) {
        (Format::Zip, None) => zip::pack(&list, &part, effort, job),
        (Format::Zip, Some(p)) => library::pack_zip(&list, &part, effort, p, job),
        (Format::Seven, p) => seven::pack(&list, &part, effort, p, job),
    });
    let done = done.and_then(|_| job.go()).and_then(|_| if to.exists() { Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists).into()) } else { Ok(std::fs::rename(&part, to)?) });
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

#[cfg(test)]
mod tests;
