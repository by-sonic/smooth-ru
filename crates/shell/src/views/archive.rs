//! An archive that is open, and the few things to decide before a new one is made.
use crate::archives::{kind, Making, Row, Shelf, Stage};
use crate::said;
use crate::state::*;
use crate::ui::*;
use smooth_core::i18n::{plural, tr};
use smooth_core::{rect, Rect};
use smooth_pack::{Effort, Format};

pub const W: f32 = 760.0;
pub const H: f32 = 560.0;
pub const PACK: (f32, f32) = (480.0, 432.0);
const PAD: f32 = 22.0;
const ROW: f32 = 40.0;

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, 18.0);
    let Some(x) = &st.archive else { return };
    let mut head = a.cut_top(44.0);
    a.cut_top(12.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::Close);
    ui.picture(&IconRef::File(x.at.to_string_lossy().into_owned()), head.cut_left(38.0).center(36.0, 36.0));
    head.cut_left(12.0);
    let name = x.at.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    ui.text(&name, rect(head.x, head.y, head.w, 24.0), 16.0, 600, c.text);
    let sub = match &x.stage {
        Stage::Open(s) => format!("{} · {} · {}", kind(&s.kind), plural(s.files, "file", "files"), bytes(s.size)),
        _ => String::new(),
    };
    ui.text(&sub, rect(head.x, head.y + 24.0, head.w, 18.0), 12.0, 400, c.dim);
    if let Some(again) = x.ask {
        return ask(ui, a, again);
    }
    match &x.stage {
        Stage::Reading => match crate::tool::comes() {
            Some(part) => comes(ui, a, part),
            None => ui.center(said("Reading…", "Читаю…"), a, 13.0, 400, c.faint),
        },
        Stage::Again(why) => {
            let mut a = a.center(a.w, 136.0);
            ui.empty(a.cut_top(88.0), g::STASH, said("It does not open yet", "Пока не открывается"), why);
            let again = said("Try again", "Повторить");
            let w = ui.p.measure(again, 13.0, 600) + 44.0;
            ui.button(a.cut_bottom(36.0).center(w, 36.0), None, again, Kind::Primary, Act::ArchiveAgain);
        }
        Stage::Failed(why) => ui.empty(a, g::STASH, said("It does not open", "Не открывается"), why),
        Stage::Open(s) => open(ui, a, s, &x.at),
    }
}
/// Only the first time.
fn comes(ui: &mut Ui, a: Rect, part: f32) {
    let c = ui.c;
    let mut a = a.center(300.0, 118.0);
    let r = a.cut_top(52.0);
    ui.p.ring(r.cx(), r.cy(), 21.0, 4.0, part, c.accent, c.track);
    ui.p.icon(g::DOWNLOAD, r, 16.0, c.dim);
    a.cut_top(14.0);
    ui.center(said("Fetching the archiver", "Загружаю архиватор"), a.cut_top(24.0), 14.0, 600, c.text);
    ui.center(said("This happens once", "Это нужно один раз"), a.cut_top(20.0), 12.0, 400, c.faint);
}
fn ask(ui: &mut Ui, a: Rect, again: bool) {
    let c = ui.c;
    let mut q = a.center(300.0, 190.0);
    ui.p.icon(g::LOCK, q.cut_top(40.0), 28.0, c.dim);
    ui.center(said("It needs a password", "Нужен пароль"), q.cut_top(30.0), 15.0, 600, c.text);
    let hint = if again { said("That was not it, try another one", "Этот не подошёл, попробуйте другой") } else { "" };
    ui.center(hint, q.cut_top(22.0), 12.5, 400, c.bad);
    q.cut_top(6.0);
    ui.field(q.cut_top(40.0), Field::Secret, tr("Password"), Some(g::KEY), 14.0);
    q.cut_top(12.0);
    ui.button(q.cut_top(36.0), None, tr("Open"), Kind::Primary, Act::Submit(Field::Secret));
}
fn open(ui: &mut Ui, mut a: Rect, s: &Shelf, at: &std::path::Path) {
    let (st, c) = (ui.st, ui.c);
    let mut bar = a.cut_top(38.0);
    a.cut_top(8.0);
    if !s.folder.is_empty() {
        let up = s.folder.rsplit_once('/').map_or("", |p| p.0);
        let b = bar.cut_left(38.0);
        ui.p.fill(b, 12.0, c.well);
        ui.p.icon(g::BACK, b, 14.0, c.dim);
        ui.spot(b, tr("Back"), 12.0, Act::ArchiveFolder(up.into()));
        bar.cut_left(8.0);
        let w = (ui.p.measure(&s.folder, 13.0, 600) + 8.0).min(bar.w * 0.5);
        ui.text(&s.folder, bar.cut_left(w), 13.0, 600, c.text);
        bar.cut_left(8.0);
    }
    ui.field(bar, Field::Archive, said("Find in the archive", "Найти в архиве"), Some(g::SEARCH), 13.5);
    let mut foot = a.cut_bottom(38.0);
    a.cut_bottom(10.0);
    let all = said("Extract", "Распаковать");
    let w = ui.p.measure(all, 13.0, 600) + 44.0;
    ui.button(foot.cut_right(w), None, all, Kind::Primary, Act::TakeOut(None, false));
    foot.cut_right(8.0);
    let other = said("Another folder…", "В другую папку…");
    let w = ui.p.measure(other, 13.0, 600) + 34.0;
    ui.button(foot.cut_right(w), None, other, Kind::Normal, Act::TakeOut(None, true));
    foot.cut_right(12.0);
    let to = at.parent().map_or(String::new(), |p| p.to_string_lossy().into_owned());
    ui.text(&format!("{} {to}", said("To:", "Куда:")), foot, 12.0, 400, c.faint);
    if s.rows.is_empty() {
        let q = st.draft(Field::Archive);
        return if q.trim().is_empty() { ui.empty(a, g::FOLDER, said("Nothing in here", "Здесь пусто"), "") } else { ui.empty(a, g::SEARCH, tr("Nothing found"), q) };
    }
    ui.out.body = Some((a, s.rows.len() as f32 * ROW));
}
/// Files in an archive have no picture of their own: they get the one of their kind.
pub fn picture(r: &Row) -> IconRef {
    let end = r.name.rsplit_once('.').map_or("", |e| e.1);
    IconRef::File(if r.folder { crate::icons::KIND.into() } else { format!("{}.{}", crate::icons::KIND, end.to_lowercase()) })
}
pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(Stage::Open(s)) = st.archive.as_ref().filter(|x| x.ask.is_none()).map(|x| &x.stage) else { return };
    let mut a = ui.p.area();
    let finding = !st.draft(Field::Archive).trim().is_empty();
    for x in &s.rows {
        let row = a.cut_top(ROW);
        let act = match x.entry {
            Some(i) => Act::PeekInto(i),
            None => Act::ArchiveFolder(x.path.clone()),
        };
        ui.spot(row.inset(0.0, 1.0), &x.name, 10.0, act).detail = bytes(x.size);
        let mut r = row.inset(10.0, 0.0);
        let b = r.cut_right(30.0).center(28.0, 28.0);
        let label = format!("{} {}", said("Extract", "Распаковать"), x.name);
        ui.spot(b, &label, 14.0, Act::TakeOut(Some(x.path.clone()), false)).tip = Some(label.clone());
        if !ui.p.sees(row) {
            continue;
        }
        ui.p.icon(g::DOWNLOAD, b, 13.0, c.dim);
        r.cut_right(6.0);
        ui.right(&bytes(x.size), r.cut_right(80.0), 12.5, 400, c.dim);
        let when = x.time.map_or(String::new(), |t| {
            let d = smooth_core::date::Date::of(smooth_platform::util::to_local(t));
            format!("{:02}.{:02}.{}", d.d, d.m, d.y)
        });
        ui.right(&when, r.cut_right(92.0), 12.0, 400, c.faint);
        r.cut_right(10.0);
        ui.picture(&picture(x), r.cut_left(24.0).center(22.0, 22.0));
        r.cut_left(10.0);
        if finding && x.path != x.name {
            // Where it is, or two of one name could not be told apart.
            ui.text(&x.name, rect(r.x, r.y + 3.0, r.w, 18.0), 13.0, 400, c.text);
            ui.text(x.path.rsplit_once('/').map_or("", |p| p.0), rect(r.x, r.y + 20.0, r.w, 15.0), 11.0, 400, c.faint);
        } else {
            ui.text(&x.name, r, 13.0, if x.folder { 600 } else { 400 }, c.text);
        }
    }
}

