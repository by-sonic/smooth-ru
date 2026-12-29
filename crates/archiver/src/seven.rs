//! 7z. Reading and writing LZMA on all cores, with or without a password.
use crate::out::{with_writers, Out, Source};
use crate::{workers, Contents, Effort, Entry, Job, Kind, Result, Wrong};
use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{Archive, ArchiveEntry, ArchiveReader, ArchiveWriter, Error, NtTime, Password, SourceReader};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn secret(p: Option<&str>) -> Password {
    p.map_or_else(Password::empty, Password::from)
}
fn wrong(e: Error, given: bool) -> Wrong {
    match e {
        Error::PasswordRequired => Wrong::Password { given },
        Error::MaybeBadPassword(_) => Wrong::Password { given },
        Error::Io(e, _) | Error::FileOpen(e, _) if e.raw_os_error().is_some() => e.into(),
        e => Wrong::Damaged(e.to_string()),
    }
}
/// Whether anything in it is packed in a way we leave to the library of Windows: bzip2, Deflate, Zstandard and the like, or PPMd.
/// Told before anything is written, because one archive can have several.
fn rare_inside(a: &Archive) -> bool {
    a.blocks.iter().flat_map(|b| &b.coders).any(|c| matches!(c.encoder_method_id(), [4, ..] | [3, 4, 1]))
}
fn rare(e: &Error) -> bool {
    matches!(e, Error::UnsupportedCompressionMethod(_) | Error::Unsupported(_) | Error::ExternalUnsupported)
}
fn seconds(t: NtTime) -> Option<i64> {
    crate::out::since_1970(SystemTime::from(t))
}

pub fn look(at: &Path, password: Option<&str>) -> Result<Contents> {
    let a = match Archive::open_with_password(at, &secret(password)) {
        Err(e) if rare(&e) => return crate::library::look(at, password),
        r => r.map_err(|e| wrong(e, password.is_some()))?,
    };
    let entries = a.files.iter().enumerate().map(|(i, f)| Entry {
        path: crate::names::tidy(&f.name),
        size: f.size,
        time: f.has_last_modified_date.then(|| seconds(f.last_modified_date)).flatten(),
        folder: f.is_directory,
        locked: f.has_stream && a.is_file_encrypted(i),
        // Made on Unix: the upper half has the kind of the file.
        link: f.has_windows_attributes && f.windows_attributes & 0x8000 != 0 && f.windows_attributes >> 16 & 0o170000 == 0o120000 || f.windows_attributes & 0x400 != 0,
    });
    Ok(Contents { kind: Kind::Seven, entries: entries.collect() })
}

/// What stops the library in the middle: it only knows its own errors.
fn carry(w: Wrong) -> Error {
    Error::Io(std::io::Error::other(Held(std::sync::Mutex::new(Some(w)))), "".into())
}
#[derive(Debug)]
struct Held(std::sync::Mutex<Option<Wrong>>);
impl std::fmt::Display for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "held")
    }
}
impl std::error::Error for Held {}
fn back(e: Error, given: bool) -> Wrong {
    if let Error::Io(e, _) | Error::MaybeBadPassword(e) = &e {
        if let Some(w) = e.get_ref().and_then(|e| e.downcast_ref::<Held>()).and_then(|h| h.0.lock().unwrap().take()) {
            return w;
        }
    }
    wrong(e, given)
}

pub fn unpack(at: &Path, password: Option<&str>, entries: &[Entry], wanted: &[bool], out: &Arc<Out>, job: &Job) -> Result<()> {
    let a = Archive::open_with_password(at, &secret(password)).map_err(|e| wrong(e, password.is_some()))?;
    if rare_inside(&a) {
        return crate::library::unpack(at, password, &entries.iter().zip(wanted.iter().copied()).collect::<Vec<_>>(), out, job);
    }
    // They come in the order of their blocks, and the empty ones last; so each has to say which one it is.
    let mut turn: Vec<usize> = vec![];
    for b in 0..a.blocks.len() {
        turn.extend((0..a.files.len()).filter(|&i| a.stream_map.file_block_index[i] == Some(b)));
    }
    turn.extend((0..a.files.len()).filter(|&i| a.stream_map.file_block_index[i].is_none()));
    job.total.store(entries.iter().zip(wanted).filter(|w| *w.1).map(|w| w.0.size).sum(), Relaxed);
    let locked = entries.iter().any(|e| e.locked);
    let last = turn.iter().rposition(|&i| wanted[i]).unwrap_or(0);
    let mut r = ArchiveReader::from_archive(a, File::open(at)?, secret(password));
    r.set_thread_count(workers() as u32);
    let mut n = 0;
    let done = with_writers(out, job, |to| {
        let r = r.for_each_entries(|_, data| {
            let i = turn[n];
            n += 1;
            let mut take = || -> Result<()> {
                job.go()?;
                let e = &entries[i];
                match () {
                    _ if !wanted[i] => Ok(()),
                    _ if e.folder => out.folder(&e.path),
                    _ if e.link => {
                        out.skipped.fetch_add(1, Relaxed);
                        Ok(())
                    }
                    _ => {
                        let mut odd = None;
                        let r = to.file(&e.path, e.time, true, |b| {
                            data.read(b).map_err(|x| {
                                odd = Some(());
                                Wrong::Io(x)
                            })
                        });
                        // With a wrong password there is only nonsense in it.
                        match r {
                            Err(Wrong::Io(x)) if odd.is_some() && x.raw_os_error().is_none() => {
                                Err(if locked { Wrong::Password { given: password.is_some() } } else { Wrong::Damaged(e.path.clone()) })
                            }
                            r => r,
                        }
                    }
                }
            };
            take().map_err(carry)?;
            Ok(n <= last)
        });
        r.map_err(|e| back(e, password.is_some()))
    });
    match done {
        // The check at the end of a file is all that tells a wrong password from a broken file.
        Err(Wrong::Damaged(_)) if locked => Err(Wrong::Password { given: true }),
        r => r,
    }
}

