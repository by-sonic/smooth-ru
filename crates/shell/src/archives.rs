//! Archives: opening them, getting things out and making new ones. The work itself is done by the archiver, a process of its own (`tool.rs`
//! knows where it is); the pill says how far it is.
use crate::app::{App, Tick};
use crate::jobs::{Link, Msg};
use crate::said;
use crate::state::*;
use crate::views::topic;
use smooth_core::edit::TextBox;
use smooth_pack::{Contents, Effort, Entry, Format, Job, Kind, Unpacked, Wrong};
use smooth_platform::util::{self, thread};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Those Windows is told we can open. Discs (`iso`) Windows opens better by itself, so it is left to do so.
pub const ENDINGS: [&str; 21] = ["zip", "7z", "rar", "dmg", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "tzst", "lz4", "lzma", "cab", "lzh", "lha", "xar", "cpio", "z"];
pub fn is_archive(path: &str) -> bool {
    let end = path.rsplit('.').next().unwrap_or_default().to_lowercase();
    ENDINGS.contains(&end.as_str()) || end == "iso"
}

/// An archive somebody looks into.
pub struct Archive {
    pub at: PathBuf,
    pub stage: Stage,
    /// Asks for the password; `true` when another one has been tried.
    pub ask: Option<bool>,
    password: Option<String>,
    /// What is to be done once it is known.
    then: Then,
    /// Reading it, which is over when nobody looks at it any more.
    job: Job,
}
impl Drop for Archive {
    fn drop(&mut self) {
        self.job.stop.store(true, Relaxed);
    }
}
pub enum Stage {
    Reading,
    Failed(String),
    /// The archive is not to blame, so it may go well the next time.
    Again(String),
    Open(Shelf),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    Look,
    /// The entries, or all of them, and where to.
    Unpack(Option<Vec<usize>>, PathBuf),
    /// Look at a single file.
    Peek(usize),
}
/// What is in it, folder by folder.
pub struct Shelf {
    pub kind: Kind,
    entries: Vec<Entry>,
    /// The one that is open, without `/` at the end.
    pub folder: String,
    /// What there is to see: a folder, or what was found.
    pub rows: Vec<Row>,
    pub files: u64,
    pub size: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub path: String,
    pub folder: bool,
    pub size: u64,
    pub time: Option<i64>,
    /// Its place in the list, for a file.
    pub entry: Option<usize>,
}
/// More would never be looked through, only searched.
const MOST: usize = 2000;