pub fn pack(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, 18.0);
    let Some(m) = &st.making else { return };
    let mut head = a.cut_top(34.0);
    a.cut_top(6.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::Close);
    ui.text(said("New archive", "Новый архив"), head, 18.0, 600, c.text);
    ui.text(&chosen(m), a.cut_top(20.0), 12.5, 400, c.dim);
    a.cut_top(12.0);
    let mut name = a.cut_top(40.0);
    let end = format!(".{}", m.format.ending());
    ui.text(&end, name.cut_right(ui.p.measure(&end, 14.0, 600) + 6.0), 14.0, 600, c.dim);
    name.cut_right(8.0);
    ui.field(name, Field::ArchiveName, said("Name", "Название"), None, 14.0);
    a.cut_top(16.0);
    let formats = [(Format::Zip, "ZIP"), (Format::Seven, "7z")].map(|(f, l)| (l.to_string(), m.format == f, Act::PackAs(f, m.effort)));
    ui.segments(a.cut_top(38.0), &formats);
    let why = match m.format {
        Format::Zip => said("Opens on every computer and phone", "Откроется на любом компьютере и телефоне"),
        Format::Seven => said("Smaller, but needs a program that knows it", "Меньше, но нужна программа, которая его знает"),
    };
    ui.text(why, a.cut_top(24.0), 12.0, 400, c.faint);
    a.cut_top(8.0);
    let efforts = [(Effort::Fast, said("Fast", "Быстро")), (Effort::Usual, said("Usual", "Обычно")), (Effort::Small, said("Smallest", "Сильнее"))];
    ui.segments(a.cut_top(38.0), &efforts.map(|(e, l)| (l.to_string(), m.effort == e, Act::PackAs(m.format, e))));
    a.cut_top(16.0);
    ui.field(a.cut_top(40.0), Field::Secret, said("Password, if you want one", "Пароль, если нужен"), Some(g::KEY), 14.0);
    let hint = match m.format {
        _ if st.draft(Field::Secret).is_empty() => "",
        Format::Zip => said("Names of files stay readable. 7z hides them too", "Имена файлов останутся видны. 7z прячет и их"),
        Format::Seven => said("Without it nobody can read even the names", "Без него не прочитать даже имена файлов"),
    };
    ui.text(hint, a.cut_top(24.0), 12.0, 400, c.faint);
    ui.button(a.cut_bottom(40.0), None, said("Compress", "Сжать"), Kind::Primary, Act::Pack);
}
fn chosen(m: &Making) -> String {
    let name = |p: &std::path::Path| p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    match &m.what[..] {
        [one] => name(one),
        [one, rest @ ..] => format!("{} {} {}", name(one), said("and", "и ещё"), rest.len()),
        [] => String::new(),
    }
}