/// Opened only when its turn comes: there may be more files than can be open at once.
enum Lazy {
    Waits(PathBuf),
    Open(PathBuf, File),
    Over,
}
impl Read for Lazy {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let named = |p: &Path, e: std::io::Error| std::io::Error::new(e.kind(), format!("{}: {e}", p.display()));
        if let Lazy::Waits(p) = self {
            let f = File::open(&*p).map_err(|e| named(p, e))?;
            *self = Lazy::Open(std::mem::take(p), f);
        }
        let Lazy::Open(p, f) = self else { return Ok(0) };
        let n = f.read(b).map_err(|e| named(p, e))?;
        if n == 0 && !b.is_empty() {
            *self = Lazy::Over;
        }
        Ok(n)
    }
}

pub fn pack(list: &[Source], to: &Path, effort: Effort, password: Option<&str>, job: &Job) -> Result<()> {
    // Files of one kind next to each other pack better: what repeats in one repeats in the next.
    let mut order: Vec<&Source> = list.iter().filter(|s| !s.folder && s.size > 0).collect();
    let kind = |s: &Source| s.name.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map(|e| e.1.to_lowercase());
    order.sort_by_cached_key(|s| (kind(s), s.name.rsplit('/').next().map(str::to_lowercase), s.name.clone()));
    let (level, window) = match effort {
        Effort::Fast => (1, 8 << 20),
        Effort::Usual => (5, 16 << 20),
        Effort::Small => (9, 64 << 20),
    };
    // Every core gets a piece this large and packs it as if there was nothing else; smaller ones lose too much.
    let piece = (window as u64).max(4 << 20);
    // A core needs about ten times its window: with all of them on the largest that would be more than most computers have.
    let cores = workers().min(((memory() / 2) / (piece * 12)).max(1) as usize);
    let mut o = Lzma2Options::from_level_mt(level, cores as u32, piece);
    o.set_dictionary_size(window as u32);
    o.set_progress(job.done.clone());
    o.set_cancellation(job.stop.clone());
    let fail = |e: Error| if job.stop.load(Relaxed) { Wrong::Stopped } else { wrong(e, false) };
    let mut w = ArchiveWriter::create(to).map_err(fail)?;
    let mut how = vec![];
    if let Some(p) = password {
        how.push(AesEncoderOptions::new(Password::from(p)).into());
        // Not even the names can be read then.
        w.set_encrypt_header(true);
    }
    how.push(o.into());
    w.set_content_methods(how);
    let entry = |s: &Source| {
        let mut e = if s.folder { ArchiveEntry::new_directory(&s.name) } else { ArchiveEntry::new_file(&s.name) };
        if let Some(t) = s.time.and_then(|t| NtTime::try_from(UNIX_EPOCH + Duration::from_secs(t.max(0) as u64)).ok()) {
            (e.has_last_modified_date, e.last_modified_date) = (true, t);
        }
        e
    };
    for s in list.iter().filter(|s| s.folder || s.size == 0) {
        w.push_archive_entry::<&[u8]>(entry(s), None).map_err(fail)?;
    }
    if !order.is_empty() {
        let readers = order.iter().map(|s| SourceReader::new(Lazy::Waits(s.from.clone()))).collect();
        w.push_archive_entries(order.iter().map(|s| entry(s)).collect(), readers).map_err(fail)?;
    }
    w.finish()?;
    Ok(())
}
fn memory() -> u64 {
    use windows::Win32::System::SystemInformation::*;
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let _ = unsafe { GlobalMemoryStatusEx(&mut m) };
    m.ullAvailPhys.max(1 << 30)
}
