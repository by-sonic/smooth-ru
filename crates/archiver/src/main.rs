//! Reads and makes archives. The shell starts it for one thing at a time, asks for it over `stdin` and hears about it over `stdout`, see
//! `smooth_pack::wire`. Whatever a broken file does in here, it does not do to the bar.
//!
//! ZIP (`zip`) and 7z (`seven`) are done here, on all cores. Disk images of a Mac (`image`) are too, because nobody else on Windows
//! opens them. For the rest there is the library Windows itself uses for them (`library`): RAR, CAB, ISO, TAR in all its wrappings.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod apfs;
mod hfs;
mod image;
mod library;
mod out;
mod rar;
mod seven;
mod zip;

use smooth_pack::wire::{Ask, Tell, SOME, WHAT};
pub(crate) use smooth_pack::{names, part, room, unused, Contents, Effort, Entry, Format, Job, Kind, Result, Unpacked, Wrong};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX};

use out::Out;

/// Those who read broken files may have to go deeper than usual before they notice.
const DEEP: usize = 16 << 20;

fn main() {
    // The shell says what went wrong. Without this Windows would first write a long report about it.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX) };
    let mut line = String::new();
    let asked = std::io::stdin().read_line(&mut line).ok().and_then(|_| serde_json::from_str::<Ask>(&line).ok());
    let Some(ask) = asked else {
        println!("Smooth RU {}: the archiver. It is started by Smooth RU when an archive is opened.", env!("CARGO_PKG_VERSION"));
        std::process::exit(WHAT)
    };
    let job = Job::default();
    listen(&job, matches!(ask, Ask::Look { .. }));
    report(&job);
    let work = std::thread::Builder::new().stack_size(DEEP).spawn(move || tell(&answer(ask, &job)));
    let _ = work.map(|w| w.join());
    std::process::exit(0)
}
/// Its end of the line closes when nobody waits for us any more. `at_once`: there is nothing to clean up.
fn listen(job: &Job, at_once: bool) {
    let job = job.clone();
    std::thread::spawn(move || {
        while std::io::stdin().read(&mut [0; 64]).is_ok_and(|n| n > 0) {}
        if at_once {
            std::process::exit(0);
        }
        job.stop.store(true, Relaxed);
    });
}
fn report(job: &Job) {
    let job = job.clone();
    std::thread::spawn(move || {
        let mut told = (0, 0);
        loop {
            std::thread::sleep(Duration::from_millis(100));
            let now = (job.done.load(Relaxed), job.total.load(Relaxed));
            if now != told {
                told = now;
                tell(&Tell::Step(now.0, now.1));
            }
        }
    });
}
fn tell(t: &Tell) {
    let Ok(line) = serde_json::to_string(t) else { return };
    let mut o = std::io::stdout().lock();
    // If nobody listens, `listen` hears of it.
    let _ = o.write_all((line + "\n").as_bytes()).and_then(|_| o.flush());
}
fn answer(ask: Ask, job: &Job) -> Tell {
    let last = match ask {
        Ask::Look { at, password } => look(Path::new(&at), password.as_deref()).map(|c| {
            let mut all = c.entries.into_iter();
            loop {
                let some: Vec<Entry> = all.by_ref().take(SOME).collect();
                if some.is_empty() {
                    break Tell::Looked(c.kind);
                }
                tell(&Tell::Entries(some));
            }
        }),
        Ask::Unpack { at, password, wanted, to } => unpack(Path::new(&at), password.as_deref(), wanted.as_deref(), Path::new(&to), job).map(Tell::Unpacked),
        Ask::Pack { what, to, format, effort, password } => {
            let what: Vec<PathBuf> = what.into_iter().map(PathBuf::from).collect();
            pack(&what, Path::new(&to), format, effort, password.as_deref(), job).map(|_| Tell::Packed)
        }
    };
    last.unwrap_or_else(Tell::Wrong)
}

fn damaged<T>(why: impl Into<String>) -> Result<T> {
    Err(Wrong::Damaged(why.into()))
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
fn look(at: &Path, password: Option<&str>) -> Result<Contents> {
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
type Wanted<'a> = Option<&'a [usize]>;

/// Get everything out, or only what is wanted, into a folder. Nothing that is there is written over: what comes out gets a name of its own.
/// If it does not work out, nothing is left behind.
fn unpack(at: &Path, password: Option<&str>, wanted: Wanted, to: &Path, job: &Job) -> Result<Unpacked> {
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

/// ERROR_ALREADY_EXISTS: a number of Windows has words in every language.
const THERE: i32 = 183;
/// Put files and folders into a new archive. Its name has to be free.
fn pack(what: &[PathBuf], to: &Path, format: Format, effort: Effort, password: Option<&str>, job: &Job) -> Result<()> {
    let list = out::gather(what)?;
    job.total.store(list.iter().map(|s| s.size).sum(), Relaxed);
    let part = part(to, format);
    let done = safely(|| match (format, password) {
        (Format::Zip, None) => zip::pack(&list, &part, effort, job),
        (Format::Zip, Some(p)) => library::pack_zip(&list, &part, effort, p, job),
        (Format::Seven, p) => seven::pack(&list, &part, effort, p, job),
    });
    let done = done.and_then(|_| job.go()).and_then(|_| if to.exists() { Err(std::io::Error::from_raw_os_error(THERE).into()) } else { Ok(std::fs::rename(&part, to)?) });
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

#[cfg(test)]
mod tests;
