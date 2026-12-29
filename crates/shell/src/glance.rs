//! A look at the file that is selected in Explorer, without opening it: Space shows it, the arrows go on to the next one, Space again
//! ends it. Explorer keeps the keyboard all the time.
use crate::app::{App, Tick};
use crate::archives::{is_archive, Shelf};
use crate::jobs::{Link, Msg};
use crate::overlay::Panel;
use crate::state::*;
use crate::views::topic;
use smooth_compose::film::{self, Film};
use smooth_compose::painter::Shared;
use smooth_compose::Bitmap;
use smooth_core::desk::Look;
use smooth_core::Rect;
use smooth_pack::Contents;
use smooth_platform::image::{self, Pixels};
use smooth_platform::util::{self, thread};
use smooth_platform::{apps, files, keys, pdf, selection, wins};
use std::io::Read;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use windows::Media::Core::MediaSource;

/// The longer side of a picture. More than most screens show of it.
const LARGE: u32 = 1920;
/// As much of a text as anybody reads in passing.
const TEXT: usize = 256 * 1024;
const LINES: usize = 4000;
/// How wide the lines of a text are, and how large its letters.
pub const COLUMN: f32 = 700.0;
pub const LETTER: f32 = 13.0;
/// Pages of a PDF: `page:3:900:C:\a.pdf`.
pub const PAGE: &str = "page:";

pub struct Glance {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub shows: Shows,
    /// The window it was selected in.
    window: isize,
}
impl Glance {
    pub fn of(path: String, name: String, size: u64, shows: Shows) -> Glance {
        Glance { path, name, size, shows, window: 0 }
    }
    pub fn set_look(&mut self, to: Option<Look>) {
        if let Shows::Folder(_, _, look) = &mut self.shows {
            *look = to;
        }
    }
}
pub enum Shows {
    Reading,
    Picture(Rc<Bitmap>, (u32, u32)),
    /// Each line, how high it is, and whether there is more.
    Text(Vec<(String, f32)>, bool),
    /// How many pages, and the sizes of the first ones.
    Pages(u32, Vec<(f32, f32)>),
    Shelf(Shelf),
    Film(Rc<Film>, (u32, u32)),
    Sound(Rc<Film>, Option<Rc<Bitmap>>, String),
    /// Folders and files in it, and what it looks like, if it has got that from us.
    Folder(u64, u64, Option<Look>),
    /// Nothing but what it is; a picture of it, if Windows has one.
    Other(Option<Rc<Bitmap>>),
}
/// The same on its way from the thread that has read it.
pub enum Found {
    Picture(Pixels, (u32, u32)),
    Text(String, bool),
    Pages(u32, Vec<(f32, f32)>),
    Shelf(Contents),
    Film(MediaSource, (u32, u32)),
    Sound(MediaSource, Option<Pixels>, String),
    Folder(u64, u64, Option<Look>),
    Other(Option<Pixels>),
}

