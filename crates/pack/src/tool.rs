//! Having the archiver do something. It is started for one thing at a time and is gone when that is done.
use crate::wire::{Ask, Tell, WHAT};
use crate::{part, room_of, Contents, Effort, Format, Job, Result, Unpacked, Wrong};
use std::io::{BufRead, BufReader, Error, ErrorKind, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

/// An archive can claim to have any number of files in it, and the list of them ends up here.
const MOST: usize = 2_000_000;
const MOST_LETTERS: usize = 256 << 20;
/// How long it may take to clean up after itself.
const PATIENCE: Duration = Duration::from_secs(5);

/// The archiver, by its place.
#[derive(Clone, Debug)]
pub struct Tool(pub PathBuf);

impl Tool {
    /// What is in an archive.
    pub fn look(&self, at: &Path, password: Option<&str>, job: &Job) -> Result<Contents> {
        self.look_up_to(MOST, at, password, job)
    }
    fn look_up_to(&self, most: usize, at: &Path, password: Option<&str>, job: &Job) -> Result<Contents> {
        let (mut entries, mut letters) = (vec![], 0);
        let ask = Ask::Look { at: at.into(), password: password.map(Into::into) };
        let last = self.run(&ask, job, |more| {
            letters += more.iter().map(|e: &crate::Entry| e.path.len()).sum::<usize>();
            entries.extend(more);
            entries.len() <= most && letters <= MOST_LETTERS
        })?;
        match last {
            Tell::Looked(kind) => Ok(Contents { kind, entries }),
            _ => Err(unexpected()),
        }
    }
    /// Get everything out, or only what is wanted, into a folder. Nothing that is there is written over: what comes out gets a name of its
    /// own. If it does not work out, nothing is left behind. `wanted`: places in `Contents`.
    pub fn unpack(&self, at: &Path, password: Option<&str>, wanted: Option<&[usize]>, to: &Path, job: &Job) -> Result<Unpacked> {
        let ask = Ask::Unpack { at: at.into(), password: password.map(Into::into), wanted: wanted.map(<[_]>::to_vec), to: to.into() };
        match self.run(&ask, job, |_| true)? {
            Tell::Unpacked(u) => Ok(u),
            _ => Err(unexpected()),
        }
    }
    /// Put files and folders into a new archive. Its name has to be free.
    pub fn pack(&self, what: &[PathBuf], to: &Path, format: Format, effort: Effort, password: Option<&str>, job: &Job) -> Result<()> {
        let ask = Ask::Pack { what: what.iter().map(Into::into).collect(), to: to.into(), format, effort, password: password.map(Into::into) };
        match self.run(&ask, job, |_| true)? {
            Tell::Packed => Ok(()),
            _ => Err(unexpected()),
        }
    }

    /// `some` gets the entries as they come and says whether there may be more. What is returned was said last.
    fn run(&self, ask: &Ask, job: &Job, some: impl FnMut(Vec<crate::Entry>) -> bool) -> Result<Tell> {
        job.go()?;
        let line = serde_json::to_string(ask).map_err(|e| Wrong::Io(e.into()))? + "\n";
        // Whoever uses the computer comes first.
        let mut p = Command::new(&self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0)
            .spawn()
            .map_err(|e| Wrong::NoTool(e.to_string()))?;
        let (id, mut to, from) = (p.id(), p.stdin.take(), BufReader::new(p.stdout.take().unwrap()));
        // If it is gone already, its end will say so.
        let _ = to.as_mut().map(|t| t.write_all(line.as_bytes()).and_then(|_| t.flush()));
        let (p, over) = (Mutex::new(p), AtomicBool::new(false));
        let said = std::thread::scope(|s| {
            s.spawn(|| watch(&p, to, job, &over));
            let said = listen(from, job, some);
            if matches!(said, Some(Tell::Wrong(Wrong::TooMany))) {
                let _ = p.lock().unwrap().kill();
            }
            over.store(true, Relaxed);
            said
        });
        let end = ended(&mut p.lock().unwrap());
        match said {
            Some(Tell::Wrong(w)) => Err(w),
            Some(t) => Ok(t),
            // It is gone without a word.
            None => {
                sweep(ask, id);
                Err(match ask {
                    _ if job.stop.load(Relaxed) => Wrong::Stopped,
                    _ if end == Some(WHAT) => Wrong::NoTool("?".into()),
                    Ask::Pack { .. } => Wrong::Io(Error::other(fell(end))),
                    _ => Wrong::Damaged(fell(end)),
                })
            }
        }
    }
}
fn unexpected() -> Wrong {
    Wrong::Io(ErrorKind::InvalidData.into())
}
fn fell(end: Option<i32>) -> String {
    format!("the archiver ended with {:#x}", end.unwrap_or(-1))
}

/// Everything it says, up to the last word. `None` if that never came.
fn listen(mut from: impl BufRead, job: &Job, mut some: impl FnMut(Vec<crate::Entry>) -> bool) -> Option<Tell> {
    let mut line = vec![];
    loop {
        line.clear();
        if from.read_until(b'\n', &mut line).ok()? == 0 {
            return None;
        }
        match serde_json::from_slice(&line).ok()? {
            Tell::Step(done, total) => {
                job.done.store(done, Relaxed);
                job.total.store(total, Relaxed);
            }
            Tell::Entries(e) => {
                if !some(e) {
                    return Some(Tell::Wrong(Wrong::TooMany));
                }
            }
            last => return Some(last),
        }
    }
}
/// Pass on the wish to stop, and end what does not listen to it.
fn watch(p: &Mutex<Child>, to: Option<ChildStdin>, job: &Job, over: &AtomicBool) {
    let mut to = to;
    let mut since: Option<Instant> = None;
    while !over.load(Relaxed) {
        if job.stop.load(Relaxed) {
            to = None;
            if since.get_or_insert_with(Instant::now).elapsed() > PATIENCE {
                let _ = p.lock().unwrap().kill();
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    drop(to);
}
/// It has said its last word, so this is a matter of milliseconds.
fn ended(p: &mut Child) -> Option<i32> {
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(2) {
        if let Ok(Some(s)) = p.try_wait() {
            return s.code();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = p.kill();
    p.wait().ok()?.code()
}
/// What it was working on when it fell.
fn sweep(ask: &Ask, id: u32) {
    match ask {
        Ask::Look { .. } => {}
        Ask::Unpack { to, .. } => {
            let ours = |e: &std::fs::DirEntry| e.file_name().to_string_lossy().starts_with(&room_of(id));
            for e in std::fs::read_dir(to).into_iter().flatten().flatten().filter(ours) {
                gone(|| std::fs::remove_dir_all(e.path()));
            }
        }
        Ask::Pack { to, format, .. } => gone(|| std::fs::remove_file(part(Path::new(to), *format))),
    }
}
/// Whoever looks for viruses may still have one of the files open.
fn gone(remove: impl Fn() -> std::io::Result<()>) {
    for _ in 0..20 {
        match remove() {
            Err(e) if e.kind() != ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(100)),
            _ => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Entry;
    fn system(name: &str) -> Tool {
        Tool(Path::new(&std::env::var("SystemRoot").unwrap()).join("System32").join(name))
    }
    #[test]
    fn a_program_that_says_nothing_is_no_archiver() {
        let (at, job) = (Path::new("a.zip"), Job::default());
        assert!(matches!(Tool("no such.exe".into()).look(at, None, &job), Err(Wrong::NoTool(_))));
        // It ends at once without a word that could be understood.
        assert!(matches!(system("whoami.exe").look(at, None, &job), Err(Wrong::Damaged(_))));
        job.stop.store(true, Relaxed);
        assert!(matches!(system("whoami.exe").look(at, None, &job), Err(Wrong::Stopped)));
    }
    #[test]
    fn no_more_than_can_be_shown() {
        let lines = |n: usize| (0..n).map(|_| serde_json::to_string(&Tell::Entries(vec![Entry::default(); 10])).unwrap() + "\n").collect::<String>();
        let mut all = 0;
        let mut upto = |n| {
            all = 0;
            let last = serde_json::to_string(&Tell::Looked(crate::Kind::Zip)).unwrap() + "\n";
            listen((lines(n) + &last).as_bytes(), &Job::default(), |e| {
                all += e.len();
                all <= 50
            })
        };
        assert!(matches!(upto(5), Some(Tell::Looked(_))));
        assert!(matches!(upto(6), Some(Tell::Wrong(Wrong::TooMany))));
    }
    #[test]
    fn half_a_word_is_none() {
        let (job, step) = (Job::default(), serde_json::to_string(&Tell::Step(3, 4)).unwrap());
        assert!(listen(format!("{step}\n{{\"Look").as_bytes(), &job, |_| true).is_none());
        assert_eq!(job.part(), 0.75, "what came before counts");
        assert!(listen(&b""[..], &job, |_| true).is_none());
    }
}
