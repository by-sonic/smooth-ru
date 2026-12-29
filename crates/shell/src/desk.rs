//! The desktop like on a Mac: programs on tiles, folders of glass, larger icons that stay where they were put, and wallpapers for the day
//! and the evening. Before anything is changed, how it was is written down, so all of it can be undone, also when the program is removed.
use crate::app::{App, Tick};
use crate::jobs::{Link, Msg};
use crate::said;
use crate::state::*;
use crate::views::topic;
use smooth_core::art::{self, Art, Paper};
use smooth_core::color;
use smooth_core::config::Shade;
use smooth_core::desk::{hex, unhex, Grid, Kind, Look, Note, Notes, Wall};
use smooth_core::i18n::tr;
use smooth_core::store;
use smooth_platform::image::Pixels;
use smooth_platform::util::{self, thread};
use smooth_platform::{desktop, wallpaper, wins};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// Folders of glass, to look at: `folder:3478f6:e8d6`.
pub const FOLDER: &str = "folder:";
/// Wallpapers, the day on one side and the evening on the other: `paper:waves`.
pub const PAPER: &str = "paper:";

/// Where our icons, our wallpapers and the notes are.
struct Place(PathBuf);
impl Place {
    fn ours() -> Place {
        Place(util::data_dir().join("desktop"))
    }
    fn notes(&self) -> PathBuf {
        self.0.join("notes.json")
    }
    fn places(&self) -> PathBuf {
        self.0.join("places.json")
    }
    fn papers(&self) -> PathBuf {
        self.0.join("wallpapers")
    }
}
/// Two of these at once would write over each other's notes.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the desktop should look like.
#[derive(Clone, Debug, Default)]
pub struct Wish {
    pub tiles: bool,
    pub folders: bool,
    /// The user wants the shared icons changed as well and will tell Windows so.
    pub admin: bool,
    /// Also undo what was chosen for single folders.
    pub all: bool,
    /// Installed apps by name, for shortcuts that only have a tiny picture.
    pub apps: Vec<(String, String)>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Shared shortcuts that wait for an administrator.
    pub shared: usize,
    /// Those that have one of our tiles.
    pub common: usize,
    /// Names of what could not be changed.
    pub failed: Vec<String>,
}

fn file_name(p: &str) -> &str {
    p.rsplit(['\\', '/']).next().unwrap_or(p)
}
/// Whether an icon is one of our pictures.
fn is_ours(icon: &str) -> bool {
    let n = file_name(icon);
    n.starts_with(desktop::OURS) && n.ends_with(".ico")
}
fn print(b: &[u8]) -> String {
    util::sha256(b)
}
/// A name no icon had before: Windows remembers pictures by theirs.
fn fresh(path: &str) -> String {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static N: AtomicU32 = AtomicU32::new(0);
    let seed = format!("{path}{}{}", util::filetime(), N.fetch_add(1, Relaxed));
    format!("{}{}.ico", desktop::OURS, &print(seed.as_bytes())[..12])
}