impl Shelf {
    pub fn new(c: Contents) -> Shelf {
        let files = c.entries.iter().filter(|e| !e.folder && !e.link).count() as u64;
        let mut s = Shelf { kind: c.kind, size: c.entries.iter().map(|e| e.size).sum(), entries: c.entries, folder: String::new(), rows: vec![], files };
        s.show("");
        s
    }
    /// The folder that is open, or everything with these letters in its name.
    pub fn show(&mut self, find: &str) {
        let q = find.trim().to_lowercase();
        self.rows = if q.is_empty() { within(&self.entries, &self.folder) } else { found(&self.entries, &q) };
    }
    /// Everything that belongs to a row.
    fn of(&self, path: &str) -> Vec<usize> {
        let below = |p: &str| p.strip_prefix(path).is_some_and(|r| r.is_empty() || r.starts_with('/'));
        self.entries.iter().enumerate().filter(|(_, e)| below(&e.path)).map(|(i, _)| i).collect()
    }
}
fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
fn within(all: &[Entry], folder: &str) -> Vec<Row> {
    // Not every archive has a line for each folder: some are only known from what is in them.
    let mut folders: BTreeMap<String, Row> = BTreeMap::new();
    let mut files = vec![];
    for (i, e) in all.iter().enumerate().filter(|(_, e)| !e.path.is_empty() && !e.link) {
        let rest = if folder.is_empty() { Some(e.path.as_str()) } else { e.path.strip_prefix(folder).and_then(|r| r.strip_prefix('/')) };
        let Some(rest) = rest.filter(|r| !r.is_empty()) else { continue };
        let (name, deeper) = rest.split_once('/').map_or((rest, false), |r| (r.0, true));
        if deeper || e.folder {
            let path = if folder.is_empty() { name.to_string() } else { format!("{folder}/{name}") };
            let f = folders.entry(name.to_lowercase()).or_insert_with(|| Row { name: name.into(), path, folder: true, size: 0, time: None, entry: None });
            f.size += e.size;
            if !deeper {
                f.time = e.time;
            }
        } else {
            files.push(Row { name: name.into(), path: e.path.clone(), folder: false, size: e.size, time: e.time, entry: Some(i) });
        }
    }
    files.sort_by_cached_key(|f| f.name.to_lowercase());
    folders.into_values().chain(files).take(MOST).collect()
}
fn found(all: &[Entry], q: &str) -> Vec<Row> {
    let mut v: Vec<Row> = all
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.folder && !e.link && last(&e.path).to_lowercase().contains(q))
        .map(|(i, e)| Row { name: last(&e.path).into(), path: e.path.clone(), folder: false, size: e.size, time: e.time, entry: Some(i) })
        .take(MOST)
        .collect();
    v.sort_by_cached_key(|r| (!r.name.to_lowercase().starts_with(q), r.name.to_lowercase()));
    v
}

/// An archive that is about to be made.
pub struct Making {
    pub what: Vec<PathBuf>,
    pub format: Format,
    pub effort: Effort,
}
impl Making {
    /// Where it goes: next to what goes into it.
    pub fn folder(&self) -> PathBuf {
        self.what.first().and_then(|p| p.parent()).unwrap_or(Path::new("")).into()
    }
    /// One thing gives it its name; several, the folder they are in.
    fn name(&self) -> String {
        let of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
        let name = match &self.what[..] {
            [one] if one.is_file() => one.file_stem().map(|n| n.to_string_lossy().into_owned()),
            [one] => of(one),
            _ => of(&self.folder()),
        };
        name.unwrap_or_else(|| said("Archive", "Архив").into())
    }
}

impl Archive {
    pub fn new(at: PathBuf) -> Archive {
        Archive { at, stage: Stage::Reading, ask: None, password: None, then: Then::Look, job: Job::default() }
    }
}

/// Something that takes a while.
#[derive(Clone)]
pub struct Work {
    pub id: u64,
    pub name: String,
    pub packs: bool,
    pub job: Job,
    /// The archive, and what to do again once its password is known.
    pub again: Option<(PathBuf, Then)>,
}
impl Work {
    /// How far it is, or how far what it waits for is.
    pub fn part(&self) -> f32 {
        crate::tool::comes().unwrap_or_else(|| self.job.part())
    }
    pub fn said(&self) -> &'static str {
        if crate::tool::comes().is_some() {
            said("Fetching the archiver", "Загружаю архиватор")
        } else if self.packs {
            said("Compressing", "Сжимаю")
        } else {
            said("Extracting", "Распаковываю")
        }
    }
}

