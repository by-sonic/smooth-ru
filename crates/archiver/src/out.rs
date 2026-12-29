//! Files on this computer: those that come out of an archive and those that go into one.
use crate::{damaged, names, room, unused, Job, Result, Unpacked, Wrong};
use std::collections::HashSet;
use std::fs::File;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Storage::FileSystem::*;

/// What a file is read and written by at once.
pub const CHUNK: usize = 256 * 1024;
/// Files up to here are put together in memory and written by others, so that nobody waits for the virus scanner.
pub const SMALL: usize = 1 << 20;

/// Bytes free on the disk something is on, or will be.
pub fn free(at: &Path) -> Option<u64> {
    let there = at.ancestors().find(|p| p.is_dir())?;
    let mut n = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(there), Some(&mut n), None, None) }.ok().map(|_| n)
}

/// Where everything goes that comes out: a folder of its own next to where it will be in the end. So nothing half done is ever in
/// the way, and stopping leaves nothing behind.
pub struct Out {
    /// Where it will be.
    to: PathBuf,
    room: PathBuf,
    /// What Windows has noted about where the archive came from. Everything out of it came from there too.
    zone: Option<Vec<u8>>,
    folders: Mutex<HashSet<PathBuf>>,
    files: AtomicU64,
    pub skipped: AtomicU64,
}
pub struct Open {
    pub file: File,
    at: PathBuf,
}

impl Out {
    pub fn new(to: &Path, archive: &Path) -> Result<Out> {
        static TURN: AtomicU32 = AtomicU32::new(0);
        std::fs::create_dir_all(to)?;
        let room = room(to, std::process::id(), TURN.fetch_add(1, Relaxed));
        std::fs::create_dir(&room)?;
        unsafe {
            let _ = SetFileAttributesW(&HSTRING::from(&*room), FILE_ATTRIBUTE_HIDDEN);
        }
        let zone = std::fs::read(stream(archive)).ok().filter(|z| !z.is_empty() && z.len() < 65536);
        Ok(Out { to: to.into(), room, zone, folders: Default::default(), files: Default::default(), skipped: Default::default() })
    }
    fn folder_of(&self, parts: &[String]) -> Result<PathBuf> {
        let at = parts.iter().fold(self.room.clone(), |a, p| a.join(p));
        if !self.folders.lock().unwrap().contains(&at) {
            if let Err(e) = std::fs::create_dir_all(&at) {
                // A file and a folder of one name: nobody packs that by accident.
                return if matches!(e.kind(), ErrorKind::AlreadyExists | ErrorKind::NotADirectory | ErrorKind::NotFound) { damaged(e.to_string()) } else { Err(e.into()) };
            }
            self.folders.lock().unwrap().insert(at.clone());
        }
        Ok(at)
    }
    pub fn folder(&self, path: &str) -> Result<()> {
        match names::safe(path) {
            Some(p) => self.folder_of(&p).map(drop),
            None => Ok(()),
        }
    }
    pub fn file(&self, path: &str) -> Result<Option<Open>> {
        let Some(mut p) = names::safe(path) else {
            self.skipped.fetch_add(1, Relaxed);
            return Ok(None);
        };
        let name = p.pop().unwrap();
        let folder = self.folder_of(&p)?;
        let mut at = folder.join(&name);
        // Two names that only differ in case are one to Windows.
        for _ in 0..1000 {
            match File::options().write(true).create_new(true).open(&at) {
                Ok(file) => {
                    self.files.fetch_add(1, Relaxed);
                    return Ok(Some(Open { file, at }));
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists || at.is_dir() => at = unused(&folder, &name, true),
                Err(e) => return Err(e.into()),
            }
        }
        damaged("the same name again and again")
    }
    pub fn close(&self, o: Open, time: Option<i64>) -> Result<()> {
        if let Some(t) = time.and_then(|t| UNIX_EPOCH.checked_add(Duration::from_secs(u64::try_from(t).ok()?))) {
            let _ = o.file.set_modified(t);
        }
        drop(o.file);
        if let Some(z) = &self.zone {
            // Not every disk has a place for it.
            let _ = std::fs::write(stream(&o.at), z);
        }
        Ok(())
    }
    /// Everything is there: give it its place and its name. A single thing needs no folder around it.
    pub fn settle(&self, name: &str) -> Result<Unpacked> {
        let all: Vec<_> = std::fs::read_dir(&self.room)?.flatten().take(2).collect();
        let at = match &all[..] {
            [] => return damaged("there is nothing in it"),
            [one] => {
                let to = unused(&self.to, &one.file_name().to_string_lossy(), one.path().is_file());
                rename(&one.path(), &to)?;
                to
            }
            _ => {
                let name = names::safe(name).and_then(|mut p| p.pop()).unwrap_or("_".into());
                let to = unused(&self.to, &name, false);
                unsafe {
                    let _ = SetFileAttributesW(&HSTRING::from(&*self.room), FILE_ATTRIBUTE_NORMAL);
                }
                rename(&self.room, &to)?;
                to
            }
        };
        Ok(Unpacked { at, files: self.files.load(Relaxed), skipped: self.skipped.load(Relaxed) })
    }
}
impl Drop for Out {
    fn drop(&mut self) {
        // Empty or gone after `settle`; full when something went wrong.
        for _ in 0..10 {
            if !self.room.exists() || std::fs::remove_dir_all(&self.room).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
fn stream(at: &Path) -> PathBuf {
    let mut s = at.as_os_str().to_os_string();
    s.push(":Zone.Identifier");
    s.into()
}
/// Whoever looks for viruses may still have one of the files open.
fn rename(from: &Path, to: &Path) -> Result<()> {
    let mut last = Ok(());
    for _ in 0..40 {
        // Unlike the usual way, this one never replaces anything.
        let (a, b) = (HSTRING::from(from), HSTRING::from(to));
        last = unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), MOVE_FILE_FLAGS(0)) }.map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xffff));
        match &last {
            Err(e) if e.kind() == ErrorKind::PermissionDenied || e.raw_os_error() == Some(32) => std::thread::sleep(Duration::from_millis(100)),
            _ => break,
        }
    }
    Ok(last?)
}