/// The work on the desktop, with the notes in hand.
struct Work {
    at: Place,
    notes: Notes,
    /// The icon of an address was changed, which Explorer does not notice by itself.
    unseen: bool,
}
impl Drop for Work {
    fn drop(&mut self) {
        if self.unseen {
            desktop::tell_all();
        }
    }
}
impl Work {
    fn new(at: Place) -> Work {
        let notes = store::load(&at.notes());
        Work { at, notes, unseen: false }
    }
    fn save(&self) -> std::io::Result<()> {
        store::save(&self.at.notes(), &self.notes)
    }
    /// Look after the notes: what was renamed, what is gone, and what somebody has given another icon.
    fn tidy(&mut self, there: &[(PathBuf, Kind)]) {
        for (path, kind) in there {
            let path = path.to_string_lossy();
            if self.notes.icons.iter().any(|n| n.path == path) {
                continue;
            }
            let Some((icon, _)) = desktop::icon(Path::new(&*path), *kind).filter(|i| is_ours(&i.0)) else { continue };
            let Some(i) = self.notes.icons.iter().position(|n| n.ours == file_name(&icon)) else { continue };
            if Path::new(&self.notes.icons[i].path).exists() {
                // A copy. How it was before is not known, but which icon it had is.
                let n = Note { path: path.into_owned(), before: None, after: String::new(), ..self.notes.icons[i].clone() };
                self.notes.icons.push(n);
            } else {
                self.notes.icons[i].path = path.into_owned();
            }
        }
        let gone = |n: &Note| {
            let p = Path::new(&n.path);
            // On a drive that is not plugged in it may still be there.
            !p.exists() && p.parent().is_some_and(|d| d.exists())
        };
        let (drop, keep) = std::mem::take(&mut self.notes.icons).into_iter().partition(gone);
        self.notes.icons = keep;
        for n in drop {
            self.forget(&n);
        }
        for n in &mut self.notes.icons {
            let now = desktop::icon(Path::new(&n.path), n.kind);
            n.left = Path::new(&n.path).exists() && !now.is_some_and(|i| is_ours(&i.0));
        }
    }
    /// Its picture is not needed any more.
    fn forget(&self, n: &Note) {
        if !self.notes.icons.iter().any(|o| o.ours == n.ours && o.path != n.path) {
            let _ = std::fs::remove_file(self.at.0.join(&n.ours));
        }
    }
    /// Give something one of our pictures.
    fn dress(&mut self, path: &Path, kind: Kind, a: &Art, look: Option<Look>, chosen: bool) -> windows::core::Result<()> {
        let name = path.to_string_lossy().into_owned();
        let ours = fresh(&name);
        let file = self.at.0.join(&ours);
        desktop::save_ico(&file, a)?;
        let old = self.notes.icons.iter().position(|n| n.path == name);
        // Somebody else's icon is what it goes back to, even if ours was there before.
        let mut n = match old.map(|i| self.notes.icons.remove(i)) {
            Some(n) if !n.left => {
                let _ = std::fs::remove_file(self.at.0.join(&n.ours));
                n
            }
            _ => {
                let (icon, index) = desktop::icon(path, kind).unwrap_or_default();
                Note { icon, index, before: std::fs::read(desktop::holder(path, kind)).ok().map(|b| hex(&b)), attributes: desktop::attributes(path), ..note(&name, kind) }
            }
        };
        (n.ours, n.look, n.chosen, n.left, n.after) = (ours, look, chosen, false, String::new());
        // Before the change, not after it: whatever happens in between can be undone.
        self.notes.icons.push(n);
        self.save()?;
        if let Err(e) = desktop::give(path, kind, Some((&file.to_string_lossy(), 0))) {
            if let Some(n) = self.notes.icons.pop() {
                self.forget(&n);
            }
            self.save()?;
            return Err(e);
        }
        self.unseen |= kind == Kind::Url;
        let after = std::fs::read(desktop::holder(path, kind)).map(|b| print(&b)).unwrap_or_default();
        if let Some(n) = self.notes.icons.last_mut() {
            n.after = after;
        }
        Ok(self.save()?)
    }
    /// Give it back what it had. The note goes only when that has worked.
    fn undress(&mut self, i: usize) -> windows::core::Result<()> {
        let n = self.notes.icons[i].clone();
        let path = Path::new(&n.path);
        if !n.left && path.exists() {
            let now = std::fs::read(desktop::holder(path, n.kind)).map(|b| print(&b)).unwrap_or_default();
            // Something else in the file may have changed since. Then only the icon goes back.
            if !n.after.is_empty() && now == n.after {
                desktop::restore(path, n.kind, n.before.as_deref().and_then(unhex).as_deref(), n.attributes)?;
            } else {
                desktop::give(path, n.kind, (!n.icon.is_empty()).then_some((&n.icon, n.index)))?;
            }
        }
        self.unseen |= n.kind == Kind::Url;
        self.notes.icons.remove(i);
        self.forget(&n);
        Ok(self.save()?)
    }
}
fn note(path: &str, kind: Kind) -> Note {
    Note { path: path.into(), kind, ours: String::new(), icon: String::new(), index: 0, before: None, after: String::new(), attributes: 0, look: None, chosen: false, left: false }
}

/// Everything on a desktop that can have another icon.
fn things(dir: &Path) -> Vec<(PathBuf, Kind)> {
    let mut v: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| Some((e.path(), desktop::kind(&e.path())?))).collect();
    // What is hidden is not seen on the desktop either.
    v.retain(|t| desktop::attributes(&t.0) & 2 == 0);
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}
fn stem(p: &Path) -> String {
    p.file_stem().map_or(String::new(), |s| s.to_string_lossy().into_owned())
}
fn tile(path: &Path, kind: Kind, apps: &[(String, String)]) -> Option<Art> {
    let own = desktop::picture(path, kind);
    // A tiny picture would be a blur on a large tile. The app of the same name has a better one.
    let better = own.as_ref().is_none_or(|p| p.w < 64).then(|| {
        let name = stem(path).to_lowercase();
        apps.iter().find(|a| a.0.to_lowercase() == name).and_then(|a| smooth_platform::apps::icon(&a.1, 256, false)).filter(|p| p.w >= 64)
    });
    art::tile(&better.flatten().or(own)?.into())
}
fn glass(l: Look) -> Art {
    art::folder(color::rgb(l.colour), l.sign.and_then(|c| desktop::sign(c, 200)).map(Art::from).as_ref())
}
/// Whether a folder has an icon somebody has made for it. One out of a program is only what an installer has left there.
fn has_art(path: &Path) -> bool {
    desktop::icon(path, Kind::Folder).is_some_and(|i| !is_ours(&i.0) && ![".exe", ".dll"].iter().any(|e| i.0.to_lowercase().ends_with(e)))
}