/// What came of it.
pub enum Done {
    Looked(PathBuf, Result<Contents, Wrong>),
    Unpacked(u64, PathBuf, Result<Unpacked, Wrong>),
    /// A file that was only taken out to be looked at.
    Peeked(u64, PathBuf, Result<Unpacked, Wrong>),
    Packed(u64, PathBuf, Result<u64, Wrong>),
}
fn words(w: &Wrong) -> String {
    let size = |n: &u64| crate::ui::bytes(*n);
    match w {
        Wrong::Password { given: true } => said("Wrong password", "Пароль не подошёл").into(),
        Wrong::Password { .. } => said("It needs a password", "Нужен пароль").into(),
        Wrong::Unknown => said("This is not an archive, or of a kind that is not known here", "Это не архив или формат, который пока не поддерживается").into(),
        Wrong::Locked => said("It is encrypted in a way that cannot be opened here", "Он зашифрован так, что здесь его не открыть").into(),
        Wrong::Damaged(_) => said("The archive is damaged", "Архив повреждён").into(),
        Wrong::NoRoom(0, _) => said("The disk is full", "На диске кончилось место").into(),
        Wrong::NoRoom(need, free) => said("Not enough room: {} needed, {} free", "Не хватает места: нужно {}, свободно {}").replacen("{}", &size(need), 1).replacen("{}", &size(free), 1),
        Wrong::Missing(n) => said("Part {} is missing", "Не хватает части {}").replace("{}", &n.to_string()),
        Wrong::Stopped => said("Stopped", "Остановлено").into(),
        Wrong::Io(e) => e.to_string(),
        Wrong::TooMany => {
            said("There are too many files in it to show them. The menu of Explorer still extracts it", "В нём слишком много файлов, чтобы их показать. Распаковать его можно из меню Проводника")
                .into()
        }
        Wrong::NoTool(why) => format!("{} {why}", said("The archiver could not be fetched.", "Не вышло загрузить архиватор.")),
    }
}
fn shown(at: &Path) -> String {
    at.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned())
}
/// Where files go that are only looked at. Emptied when the shell starts.
fn peeks() -> PathBuf {
    std::env::temp_dir().join("Smooth RU")
}
pub fn tidy_up() {
    thread("tidy", || drop(std::fs::remove_dir_all(peeks())));
}

fn look(link: &Link, at: PathBuf, password: Option<String>, job: Job) {
    let link = link.clone();
    thread("archive", move || {
        let c = crate::tool::get(&link).and_then(|t| t.look(&at, password.as_deref(), &job));
        link.send(Msg::Archive(Done::Looked(at, c)));
    });
}