fn ending(path: &str) -> String {
    Path::new(path).extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase())
}
/// Slow for large files; on a thread of its own.
fn find(path: &str) -> Found {
    let end = ending(path);
    let other = || Found::Other(apps::preview(path, 512));
    if Path::new(path).is_dir() {
        let all: Vec<_> = std::fs::read_dir(path).into_iter().flatten().flatten().take(100_000).collect();
        let folders = all.iter().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).count() as u64;
        return Found::Folder(folders, all.len() as u64 - folders, crate::desk::look_of(path));
    }
    match end.as_str() {
        "png" | "jpg" | "jpeg" | "jfif" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "heic" | "heif" | "avif" | "jxl" | "dds" | "dng" | "cr2" | "cr3" | "nef" | "arw" => {
            image::upright(path, LARGE).map_or_else(|_| other(), |(p, s)| Found::Picture(p, s))
        }
        // Several sizes in one file: the largest.
        "ico" => image::load(path, LARGE).map_or_else(
            |_| other(),
            |p| {
                let s = (p.w, p.h);
                Found::Picture(p, s)
            },
        ),
        "pdf" => pdf::pages(path).map_or_else(|_| other(), |(n, s)| Found::Pages(n, s)),
        "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "mpg" | "mpeg" | "ts" | "mts" | "m2ts" | "3gp" => {
            film::source(path).map_or_else(|_| other(), |s| Found::Film(s, files::film_size(path)))
        }
        "mp3" | "flac" | "wav" | "m4a" | "aac" | "ogg" | "opus" | "wma" | "aif" | "aiff" => {
            film::source(path).map_or_else(|_| other(), |s| Found::Sound(s, apps::preview(path, 256), files::song(path)))
        }
        // Nobody waits for something to be fetched while they only glance at a file.
        _ if is_archive(path) => crate::tool::there().and_then(|t| t.look(Path::new(path), None, &Default::default()).ok()).map_or_else(other, Found::Shelf),
        _ => match text(path) {
            Some((s, more)) => Found::Text(s, more),
            None => other(),
        },
    }
}
/// What is written in a file, if it is something written.
fn text(path: &str) -> Option<(String, bool)> {
    let mut b = vec![];
    let mut f = std::fs::File::open(path).ok()?;
    (&mut f).take(TEXT as u64 + 1).read_to_end(&mut b).ok()?;
    let more = b.len() > TEXT;
    b.truncate(TEXT);
    Some((read(&b)?, more))
}
fn read(b: &[u8]) -> Option<String> {
    let wide = |b: &[u8], n: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.as_chunks::<2>().0.iter().map(|c| n(*c)).collect::<Vec<_>>());
    if let Some(b) = b.strip_prefix(b"\xff\xfe") {
        return Some(wide(b, u16::from_le_bytes));
    }
    if let Some(b) = b.strip_prefix(b"\xfe\xff") {
        return Some(wide(b, u16::from_be_bytes));
    }
    let b = b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b);
    // Nobody types those. A program is full of them.
    let odd = b.iter().filter(|c| **c < 32 && !matches!(**c, b'\t' | b'\n' | b'\r' | 12 | 27)).count();
    if b.contains(&0) || odd * 50 > b.len() {
        return None;
    }
    // Cut off in the middle of a letter, it is still UTF-8.
    if let Err(e) = std::str::from_utf8(b) {
        if e.error_len().is_some() {
            return Some(smooth_pack::names::read(b, smooth_pack::names::page([b].into_iter())));
        }
        return Some(String::from_utf8_lossy(&b[..e.valid_up_to()]).into_owned());
    }
    Some(String::from_utf8_lossy(b).into_owned())
}
fn lines(sh: &Shared, s: &str, more: bool) -> Shows {
    let all: Vec<(String, f32)> = s
        .lines()
        .take(LINES)
        .map(|l| {
            // One endless line would take longer to lay out than all the others together.
            let l: String = l.replace('\t', "    ").chars().filter(|c| !c.is_control()).take(4000).collect();
            let h = if l.is_empty() { 0.0 } else { sh.measure(&l, LETTER, smooth_compose::painter::MONO, Some(COLUMN)).1 };
            (l, h.ceil().max(18.0))
        })
        .collect();
    let more = more || s.lines().nth(LINES).is_some();
    Shows::Text(all, more)
}

/// Ask Explorer what is selected.
fn ask(link: &Link, window: isize) {
    let link = link.clone();
    thread("selection", move || link.send(Msg::Selected(window, selection::selected(window))));
}
fn load(link: &Link, path: String) {
    let link = link.clone();
    thread("glance", move || {
        let size = std::fs::metadata(&path).map_or(0, |m| if m.is_file() { m.len() } else { 0 });
        let found = find(&path);
        // Without the archiver there is only the icon at first, and what is in it as soon as that has come.
        let later = is_archive(&path) && crate::tool::there().is_none();
        link.send(Msg::Glance(path.clone(), size, found));
        if later && crate::tool::get(&link).is_ok() {
            let found = find(&path);
            link.send(Msg::Glance(path, size, found));
        }
    });
}