fn arrange(at: Place, own: &[PathBuf], shared: Option<&Path>, w: &Wish) -> Report {
    let _one = alone();
    let mut out = Report::default();
    let mut work = Work::new(at);
    let mine: Vec<_> = own.iter().flat_map(|d| things(d)).collect();
    let common: Vec<_> = shared.map(things).unwrap_or_default().into_iter().filter(|t| t.1.is_shortcut()).collect();
    work.tidy(&[mine.clone(), common.clone()].concat());
    let failed = |out: &mut Report, p: &Path| out.failed.push(stem(p));
    let wanted = |k: Kind| if k.is_shortcut() { w.tiles } else { w.folders };
    let is_common = |n: &Note| shared.is_some_and(|d| Path::new(&n.path).parent() == Some(d));

    // What should not be there any more.
    let odd = |n: &&Note| !is_common(n) && (w.all || !wanted(n.kind) && !n.chosen);
    for p in work.notes.icons.iter().filter(odd).map(|n| n.path.clone()).collect::<Vec<_>>() {
        let i = work.notes.icons.iter().position(|n| n.path == p);
        if i.is_some_and(|i| work.undress(i).is_err()) {
            failed(&mut out, Path::new(&p));
        }
    }
    // What is new.
    for (p, k) in mine.iter().filter(|t| wanted(t.1)) {
        let name = p.to_string_lossy();
        if work.notes.icons.iter().any(|n| n.path == name) || *k == Kind::Folder && has_art(p) {
            continue;
        }
        let (a, look) = if *k == Kind::Folder {
            let l = Look::guess(&p.file_name().unwrap_or_default().to_string_lossy());
            (Some(glass(l)), Some(l))
        } else {
            (tile(p, *k, &w.apps), None)
        };
        // Without a picture there is nothing to put on a tile.
        let Some(a) = a else { continue };
        if work.dress(p, *k, &a, look, false).is_err() {
            failed(&mut out, p);
        }
    }
    // Those everybody sees: one question of Windows for all of them.
    let mut jobs = vec![];
    if w.tiles && !w.all {
        for (p, k) in &common {
            let name = p.to_string_lossy().into_owned();
            if work.notes.icons.iter().any(|n| n.path == name) {
                continue;
            }
            out.shared += 1;
            let Some(a) = w.admin.then(|| tile(p, *k, &w.apps)).flatten() else { continue };
            let ours = fresh(&name);
            let file = work.at.0.join(&ours);
            if desktop::save_ico(&file, &a).is_ok() {
                let (icon, index) = desktop::icon(p, *k).unwrap_or_default();
                work.notes.icons.push(Note { ours, icon, index, ..note(&name, *k) });
                jobs.push((p.clone(), file.to_string_lossy().into_owned(), 0));
            }
        }
    } else {
        let back: Vec<Note> = work.notes.icons.iter().filter(|n| is_common(n)).cloned().collect();
        out.shared = back.iter().filter(|n| !n.left).count();
        if w.admin || back.iter().all(|n| n.left) {
            jobs.extend(back.iter().filter(|n| !n.left).map(|n| (PathBuf::from(&n.path), n.icon.clone(), n.index)));
        }
    }
    if !jobs.is_empty() {
        let _ = work.save();
        desktop::ask_admin(&jobs, &work.at.0.join("shared.txt"));
    }
    // Whether it was allowed shows in the icons themselves.
    let (mut left, mut keep) = (0, vec![]);
    for n in std::mem::take(&mut work.notes.icons) {
        let ours = !is_common(&n) || desktop::icon(Path::new(&n.path), n.kind).is_some_and(|i| is_ours(&i.0));
        if ours {
            left += usize::from(is_common(&n));
            keep.push(n);
        } else {
            let _ = std::fs::remove_file(work.at.0.join(&n.ours));
        }
    }
    work.notes.icons = keep;
    if !jobs.is_empty() {
        out.shared = if w.tiles && !w.all { common.len().saturating_sub(left) } else { left };
    }
    out.common = left;
    let _ = work.save();
    out
}

/// Make the desktop look as it should. Quick if it does already.
pub fn apply(link: &Link, w: Wish) {
    let link = link.clone();
    thread("desk", move || {
        let own: Vec<PathBuf> = desktop::own().into_iter().collect();
        let r = arrange(Place::ours(), &own, desktop::shared().as_deref(), &w);
        link.send(Msg::Desk(r));
    });
}
/// Give one folder a look, or take ours away. It need not be on the desktop.
fn choose(at: Place, path: &Path, look: Option<Look>) -> windows::core::Result<()> {
    let _one = alone();
    let mut work = Work::new(at);
    work.tidy(&[(path.to_path_buf(), Kind::Folder)]);
    match look {
        Some(l) => work.dress(path, Kind::Folder, &glass(l), Some(l), true),
        None => {
            let name = path.to_string_lossy();
            let i = work.notes.icons.iter().position(|n| n.path == name);
            i.map_or(Ok(()), |i| work.undress(i))
        }
    }
}
/// Which look of ours a folder has.
pub fn look_of(path: &str) -> Option<Look> {
    let (icon, _) = desktop::icon(Path::new(path), Kind::Folder).filter(|i| is_ours(&i.0))?;
    let notes: Notes = store::load(&Place::ours().notes());
    notes.icons.iter().find(|n| n.ours == file_name(&icon))?.look
}