impl App {
    /// Whatever another copy of us was started with: by Explorer, most of the time.
    pub fn handed(&mut self, verb: Verb, paths: Vec<String>) {
        match verb {
            Verb::Open => {
                if let Some(p) = paths.first() {
                    self.open_archive(p.into());
                }
            }
            Verb::Unpack => {
                for p in paths.into_iter().map(PathBuf::from) {
                    let to = p.parent().map(Path::to_path_buf).unwrap_or_default();
                    self.unpack(p, None, None, to);
                }
            }
            Verb::Pack => {
                // Explorer starts one of us for every file that was chosen; those that come together belong together.
                let more = self.st.making.as_ref().filter(|_| self.packing_since.is_some_and(|t| t.elapsed().as_millis() < 1500)).map(|m| m.what.clone()).unwrap_or_default();
                let mut all = more;
                all.extend(paths.into_iter().map(PathBuf::from).filter(|p| p.exists()));
                all.dedup();
                self.make_archive(all);
            }
        }
    }
    pub fn open_archive(&mut self, at: PathBuf) {
        let a = Archive::new(at.clone());
        look(&self.link, at, None, a.job.clone());
        self.st.archive = Some(a);
        self.st.drafts.insert(Field::Archive, TextBox::default());
        self.forget_secret();
        self.open(What::Archive, None, None);
        self.dirty |= topic::VIEW;
    }
    pub fn forget_secret(&mut self) {
        self.st.drafts.remove(&Field::Secret);
    }
    pub fn archive_folder(&mut self, to: String) {
        if let Some(Archive { stage: Stage::Open(s), .. }) = &mut self.st.archive {
            s.folder = to;
        }
        self.st.drafts.insert(Field::Archive, TextBox::default());
        self.find_in_archive();
    }
    pub fn find_in_archive(&mut self) {
        let q = self.st.draft(Field::Archive).to_string();
        if let Some(Archive { stage: Stage::Open(s), .. }) = &mut self.st.archive {
            s.show(&q);
        }
        self.dirty |= topic::VIEW;
    }
    /// Get a row out of the open archive, or everything. `ask`: where to.
    pub fn extract(&mut self, row: Option<String>, ask: bool) {
        let Some(a) = &self.st.archive else { return };
        let Stage::Open(s) = &a.stage else { return };
        let (at, wanted, password) = (a.at.clone(), row.map(|p| s.of(&p)), a.password.clone());
        let to = at.parent().map(Path::to_path_buf).unwrap_or_default();
        if ask {
            let link = self.link.clone();
            thread("folder", move || {
                if let Some(to) = crate::pick::folder(&to) {
                    link.send(Msg::TakeOut(at, wanted, password, to));
                }
            });
        } else {
            self.unpack(at, wanted, password, to);
        }
    }
    pub fn unpack(&mut self, at: PathBuf, wanted: Option<Vec<usize>>, password: Option<String>, to: PathBuf) {
        // Everything is on the way, so there is nothing more to see here. A single thing may be followed by another.
        if wanted.is_none() && self.panel() == Some(&What::Archive) {
            self.close(true);
        }
        let (id, job) = self.work(&at, Some(Then::Unpack(wanted.clone(), to.clone())));
        let link = self.link.clone();
        thread("unpack", move || {
            let r = crate::tool::get(&link).and_then(|t| t.unpack(&at, password.as_deref(), wanted.as_deref(), &to, &job));
            link.send(Msg::Archive(Done::Unpacked(id, at, r)));
        });
    }
    /// Look at one file without unpacking the rest.
    pub fn peek_into(&mut self, entry: usize) {
        let Some(a) = &self.st.archive else { return };
        let (at, password, link) = (a.at.clone(), a.password.clone(), self.link.clone());
        let (id, job) = self.work(&at, Some(Then::Peek(entry)));
        thread("peek", move || {
            let r = crate::tool::get(&link).and_then(|t| t.unpack(&at, password.as_deref(), Some(&[entry]), &peeks().join(id.to_string()), &job));
            link.send(Msg::Archive(Done::Peeked(id, at, r)));
        });
    }
    /// `then`: what is being done, unless something is being packed.
    fn work(&mut self, at: &Path, then: Option<Then>) -> (u64, Job) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let w = Work { id: NEXT.fetch_add(1, Relaxed), name: shown(at), packs: then.is_none(), job: Job::default(), again: then.map(|t| (at.into(), t)) };
        let r = (w.id, w.job.clone());
        self.st.works.push(w);
        self.after(Tick::Work, 150);
        self.dirty |= topic::PILL;
        r
    }
    pub fn stop_work(&mut self, id: u64) {
        if let Some(w) = self.st.works.iter().find(|w| w.id == id) {
            w.job.stop.store(true, Relaxed);
        }
        // It has not begun yet, and never will. What is being fetched is for the next one.
        if crate::tool::comes().is_some() {
            self.st.works.retain(|w| w.id != id);
            self.dirty |= topic::PILL;
        }
    }
    /// The password somebody has typed for the open archive.
    pub fn unlock(&mut self) {
        let p = self.st.draft(Field::Secret).to_string();
        let Some(a) = self.st.archive.as_mut().filter(|_| !p.is_empty()) else { return };
        a.ask = None;
        a.password = Some(p.clone());
        let (at, then, job) = (a.at.clone(), a.then.clone(), a.job.clone());
        self.forget_secret();
        self.set_field(None);
        self.dirty |= topic::VIEW;
        match then {
            Then::Look => look(&self.link, at, Some(p), job),
            Then::Unpack(wanted, to) => self.unpack(at, wanted, Some(p), to),
            Then::Peek(i) => self.peek_into(i),
        }
    }

    pub fn make_archive(&mut self, what: Vec<PathBuf>) {
        if what.is_empty() {
            return;
        }
        let (format, effort) = self.st.making.as_ref().map_or((Format::Zip, Effort::Usual), |m| (m.format, m.effort));
        let m = Making { what, format, effort };
        self.st.drafts.insert(Field::ArchiveName, TextBox::new(&m.name()));
        self.forget_secret();
        self.st.making = Some(m);
        self.packing_since = Some(std::time::Instant::now());
        self.open(What::Pack, None, None);
        // Whoever types right away wants another name than ours.
        self.set_field(Some(Field::ArchiveName));
        if let Some(t) = self.st.drafts.get_mut(&Field::ArchiveName) {
            t.select_all();
        }
        self.dirty |= topic::VIEW;
    }
    pub fn pack(&mut self) {
        let Some(m) = self.st.making.take() else { return };
        let name = self.st.draft(Field::ArchiveName).trim().to_string();
        // The same rules as for names that come out of an archive.
        let name = smooth_pack::names::safe(&name).and_then(|mut p| p.pop()).unwrap_or_else(|| m.name());
        let secret = Some(self.st.draft(Field::Secret).to_string()).filter(|s| !s.is_empty());
        self.forget_secret();
        let to = smooth_pack::unused(&m.folder(), &format!("{name}.{}", m.format.ending()), true);
        self.close(true);
        let (id, job) = self.work(&to, None);
        let link = self.link.clone();
        thread("pack", move || {
            let r = crate::tool::get(&link).and_then(|t| t.pack(&m.what, &to, m.format, m.effort, secret.as_deref(), &job));
            let r = r.map(|_| to.metadata().map_or(0, |m| m.len()));
            link.send(Msg::Archive(Done::Packed(id, to, r)));
        });
    }

    pub fn archive_done(&mut self, d: Done) {
        self.dirty |= topic::VIEW | topic::PILL;
        let id = match &d {
            Done::Looked(..) => 0,
            Done::Unpacked(id, ..) | Done::Peeked(id, ..) | Done::Packed(id, ..) => *id,
        };
        let again = self.st.works.iter().find(|w| w.id == id).and_then(|w| w.again.clone());
        self.st.works.retain(|w| w.id != id);
        match d {
            Done::Looked(at, r) => {
                let Some(a) = self.st.archive.as_mut().filter(|a| a.at == at) else { return };
                match r {
                    Ok(c) => a.stage = Stage::Open(Shelf::new(c)),
                    Err(Wrong::Password { given }) => a.ask = Some(given),
                    // Another one is being looked at by now.
                    Err(Wrong::Stopped) => return,
                    Err(e @ Wrong::NoTool(_)) => a.stage = Stage::Again(words(&e)),
                    Err(e) => a.stage = Stage::Failed(words(&e)),
                }
                self.ask_secret();
            }
            Done::Unpacked(_, at, Ok(u)) => {
                let files = smooth_core::i18n::plural(u.files, "file", "files");
                self.finished(&format!("{}: {}", said("Extracted", "Распаковано"), shown(&u.at)), &files, &u.at);
                self.drop_archive(&at);
            }
            Done::Peeked(_, _, Ok(u)) => {
                self.expect();
                thread("open", move || {
                    util::open(&u.at.to_string_lossy());
                });
            }
            Done::Packed(_, to, Ok(size)) => self.finished(&format!("{}: {}", said("Compressed", "Сжато"), shown(&to)), &crate::ui::bytes(size), &to),
            Done::Unpacked(_, at, Err(e)) | Done::Peeked(_, at, Err(e)) => match e {
                Wrong::Password { given } => {
                    let same = self.st.archive.as_ref().is_some_and(|a| a.at == at);
                    let Some((_, then)) = again.filter(|_| same || self.panel() != Some(&What::Archive)) else {
                        // Somebody is busy with another one.
                        return self.say(&shown(&at), &words(&Wrong::Password { given }));
                    };
                    if !same {
                        self.st.archive = Some(Archive::new(at));
                    }
                    if let Some(a) = &mut self.st.archive {
                        (a.ask, a.password, a.then) = (Some(given), None, then);
                    }
                    self.open(What::Archive, None, None);
                    self.ask_secret();
                }
                Wrong::Stopped => {}
                e => self.say(&format!("{} {}", said("Could not extract", "Не вышло распаковать"), shown(&at)), &words(&e)),
            },
            Done::Packed(_, to, Err(e)) => {
                if !matches!(e, Wrong::Stopped) {
                    self.say(&format!("{} {}", said("Could not make", "Не вышло создать"), shown(&to)), &words(&e));
                }
            }
        }
    }
    fn ask_secret(&mut self) {
        if self.st.archive.as_ref().is_some_and(|a| a.ask.is_some()) && self.panel() == Some(&What::Archive) {
            self.set_field(Some(Field::Secret));
        }
    }
    fn finished(&mut self, title: &str, body: &str, at: &Path) {
        self.say(title, body);
        if let Some(t) = &mut self.st.toast {
            t.to = To::Place(at.to_string_lossy().into_owned());
        }
    }
    /// Nobody looks at it any more, and it may be large.
    pub fn drop_archive(&mut self, at: &Path) {
        if self.panel() != Some(&What::Archive) && self.st.archive.as_ref().is_some_and(|a| a.at == at) {
            self.st.archive = None;
        }
    }
}