impl App {
    /// Space was pressed on a list of files.
    pub fn glance(&mut self) {
        ask(&self.link, wins::foreground());
    }
    fn glances(&self) -> bool {
        self.panel() == Some(&What::Glance)
    }
    pub fn selected(&mut self, window: isize, path: Option<String>) {
        let Some(path) = path else { return };
        let known = self.st.glance.as_ref().map(|g| g.path.as_str());
        if self.glances() && known == Some(&path) || self.glance_next.as_deref() == Some(&path) {
            return;
        }
        // Another window came forward in the meantime.
        if wins::foreground() != window {
            return;
        }
        if !self.glances() {
            self.st.glance = None;
            // What is there at once needs no word about waiting.
            self.later(Tick::Glance, 220);
        }
        self.glance_next = Some(path.clone());
        self.glance_window = window;
        load(&self.link, path);
    }
    pub fn glanced(&mut self, path: String, size: u64, found: Found) {
        // It is still being looked at, and only now there is something to show.
        let late = self.glances() && self.glance_next.is_none() && matches!(found, Found::Shelf(_)) && self.st.glance.as_ref().is_some_and(|g| g.path == path);
        if self.glance_next.as_deref() != Some(&path) && !late {
            // The next one has been asked for already.
            return;
        }
        self.glance_next = None;
        let picture = |p: Pixels| Bitmap::new(p.w, p.h, p.bgra);
        let film = |a: &App, s: &MediaSource| Film::new(&a.gfx, s).map(Rc::new);
        let shows = match found {
            Found::Picture(p, s) => Shows::Picture(picture(p), s),
            Found::Text(s, more) => lines(&self.gfx.shared, &s, more),
            Found::Pages(n, s) => Shows::Pages(n, s),
            Found::Shelf(c) => Shows::Shelf(Shelf::new(c)),
            Found::Film(f, s) => film(self, &f).map_or(Shows::Other(None), |f| Shows::Film(f, s)),
            Found::Sound(f, p, title) => film(self, &f).map_or(Shows::Other(None), |f| Shows::Sound(f, p.map(picture), title)),
            Found::Folder(a, b, l) => Shows::Folder(a, b, l),
            Found::Other(p) => Shows::Other(p.map(picture)),
        };
        self.show_glance(Glance { name: path.rsplit('\\').next().unwrap_or(&path).into(), path, size, shows, window: self.glance_window });
    }
    fn show_glance(&mut self, g: Glance) {
        let window = g.window;
        self.drop_pages();
        self.st.glance = Some(g);
        if !self.glances() {
            self.close(false);
            // Not by `open`: that would take the keyboard, and with it the arrows.
            let (x, y) = wins::centre(window);
            let m = util::monitor_at(x, y);
            let monitor = if self.screen(m).is_some() { m } else { self.st.monitor };
            self.shown.panel = Some(Panel { what: What::Glance, monitor, from: Rect::default() });
            self.st.monitor = monitor;
            keys::GLANCING.store(true, Relaxed);
        }
        self.later(Tick::Glance, 400);
        self.dirty |= topic::VIEW;
    }
    /// Every so often while it is open: is something else selected, or another window in front?
    pub fn glance_on(&mut self) {
        if !self.glances() {
            if let Some(path) = self.glance_next.clone().filter(|_| self.st.glance.is_none()) {
                self.show_glance(Glance { name: path.rsplit('\\').next().unwrap_or(&path).into(), path, size: 0, shows: Shows::Reading, window: self.glance_window });
            }
            return;
        }
        let Some(window) = self.st.glance.as_ref().map(|g| g.window) else { return };
        let front = wins::foreground();
        if front != window && !self.screens.iter().any(|s| s.input == front) {
            return self.close(false);
        }
        if front == window {
            ask(&self.link, window);
        }
        if self.film().is_some_and(|f| f.plays()) {
            self.dirty |= topic::VIEW;
        }
        self.later(Tick::Glance, 400);
    }
    pub fn glance_moved(&mut self) {
        if self.glances() {
            // The list needs a moment to follow the key.
            self.later(Tick::Glance, 45);
        }
    }
    pub fn film(&self) -> Option<Rc<Film>> {
        match self.st.glance.as_ref().map(|g| &g.shows) {
            Some(Shows::Film(f, _) | Shows::Sound(f, ..)) => Some(f.clone()),
            _ => None,
        }
    }
    fn drop_pages(&mut self) {
        self.st.icons.borrow_mut().retain(|k, _| !k.starts_with(PAGE));
    }
    /// It is closed, whoever did it.
    pub fn glance_over(&mut self) {
        keys::GLANCING.store(false, Relaxed);
        self.glance_next = None;
        if self.st.glance.take().is_some() {
            self.drop_pages();
            thread("pdf", pdf::forget);
        }
        self.cancel(Tick::Glance);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_in_any_alphabet() {
        assert_eq!(read("привет\n".as_bytes()).unwrap(), "привет\n");
        assert_eq!(read(b"\xef\xbb\xbfhi").unwrap(), "hi");
        assert_eq!(read(b"\xff\xfe\x3f\x04\x30\x04").unwrap(), "па");
        assert_eq!(read(b"\xfe\xff\x04\x3f\x04\x30").unwrap(), "па");
        // «Привет, мир» as Notepad wrote it for thirty years.
        assert_eq!(read(&[0xcf, 0xf0, 0xe8, 0xe2, 0xe5, 0xf2, 0x2c, 0x20, 0xec, 0xe8, 0xf0]).unwrap(), "Привет, мир");
        // Cut off in the middle of a letter.
        assert_eq!(read(&"да".as_bytes()[..3]).unwrap(), "д");
        assert_eq!(read(b"").unwrap(), "");
    }
    #[test]
    fn programs_are_no_text() {
        assert!(read(b"MZ\x90\0\x03\0\0\0").is_none());
        assert!(read(&[1, 2, 3, 4, 5, 6, 7, 8]).is_none());
    }
    #[test]
    fn what_a_file_is() {
        util::keep_objects();
        let me = file!().replace("crates\\shell\\", "").replace("crates/shell/", "");
        let at = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(matches!(find(&at.join(me).to_string_lossy()), Found::Text(s, false) if s.starts_with("//! A look")));
        assert!(matches!(find(&at.join("src").to_string_lossy()), Found::Folder(1, n, None) if n > 10));
        assert!(matches!(find(&at.join("res/smooth.ico").to_string_lossy()), Found::Picture(..)));
        // There is no archiver next to the tests: `crates/archiver/tests` sees to that part.
        let rar = at.join("../archiver/samples/plain.rar");
        assert!(rar.is_file() && matches!(find(&rar.to_string_lossy()), Found::Other(_)));
    }
}