/// Pictures of what there is to choose from.
pub fn picture(key: &str) -> Option<Pixels> {
    if let Some(l) = key.strip_prefix(FOLDER) {
        return Some(glass(Look::parse(l)?).into());
    }
    crate::papers::preview(Paper::find(key.strip_prefix(PAPER)?)?)
}

// The size of the icons.

/// Another size, in pixels, with every icon in the column and row it was in. 0: as it was before us.
fn resize(at: Place, px: i32) -> bool {
    let _one = alone();
    let mut work = Work::new(at);
    let Some(now) = desktop::grid() else { return false };
    let to = match (px, &work.notes.size) {
        (0, None) => return true,
        (0, Some(was)) => was.icon,
        (px, None) => {
            work.notes.size = Some(now.clone());
            if work.save().is_err() {
                return false;
            }
            px
        }
        (px, _) => px,
    };
    if to != now.icon {
        if !desktop::resize(to) {
            return false;
        }
        settle(&now, 6);
    }
    if px == 0 {
        work.notes.size = None;
        let _ = work.save();
    }
    true
}
/// Bring the icons back to the places they had, as soon as Explorer has finished moving them.
fn settle(was: &Grid, tries: u32) {
    for _ in 0..tries {
        std::thread::sleep(Duration::from_millis(250));
        let Some(now) = desktop::grid() else { return };
        let back = now.back_to(was);
        if back.is_empty() || !desktop::place(&back) {
            return;
        }
    }
}

// Where they are.

/// The screens there are. With others, icons have other places.
fn screens() -> String {
    let mut v: Vec<String> = util::monitors().iter().map(|m| format!("{}x{}{:+}{:+}*{}", m.w, m.h, m.x, m.y, (m.scale * 100.0) as i32)).collect();
    v.sort();
    v.join(" ")
}
/// Ask Explorer, but do not wait for it longer than that.
fn grid_within(ms: u64) -> Option<Grid> {
    let (tx, rx) = channel();
    thread("grid", move || drop(tx.send(desktop::grid())));
    rx.recv_timeout(Duration::from_millis(ms)).ok().flatten().filter(|g| !g.spots.is_empty())
}
type Places = BTreeMap<String, Grid>;
/// Explorer has only just put the icons where it remembers them, and it knows nothing of the room our bar takes.
const NEW: i64 = 180;

impl App {
    fn wish(&self) -> Wish {
        let d = &self.st.cfg.desktop;
        Wish { tiles: d.tiles, folders: d.folders, apps: self.st.apps.iter().map(|a| (a.name.clone(), a.id.clone())).collect(), ..Wish::default() }
    }
    /// Look whether everything on the desktop is as it should be: at the start, and when something new is there.
    pub fn desk(&mut self) {
        let d = &self.st.cfg.desktop;
        if !self.run.trial && (d.tiles || d.folders) {
            self.desk_watch();
            apply(&self.link, self.wish());
        }
    }
    fn desk_watch(&mut self) {
        if !std::mem::replace(&mut self.st.desk.watched, true) {
            desktop::watch(self.link.post(|()| Msg::DeskChanged));
        }
    }
    fn desk_with(&mut self, w: Wish) {
        if !self.run.trial {
            self.desk_watch();
            self.st.desk.busy = true;
            apply(&self.link, w);
        }
        self.dirty |= topic::VIEW;
    }
    pub fn desk_done(&mut self, r: Report) {
        let told = std::mem::take(&mut self.st.desk.busy);
        (self.st.desk.shared, self.st.desk.common) = (r.shared, r.common);
        if told && !r.failed.is_empty() {
            let names = r.failed.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
            self.say(said("Some icons could not be changed", "Не все значки удалось сменить"), &names);
        }
        self.dirty |= topic::VIEW;
    }
    pub fn desk_act(&mut self, a: DeskAct) {
        match a {
            DeskAct::Tiles(on) => {
                self.set(|c| c.desktop.tiles = on);
                // Turning them off is as good a reason to ask as turning them on for everybody.
                self.desk_with(Wish { admin: !on && self.st.desk.common > 0, ..self.wish() });
            }
            DeskAct::Folders(on) => {
                self.set(|c| c.desktop.folders = on);
                self.desk_with(self.wish());
            }
            DeskAct::Shared => {
                self.desk_with(Wish { admin: true, ..self.wish() });
            }
            DeskAct::Size(px) => {
                self.set(|c| c.desktop.icon = px);
                self.size_icons(px);
            }
            DeskAct::Paper(p) => {
                self.set(|c| c.desktop.paper = p.map_or(String::new(), |p| p.id().into()));
                (self.st.desk.hung, self.st.desk.chosen, self.st.desk.again) = (None, true, 0);
                match p {
                    Some(_) => self.paper(),
                    None => self.take_down(),
                }
            }
            DeskAct::OwnPaper => {
                let link = self.link.clone();
                thread("pick", move || {
                    if let Some(p) = crate::pick::picture() {
                        link.send(Msg::OwnPaper(p));
                    }
                });
            }
            DeskAct::Look(path, look) => {
                if let Some(g) = &mut self.st.glance {
                    g.set_look(look);
                }
                // The old picture of it is no good any more.
                self.st.icons.borrow_mut().remove(&path);
                let link = self.link.clone();
                thread("desk", move || {
                    if let Err(e) = choose(Place::ours(), Path::new(&path), look) {
                        link.send(Msg::Trouble(said("The folder could not be changed", "Папку не удалось изменить").into(), e.message()));
                    }
                });
            }
            DeskAct::Back => {
                self.set(|c| {
                    let d = &mut c.desktop;
                    (d.tiles, d.folders, d.icon) = (false, false, 0);
                    d.paper.clear();
                });
                self.st.desk.hung = None;
                self.size_icons(0);
                self.take_down();
                self.desk_with(Wish { all: true, admin: true, ..Wish::default() });
            }
        }
        self.dirty |= topic::VIEW;
    }
    fn size_icons(&mut self, px: i32) {
        if self.run.trial {
            return;
        }
        let link = self.link.clone();
        thread("desk", move || {
            resize(Place::ours(), px);
            // From now on these are the places to come back to.
            link.send(Msg::Settled);
        });
    }