/// What an archive is called next to its name.
pub fn kind(k: &Kind) -> &str {
    match k {
        Kind::Zip => "ZIP",
        Kind::Seven => "7z",
        Kind::Rar => "RAR",
        Kind::Image => "DMG",
        Kind::Other(k) if k.is_empty() => said("Archive", "Архив"),
        Kind::Other(k) => k,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e(path: &str, size: u64) -> Entry {
        Entry { path: path.trim_end_matches('/').into(), size, folder: path.ends_with('/'), ..Default::default() }
    }
    fn shown(s: &Shelf) -> String {
        s.rows.iter().map(|r| format!("{}{} {}", r.name, if r.folder { "/" } else { "" }, r.size)).collect::<Vec<_>>().join(", ")
    }
    #[test]
    fn folder_by_folder() {
        let all = vec![e("b.txt", 1), e("src/", 0), e("src/main.rs", 10), e("src/deep/x.rs", 5), e("Docs/readme.md", 7), e("a.txt", 2)];
        let mut s = Shelf::new(Contents { kind: Kind::Zip, entries: all });
        assert_eq!((s.files, s.size), (5, 25));
        // `Docs` has no line of its own.
        assert_eq!(shown(&s), "Docs/ 7, src/ 15, a.txt 2, b.txt 1");
        s.folder = "src".into();
        s.show("");
        assert_eq!(shown(&s), "deep/ 5, main.rs 10");
        assert_eq!(s.rows[0].path, "src/deep");
        s.show(" R");
        assert_eq!(shown(&s), "readme.md 7, main.rs 10, x.rs 5");
        assert_eq!((s.of("src"), s.of("src/deep"), s.of("a.txt"), s.of("sr")), (vec![1, 2, 3], vec![3], vec![5], vec![]));
    }
    #[test]
    fn links_are_not_shown() {
        let mut l = e("Applications", 0);
        l.link = true;
        let s = Shelf::new(Contents { kind: Kind::Image, entries: vec![l, e("App.app/Contents/Info.plist", 3)] });
        assert_eq!((shown(&s).as_str(), s.files), ("App.app/ 3", 1));
    }
    #[test]
    fn what_can_be_opened() {
        assert!(is_archive(r"C:\a\Film.RAR") && is_archive("a.tar.gz") && is_archive("disk.iso") && is_archive("App.dmg"));
        assert!(!is_archive("a.txt") && !is_archive("a.docx") && !is_archive(r"C:\folder.zip\a.exe"));
    }
}