type Whole = (String, Vec<u8>, Option<i64>);
/// Writes files for whoever can only take one after the other out of an archive.
pub struct Writers {
    pub out: Arc<Out>,
    pub job: Job,
    to: SyncSender<Whole>,
    wrong: Arc<Mutex<Option<Wrong>>>,
    hands: Vec<JoinHandle<()>>,
}
impl Writers {
    pub fn new(out: &Arc<Out>, job: &Job) -> Writers {
        let wrong = Arc::new(Mutex::new(None));
        let (to, from) = sync_channel::<Whole>(64);
        let from = Arc::new(Mutex::new(Some(from)));
        let hands = (0..crate::workers().min(8)).map(|_| {
            let (out, wrong, from) = (out.clone(), wrong.clone(), from.clone());
            std::thread::spawn(move || loop {
                let next = from.lock().unwrap().as_ref().and_then(|f| f.recv().ok());
                let Some((path, data, time)) = next else { return };
                let write = || -> Result<()> {
                    let Some(mut o) = out.file(&path)? else { return Ok(()) };
                    o.file.write_all(&data)?;
                    out.close(o, time)
                };
                if let Err(e) = write() {
                    wrong.lock().unwrap().get_or_insert(e);
                    // Nobody listens any more, which whoever sends will notice.
                    from.lock().unwrap().take();
                }
            })
        });
        Writers { out: out.clone(), job: job.clone(), to, wrong: wrong.clone(), hands: hands.collect() }
    }
    /// For somebody who has to have one of his own.
    pub fn share(&self) -> Writers {
        Writers { out: self.out.clone(), job: self.job.clone(), to: self.to.clone(), wrong: self.wrong.clone(), hands: vec![] }
    }
    /// Wait until everything is written.
    pub fn done(self) -> Result<()> {
        drop(self.to);
        for h in self.hands {
            let _ = h.join();
        }
        let e = self.wrong.lock().unwrap().take();
        e.map_or(Ok(()), Err)
    }
    pub fn small(&self, path: &str, data: Vec<u8>, time: Option<i64>) -> Result<()> {
        // What went wrong is told by `done`.
        self.to.send((path.into(), data, time)).map_err(|_| Wrong::Stopped)
    }
    /// `read` gives the next part of the file, nothing at its end. `count`: whether what is written is how far we are.
    pub fn file(&self, path: &str, time: Option<i64>, count: bool, mut read: impl FnMut(&mut [u8]) -> Result<usize>) -> Result<()> {
        let mut b = vec![0; SMALL];
        let mut fill = |b: &mut [u8]| -> Result<usize> {
            let mut n = 0;
            while n < b.len() {
                self.job.go()?;
                match read(&mut b[n..])? {
                    0 => break,
                    k => {
                        n += k;
                        if count {
                            self.job.add(k as u64)?;
                        }
                    }
                }
            }
            Ok(n)
        };
        let mut n = fill(&mut b)?;
        if n < SMALL {
            b.truncate(n);
            b.shrink_to_fit();
            return self.small(path, b, time);
        }
        let Some(mut o) = self.out.file(path)? else {
            while fill(&mut b)? > 0 {}
            return Ok(());
        };
        while n > 0 {
            o.file.write_all(&b[..n])?;
            n = fill(&mut b)?;
        }
        self.out.close(o, time)
    }
}
pub fn with_writers(out: &Arc<Out>, job: &Job, f: impl FnOnce(&Writers) -> Result<()>) -> Result<()> {
    let w = Writers::new(out, job);
    let done = f(&w);
    // What the others have to say comes first: it is why we were stopped.
    w.done().and(done)
}

/// Something that goes into an archive.
#[derive(Clone, Debug)]
pub struct Source {
    pub from: PathBuf,
    /// Its name in there.
    pub name: String,
    pub size: u64,
    pub time: Option<i64>,
    pub folder: bool,
}
/// Everything in the files and folders that were chosen, in order.
pub fn gather(what: &[PathBuf]) -> Result<Vec<Source>> {
    fn add(out: &mut Vec<Source>, from: PathBuf, name: String) -> Result<()> {
        let m = from.symlink_metadata()?;
        // Links lead elsewhere, or round in a circle.
        if m.is_symlink() {
            return Ok(());
        }
        let time = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
        out.push(Source { from: from.clone(), name: name.clone(), size: if m.is_dir() { 0 } else { m.len() }, time, folder: m.is_dir() });
        if m.is_dir() {
            let mut v: Vec<_> = std::fs::read_dir(&from)?.collect::<std::io::Result<_>>()?;
            v.sort_by_key(|e| e.file_name());
            for e in v {
                add(out, e.path(), format!("{name}/{}", e.file_name().to_string_lossy()))?;
            }
        }
        Ok(())
    }
    let mut out = vec![];
    let mut used = HashSet::new();
    for w in what {
        let name = w.file_name().map_or("_".into(), |n| n.to_string_lossy().into_owned());
        // The same name out of two folders.
        let name = (1..).map(|n| if n == 1 { name.clone() } else { format!("{n} {name}") }).find(|n| used.insert(n.to_lowercase())).unwrap();
        add(&mut out, w.clone(), name)?;
    }
    Ok(out)
}
pub fn since_1970(t: SystemTime) -> Option<i64> {
    t.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs() as i64)
}