    // Places.

    /// Before our bar takes its room: where is everything? Waits a moment, because afterwards it is too late to ask.
    pub fn places_before(&mut self) {
        self.screens_were = screens();
        if self.run.trial || !self.st.cfg.desktop.places {
            return;
        }
        let mut known: Places = store::load(&Place::ours().places());
        let known = known.remove(&screens());
        let just = desktop::explorer_age().is_some_and(|s| s < NEW);
        // While Windows is starting only what is known counts, and Explorer has no time to answer.
        self.places = if just { known.or_else(|| grid_within(500)) } else { grid_within(500).or(known) };
        self.unsettled(1500, if just { 3 } else { 1 });
    }
    /// Explorer will move icons, or has done so. Until they are back, no place is worth remembering.
    fn unsettled(&mut self, ms: u64, looks: u32) {
        self.settling = looks;
        self.later(Tick::Places, ms);
    }
    /// Another resolution, or another screen? Then the icons have other places, too.
    pub fn places_new_screens(&mut self) {
        let now = screens();
        if self.screens_were != now {
            self.screens_were.clone_from(&now);
            if !self.run.trial && self.st.cfg.desktop.places {
                let mut known: Places = store::load(&Place::ours().places());
                self.places = known.remove(&now);
                self.unsettled(1200, 2);
            }
        }
    }
    /// A new Explorer has put them somewhere.
    pub fn places_new_explorer(&mut self) {
        if !self.run.trial && self.st.cfg.desktop.places {
            self.unsettled(4000, 2);
        }
    }
    /// Put them back, and look again whether they stay.
    pub fn places_tick(&mut self) {
        if self.settling == 0 {
            return;
        }
        self.settling -= 1;
        let Some(was) = self.places.clone() else {
            self.settling = 0;
            return self.places_note();
        };
        let (link, last) = (self.link.clone(), self.settling == 0);
        thread("places", move || {
            settle(&was, 1);
            if last {
                link.send(Msg::Settled);
            }
        });
        if !last {
            self.later(Tick::Places, 3000);
        }
    }
    /// The desktop was in front and is not any more: somebody may have moved an icon.
    pub fn places_note(&mut self) {
        if self.run.trial || !self.st.cfg.desktop.places || self.settling > 0 {
            return;
        }
        let link = self.link.clone();
        thread("places", move || {
            let (before, now) = (screens(), desktop::grid());
            // The screen may be changing at this very moment.
            if let Some(g) = now.filter(|g| !g.spots.is_empty() && before == screens()) {
                link.send(Msg::Places(before, g));
            }
        });
    }
    pub fn places_are(&mut self, key: String, g: Grid) {
        if self.settling > 0 || self.places.as_ref() == Some(&g) {
            return;
        }
        self.places = Some(g.clone());
        thread("places", move || {
            let _one = alone();
            let file = Place::ours().places();
            let mut all: Places = store::load(&file);
            all.insert(key, g);
            let _ = store::save(&file, &all);
        });
    }
    /// Is the desktop in front now?
    pub fn desk_front(&mut self) {
        let on = wins::desktop_in_front();
        if std::mem::replace(&mut self.on_desk, on) && !on {
            self.places_note();
        }
    }
    /// The room for icons changes once more when the bar leaves. They should not notice. Waits for it.
    pub fn places_after(places: Option<Grid>) {
        let Some(was) = places else { return };
        let (tx, rx) = channel();
        thread("places", move || {
            settle(&was, 3);
            let _ = tx.send(());
        });
        let _ = rx.recv_timeout(Duration::from_millis(1500));
    }
    /// Where they are at the end.
    pub fn places_last(&self) -> Option<Grid> {
        (!self.run.trial && self.st.cfg.desktop.places && self.settling == 0).then(|| grid_within(500)).flatten()
    }

