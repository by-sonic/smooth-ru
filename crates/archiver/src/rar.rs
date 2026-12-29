//! RAR in every version there has been: solid, with a password, in several parts. Nobody but its maker may write them.
use crate::out::{Writers, SMALL};
use crate::{names, Contents, Entry, Job, Kind, Out, Result, Wrong};
use rars::{Archive, ArchiveReadOptions, ArchiveReader, ErrorKind, ExtractionDecision, ReadCancellation};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

pub fn is_one(at: &Path) -> bool {
    ArchiveReader::read_path_with_options(at, ArchiveReadOptions::new()).map_or_else(|e| e.kind() == ErrorKind::PasswordRequired, |_| true)
}

fn wrong(e: rars::Error, given: bool) -> Wrong {
    match e.kind() {
        ErrorKind::PasswordRequired | ErrorKind::BadPassword => Wrong::Password { given },
        ErrorKind::Cancelled => Wrong::Stopped,
        ErrorKind::UnsupportedFormat => Wrong::Unknown,
        ErrorKind::Io => Wrong::Io(std::io::Error::other(e.to_string())),
        _ => Wrong::Damaged(e.to_string()),
    }
}
/// All its parts in their order, from any of them.
fn parts(at: &Path) -> Result<Vec<PathBuf>> {
    let all = rars::volume_name::find_set(at);
    for (n, p) in all.iter().enumerate() {
        if let Some(i) = rars::volume_name::parse(p).and_then(|v| v.index).filter(|i| *i != n && all.len() > 1 || all.len() == 1 && *i > 0) {
            // The number before the first one that is there.
            return Err(Wrong::Missing(if n == 0 { 1 } else { i.min(n + 1) }));
        }
    }
    Ok(all)
}
fn open(at: &Path, password: Option<&str>) -> Result<Vec<Archive>> {
    let o = || ArchiveReadOptions::with_optional_password(password.map(str::as_bytes));
    let all: Vec<Archive> = parts(at)?.iter().map(|p| ArchiveReader::read_path_with_options(p, o()).map_err(|e| wrong(e, password.is_some()))).collect::<Result<_>>()?;
    if all.last().is_some_and(|a| a.is_volume() && a.has_next_volume() == Some(true)) {
        return Err(Wrong::Missing(all.len() + 1));
    }
    Ok(all)
}
/// The page of the names, for those that are older than Unicode.
fn page(all: &[Archive]) -> u32 {
    let old: Vec<Vec<u8>> = all.iter().flat_map(|a| a.members()).filter(|m| !m.name_is_unicode()).map(|m| m.meta.name).collect();
    names::page(old.iter().map(|n| n.as_slice()))
}
fn called(name: &[u8], unicode: bool, page: u32) -> String {
    let s = if unicode { String::from_utf8_lossy(name).into_owned() } else { names::read(name, page) };
    names::tidy(&s)
}

pub fn look(at: &Path, password: Option<&str>) -> Result<Contents> {
    let mut entries = vec![];
    let all = open(at, password)?;
    let page = page(&all);
    for a in all {
        entries.extend(a.members().filter(|m| !m.meta.is_split_before).map(|m| Entry {
            path: called(m.meta.name_bytes(), m.name_is_unicode(), page),
            size: if m.meta.is_directory { 0 } else { m.meta.unpacked_size },
            time: m.meta.modification_time().map(|t| t.unix_seconds()),
            folder: m.meta.is_directory,
            locked: m.meta.is_encrypted,
            link: m.meta.is_redirection,
        }));
    }
    Ok(Contents { kind: Kind::Rar, entries })
}

/// One file on its way out. It is whole when it is flushed, and not before.
struct Sink {
    to: Writers,
    path: String,
    time: Option<i64>,
    small: Vec<u8>,
    large: Option<crate::out::Open>,
    over: bool,
    wrong: Arc<Mutex<Option<Wrong>>>,
}
impl Sink {
    fn hold(&self, r: Result<()>) -> std::io::Result<()> {
        r.map_err(|e| {
            self.wrong.lock().unwrap().get_or_insert(e);
            std::io::Error::other("stopped")
        })
    }
    fn put(&mut self, b: &[u8]) -> Result<()> {
        self.to.job.add(b.len() as u64)?;
        if self.large.is_none() && self.small.len() + b.len() <= SMALL {
            self.small.extend(b);
            return Ok(());
        }
        if self.large.is_none() {
            let Some(mut o) = self.to.out.file(&self.path)? else {
                self.small.clear();
                return Ok(());
            };
            o.file.write_all(&std::mem::take(&mut self.small))?;
            self.large = Some(o);
        }
        if let Some(o) = &mut self.large {
            o.file.write_all(b)?;
        }
        Ok(())
    }
}
impl Write for Sink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let r = self.put(b);
        self.hold(r).map(|_| b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        if std::mem::replace(&mut self.over, true) {
            return Ok(());
        }
        let r = match self.large.take() {
            Some(o) => self.to.out.close(o, self.time),
            None => self.to.small(&self.path, std::mem::take(&mut self.small), self.time),
        };
        self.hold(r)
    }
}

pub fn unpack(at: &Path, password: Option<&str>, entries: &[Entry], wanted: &[bool], out: &Arc<Out>, job: &Job) -> Result<()> {
    let mine = || entries.iter().zip(wanted).filter(|w| *w.1).map(|w| w.0);
    job.total.store(mine().map(|e| e.size).sum(), Relaxed);
    for e in mine() {
        if e.folder {
            out.folder(&e.path)?;
        } else if e.link {
            out.skipped.fetch_add(1, Relaxed);
        }
    }
    let paths: HashSet<String> = mine().filter(|e| !e.folder && !e.link).map(|e| e.path.clone()).collect();
    if paths.is_empty() {
        return Ok(());
    }
    let all = open(at, password)?;
    let page = page(&all);
    let (held, stop) = (Arc::new(Mutex::new(None)), ReadCancellation::new());
    let options = ArchiveReadOptions::with_optional_password(password.map(str::as_bytes)).with_cancellation(&stop);
    let to = Writers::new(out, job);
    let sink = |path: String, time| -> Box<dyn Write> { Box::new(Sink { to: to.share(), path, time, small: vec![], large: None, over: false, wrong: held.clone() }) };
    let done = if all.len() == 1 && !all[0].has_solid_flag() && paths.len() < entries.len() {
        // Only here can the others be passed over without unpacking them.
        let pick = |m: &rars::ArchiveMember| {
            let path = called(m.meta.name_bytes(), m.name_is_unicode(), page);
            let yes = !m.meta.is_directory && !m.meta.is_redirection && paths.contains(&path);
            Ok(if yes { ExtractionDecision::Extract(sink(path, m.meta.modification_time().map(|t| t.unix_seconds()))) } else { ExtractionDecision::Skip })
        };
        all[0].extract_with_control(options, pick).map(drop)
    } else {
        rars::extract_volumes_to_with_options(&all, options, |m| {
            let path = called(m.name_bytes(), m.name_is_unicode, page);
            let yes = !m.is_directory && paths.contains(&path);
            Ok(if yes { sink(path, m.modified.map(|t| t.unix_seconds())) } else { Box::new(std::io::sink()) })
        })
    };
    let last = to.done();
    if let Some(w) = held.lock().unwrap().take() {
        return Err(w);
    }
    done.map_err(|e| wrong(e, password.is_some()))?;
    last
}