    // Wallpapers.

    fn evening(&self) -> bool {
        match self.st.cfg.desktop.shade {
            Shade::Auto => is_evening(self.st.now),
            Shade::Light => false,
            Shade::Dark => true,
        }
    }
    /// Hang up the wallpaper that is due now, if it is not there already.
    pub fn paper(&mut self) {
        let Some(p) = Paper::find(&self.st.cfg.desktop.paper).filter(|_| !self.run.trial) else { return };
        let dark = self.evening();
        if self.st.desk.hung == Some((p, dark)) {
            return;
        }
        let chosen = std::mem::take(&mut self.st.desk.chosen);
        if !chosen && util::now() < self.st.desk.again {
            return;
        }
        self.st.desk.hung = Some((p, dark));
        let link = self.link.clone();
        thread("paper", move || {
            // Somebody has chosen another one since, in the settings of Windows.
            if !chosen && Work::new(Place::ours()).notes.wall.is_some() && !hangs(&Place::ours()) {
                return link.send(Msg::PaperGone);
            }
            let r = hang(&Place::ours(), p, dark, &link);
            let there = r.is_ok();
            link.send(Msg::PaperHangs(r));
            // The other half as well: in the evening there may be no connection.
            if there {
                let _ = crate::papers::get(&Place::ours().papers(), p, !dark, &link);
                link.send(Msg::PaperHangs(Ok(())));
            }
        });
    }
    pub fn paper_hangs(&mut self, r: Result<(), String>) {
        self.st.desk.comes = None;
        if let Err(why) = r {
            // The one before it stays. In a while there may be a connection.
            let told = self.st.desk.again > 0;
            (self.st.desk.hung, self.st.desk.again) = (None, util::now() + 900);
            if !told {
                self.say(said("The wallpaper could not be fetched", "Обои не скачались"), &why);
            }
        } else {
            self.st.desk.again = 0;
        }
        self.dirty |= topic::VIEW;
    }
    /// The wallpaper has changed. Was it us?
    pub fn paper_changed(&mut self) {
        if self.st.cfg.desktop.paper.is_empty() || self.run.trial {
            return;
        }
        let link = self.link.clone();
        thread("paper", move || {
            // Ours may be on its way.
            let _one = alone();
            if Work::new(Place::ours()).notes.wall.is_some() && !hangs(&Place::ours()) {
                link.send(Msg::PaperGone);
            }
        });
    }
    /// Somebody has another one now. That is not to be undone, neither tonight nor later.
    pub fn paper_gone(&mut self) {
        self.st.desk.hung = None;
        self.set(|c| c.desktop.paper.clear());
        thread("paper", || {
            let _one = alone();
            let mut w = Work::new(Place::ours());
            w.notes.wall = None;
            let _ = w.save();
            let _ = std::fs::remove_dir_all(w.at.papers());
        });
        self.dirty |= topic::VIEW;
    }
    pub fn own_paper(&mut self, path: String) {
        self.st.desk.hung = None;
        self.set(|c| c.desktop.paper.clear());
        if !self.run.trial {
            let link = self.link.clone();
            thread("paper", move || {
                if !hang_own(Place::ours(), &path) {
                    link.send(Msg::Trouble(tr("Wallpaper").into(), tr("That did not work").into()));
                }
            });
        }
        self.dirty |= topic::VIEW;
    }
    fn take_down(&self) {
        if !self.run.trial {
            thread("paper", || {
                take_down(Place::ours());
            });
        }
    }
}

/// From seven in the evening to seven in the morning.
fn is_evening(local: i64) -> bool {
    !(7..19).contains(&(local.rem_euclid(86400) / 3600))
}
/// Is it still the wallpaper that was chosen here?
fn hangs(at: &Place) -> bool {
    let own = Work::new(Place(at.0.clone())).notes.wall.as_ref().map_or(String::new(), |w| w.own.clone());
    matches!(wallpaper::current(0, 0), wallpaper::Picture::File(f) if Path::new(&f).starts_with(at.papers()) || !own.is_empty() && f.eq_ignore_ascii_case(&own))
}
/// Hang up a picture of the user's.
fn hang_own(at: Place, path: &str) -> bool {
    let _one = alone();
    let mut work = Work::new(at);
    let was = work.notes.wall.take().unwrap_or_else(wallpaper::remember);
    work.notes.wall = Some(Wall { own: path.into(), ..was });
    work.save().is_ok() && wallpaper::fill(path)
}
fn hang(at: &Place, p: Paper, dark: bool, link: &Link) -> Result<(), String> {
    // Before anybody else has to wait: this can take a while.
    let file = crate::papers::get(&at.papers(), p, dark, link)?;
    let _one = alone();
    let mut work = Work::new(Place(at.0.clone()));
    let was = work.notes.wall.take().unwrap_or_else(wallpaper::remember);
    work.notes.wall = Some(Wall { own: String::new(), ..was });
    work.save().map_err(|e| e.to_string())?;
    if !wallpaper::fill(&file.to_string_lossy()) {
        return Err(tr("That did not work").into());
    }
    crate::papers::tidy(&at.papers());
    Ok(())
}
fn take_down(at: Place) -> Option<()> {
    let _one = alone();
    let mut work = Work::new(at);
    let was = work.notes.wall.take()?;
    if hangs(&work.at) {
        wallpaper::give_back(&was);
    }
    work.save().ok()?;
    let _ = std::fs::remove_dir_all(work.at.papers());
    Some(())
}

/// Undo everything, when the program is removed. Waits until it is done.
pub fn forget() {
    let own: Vec<PathBuf> = desktop::own().into_iter().collect();
    if !Place::ours().0.exists() {
        return;
    }
    resize(Place::ours(), 0);
    take_down(Place::ours());
    let r = arrange(Place::ours(), &own, desktop::shared().as_deref(), &Wish { all: true, admin: true, ..Wish::default() });
    if r.failed.is_empty() && r.shared == 0 {
        let _ = std::fs::remove_dir_all(Place::ours().0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_platform::apps;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            util::keep_objects();
            let d = std::env::temp_dir().join(format!("smooth-dress-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(d.join("desk")).unwrap();
            Dir(d)
        }
        fn at(&self) -> Place {
            Place(self.0.join("ours"))
        }
        fn desk(&self) -> PathBuf {
            self.0.join("desk")
        }
        fn run(&self, w: &Wish) -> Report {
            arrange(self.at(), &[self.desk()], None, w)
        }
        fn icons(&self) -> usize {
            std::fs::read_dir(self.at().0).into_iter().flatten().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "ico")).count()
        }
        /// Everything there is, byte for byte.
        fn all(&self) -> Vec<(PathBuf, u32, Vec<u8>)> {
            fn walk(d: &Path, out: &mut Vec<(PathBuf, u32, Vec<u8>)>) {
                for e in std::fs::read_dir(d).unwrap().flatten() {
                    let p = e.path();
                    out.push((p.clone(), desktop::attributes(&p), if p.is_dir() { vec![] } else { std::fs::read(&p).unwrap() }));
                    if p.is_dir() {
                        walk(&p, out);
                    }
                }
            }
            let mut v = vec![];
            walk(&self.desk(), &mut v);
            v.sort();
            v
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn windows() -> String {
        std::env::var("SystemRoot").unwrap()
    }
    fn furnish(d: &Dir) {
        let k = d.desk();
        apps::write_link(&k.join("Терминал.lnk"), &format!(r"{}\System32\cmd.exe", windows()), "/k", "").unwrap();
        std::fs::write(k.join("Игра.url"), format!("[InternetShortcut]\r\nURL=steam://rungameid/1\r\nIconFile={}\\explorer.exe\r\nIconIndex=0\r\n", windows())).unwrap();
        std::fs::write(k.join("note.txt"), "hello").unwrap();
        for f in ["Музыка", "разное", "мой"] {
            std::fs::create_dir(k.join(f)).unwrap();
        }
        // Somebody has drawn an icon for this one.
        desktop::save_ico(&d.0.join("own.ico"), &glass(Look::guess("x"))).unwrap();
        desktop::give(&k.join("мой"), Kind::Folder, Some((&d.0.join("own.ico").to_string_lossy(), 0))).unwrap();
    }
    const BOTH: Wish = Wish { tiles: true, folders: true, admin: false, all: false, apps: vec![] };
    fn ours(p: &Path) -> bool {
        desktop::icon(p, desktop::kind(p).unwrap()).is_some_and(|i| is_ours(&i.0) && Path::new(&i.0).is_file())
    }

    #[test]
    fn all_of_it_comes_back() {
        let d = Dir::new("back");
        furnish(&d);
        let before = d.all();
        assert_eq!(d.run(&BOTH), Report::default());
        let k = d.desk();
        for n in ["Терминал.lnk", "Игра.url", "Музыка", "разное"] {
            assert!(ours(&k.join(n)), "{n}");
        }
        assert!(!ours(&k.join("мой")), "somebody has drawn that one");
        assert_eq!(d.icons(), 4);
        // Once more changes nothing.
        let (then, notes) = (d.all(), std::fs::read(d.at().notes()).unwrap());
        d.run(&BOTH);
        assert!(d.all() == then && std::fs::read(d.at().notes()).unwrap() == notes);
        // Only the folders go back, then the rest.
        d.run(&Wish { folders: false, ..BOTH });
        assert!(ours(&k.join("Игра.url")) && !ours(&k.join("Музыка")));
        d.run(&Wish::default());
        assert!(d.all() == before);
        assert_eq!(d.icons(), 0);
    }
    #[test]
    fn renamed_copied_and_deleted() {
        let d = Dir::new("renamed");
        furnish(&d);
        d.run(&BOTH);
        let k = d.desk();
        std::fs::rename(k.join("Терминал.lnk"), k.join("Консоль.lnk")).unwrap();
        std::fs::copy(k.join("Консоль.lnk"), k.join("Копия.lnk")).unwrap();
        std::fs::remove_file(k.join("Игра.url")).unwrap();
        d.run(&BOTH);
        assert_eq!(d.icons(), 3, "the picture of the game is gone");
        d.run(&Wish::default());
        for n in ["Консоль.lnk", "Копия.lnk"] {
            assert_eq!(desktop::icon(&k.join(n), Kind::Link), None, "{n}");
        }
        assert_eq!(d.icons(), 0);
    }
    #[test]
    fn what_somebody_chose_since_stays() {
        let d = Dir::new("chose");
        furnish(&d);
        d.run(&BOTH);
        let (link, own) = (d.desk().join("Терминал.lnk"), d.0.join("own.ico").to_string_lossy().into_owned());
        desktop::give(&link, Kind::Link, Some((&own, 0))).unwrap();
        d.run(&BOTH);
        assert_eq!(desktop::icon(&link, Kind::Link), Some((own.clone(), 0)), "not ours to change");
        d.run(&Wish::default());
        assert_eq!(desktop::icon(&link, Kind::Link), Some((own, 0)));
    }
    #[test]
    fn a_folder_gets_the_look_it_was_given() {
        let d = Dir::new("look");
        furnish(&d);
        let before = d.all();
        let f = d.desk().join("мой");
        let looks = [Look { colour: 0x2fb673, sign: Some('\u{E734}') }, Look { colour: 0xe5484d, sign: None }];
        for l in looks {
            choose(d.at(), &f, Some(l)).unwrap();
            assert!(ours(&f));
            assert_eq!(d.icons(), 1, "the one before is not kept");
        }
        // It stays when the others are left alone, and goes with everything.
        d.run(&Wish::default());
        assert!(ours(&f));
        d.run(&Wish { all: true, ..Wish::default() });
        assert!(d.all() == before);
        choose(d.at(), &f, Some(looks[0])).unwrap();
        choose(d.at(), &f, None).unwrap();
        assert!(d.all() == before);
        choose(d.at(), &f, None).unwrap();
    }
    #[test]
    fn a_crash_in_between_can_be_undone() {
        let d = Dir::new("crash");
        furnish(&d);
        let f = d.desk().join("Музыка");
        d.run(&BOTH);
        // As if it had ended before it could write down what it has made of the files.
        let mut n: Notes = store::load(&d.at().notes());
        n.icons.iter_mut().for_each(|n| n.after.clear());
        store::save(&d.at().notes(), &n).unwrap();
        d.run(&Wish::default());
        assert_eq!(desktop::icon(&f, Kind::Folder), None);
        assert_eq!(desktop::icon(&d.desk().join("Игра.url"), Kind::Url), Some((format!(r"{}\explorer.exe", windows()), 0)));
    }
    #[test]
    fn a_file_that_must_not_be_written_is_named() {
        let d = Dir::new("read-only");
        furnish(&d);
        let f = d.desk().join("Терминал.lnk");
        let mut p = std::fs::metadata(&f).unwrap().permissions();
        p.set_readonly(true);
        std::fs::set_permissions(&f, p.clone()).unwrap();
        let r = d.run(&BOTH);
        assert_eq!(r.failed, ["Терминал"]);
        assert!(!ours(&f) && ours(&d.desk().join("Музыка")), "the others are not held up");
        assert_eq!(d.icons(), 3);
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(false);
        std::fs::set_permissions(&f, p).unwrap();
    }
    #[test]
    fn shared_ones_wait_for_an_answer() {
        let d = Dir::new("shared");
        let common = d.0.join("common");
        std::fs::create_dir(&common).unwrap();
        let link = common.join("All.lnk");
        apps::write_link(&link, &format!(r"{}\explorer.exe", windows()), "", "").unwrap();
        let before = std::fs::read(&link).unwrap();
        let r = arrange(d.at(), &[d.desk()], Some(&common), &BOTH);
        assert_eq!((r.shared, r.failed.len()), (1, 0));
        assert_eq!(std::fs::read(&link).unwrap(), before);
        assert_eq!(arrange(d.at(), &[d.desk()], Some(&common), &Wish::default()).shared, 0);
    }
    #[test]
    fn day_and_evening() {
        for (h, e) in [(0, true), (6, true), (7, false), (12, false), (18, false), (19, true), (23, true)] {
            assert_eq!(is_evening(86400 * 20000 + h * 3600 + 59), e, "{h}");
        }
    }
    #[test]
    fn pictures_to_choose_from() {
        util::keep_objects();
        for p in Paper::ALL {
            assert!(picture(&format!("{PAPER}{}", p.id())).is_some());
        }
        assert!(picture("folder:3478f6:e8d6").is_some());
        assert!(picture("folder:?").is_none() && picture("paper:none").is_none());
    }
}
