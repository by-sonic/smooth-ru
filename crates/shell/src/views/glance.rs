//! A look at a file: its name, and as much of what is in it as fits.
use crate::glance::{Glance, Shows, COLUMN, LETTER, PAGE};
use crate::said;
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::MONO;
use smooth_compose::{Align, TextStyle};
use smooth_core::desk::{signs, Look, COLOURS};
use smooth_core::i18n::{plural, tr};
use smooth_core::{rect, Rect};

const HEAD: f32 = 52.0;
const PAD: f32 = 16.0;
/// Under a film: play, how far it is, how long it takes.
const BAR: f32 = 52.0;
const PAPER: f32 = 720.0;
const GAP: f32 = 12.0;
const ROW: f32 = 34.0;
/// One of the signs a folder can have.
const CELL: f32 = 40.0;

/// The largest `w` × `h` may get without being larger than it is.
fn fit(size: (u32, u32), most: (f32, f32)) -> (f32, f32) {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let k = (most.0 / w).min(most.1 / h).min(1.0);
    (w * k, h * k)
}
pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let most = ((ctx.w * 0.8).min(1500.0), (ctx.h * 0.82).min(1100.0));
    let Some(g) = &st.glance else { return (420.0, 200.0) };
    let around = |s: (u32, u32), extra: f32| {
        let (w, h) = fit(s, (most.0 - PAD * 2.0, most.1 - HEAD - PAD - extra));
        ((w + PAD * 2.0).max(420.0), (h + HEAD + PAD + extra).max(240.0))
    };
    match &g.shows {
        Shows::Picture(_, s) => around(*s, 0.0),
        Shows::Film(_, s) => around(if s.0 == 0 { (1280, 720) } else { *s }, BAR),
        Shows::Text(l, _) => ((COLUMN + PAD * 2.0 + 24.0).min(most.0), (l.iter().map(|l| l.1).sum::<f32>() + HEAD + PAD * 2.0 + 16.0).clamp(200.0, most.1)),
        Shows::Pages(..) => ((PAPER + PAD * 2.0).min(most.0), most.1),
        Shows::Shelf(s) => (560.0, (s.rows.len() as f32 * ROW + HEAD + PAD).clamp(220.0, most.1.min(620.0))),
        Shows::Sound(..) => (460.0, HEAD + 120.0 + BAR),
        Shows::Folder(..) => (460.0, HEAD + 154.0 + 44.0 + 2.0 * CELL + 58.0 + PAD),
        Shows::Reading | Shows::Other(_) => (420.0, HEAD + 170.0),
    }
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(g) = &st.glance else { return };
    let mut a = ui.p.area();
    let mut head = a.cut_top(HEAD).inset(PAD, 0.0);
    ui.icon_button(head.cut_right(32.0).center(30.0, 30.0), g::CLOSE, tr("Close"), Act::Close);
    let open = tr("Open");
    let w = ui.p.measure(open, 13.0, 600) + 28.0;
    head.cut_right(6.0);
    ui.button(head.cut_right(w).center(w, 30.0), None, open, Kind::Normal, Act::Url(g.path.clone()));
    head.cut_right(10.0);
    let small = head.cut_left(26.0).center(24.0, 24.0);
    let dressed = match &g.shows {
        Shows::Folder(_, _, Some(l)) => st.icon(&format!("{}{}", crate::desk::FOLDER, l.key())),
        _ => None,
    };
    match dressed {
        Some(b) => ui.p.image_fit(&b, small, 1.0),
        None => ui.picture(&IconRef::File(g.path.clone()), small),
    }
    head.cut_left(10.0);
    let sub = about(g);
    let two = !sub.is_empty();
    ui.text(&g.name, if two { rect(head.x, head.y + 7.0, head.w, 20.0) } else { head }, 13.5, 600, c.text);
    ui.text(&sub, rect(head.x, head.y + 27.0, head.w, 16.0), 11.5, 400, c.dim);
    let mut a = rect(a.x + PAD, a.y, a.w - PAD * 2.0, a.h - PAD);
    match &g.shows {
        Shows::Reading => ui.center(said("Reading…", "Читаю…"), a, 13.0, 400, c.faint),
        Shows::Picture(b, s) => {
            let (w, h) = fit(*s, (a.w, a.h));
            ui.p.image(b, a.center(w, h), 10.0, 1.0);
        }
        Shows::Film(f, s) => {
            let bar = a.cut_bottom(BAR);
            let (w, h) = fit(if s.0 == 0 { (1280, 720) } else { *s }, (a.w, a.h));
            let r = a.center(w, h);
            ui.p.fill(r, 10.0, smooth_core::color::Color::BLACK);
            ui.out.film = Some(r);
            // A click on the picture is the largest button there is.
            ui.spot(r, said("Play or pause", "Пуск и пауза"), 10.0, Act::FilmToggle).glow = None;
            player(ui, bar, f);
        }
        Shows::Sound(f, cover, title) => {
            let bar = a.cut_bottom(BAR);
            let r = a.cut_left(110.0).center(96.0, 96.0);
            match cover {
                Some(b) => ui.p.image(b, r, 14.0, 1.0),
                None => ui.p.icon(g::HEADPHONES, r, 34.0, c.dim),
            }
            a.cut_left(12.0);
            let (song, by) = title.split_once('\n').unwrap_or((title, ""));
            ui.text(if song.is_empty() { &g.name } else { song }, rect(a.x, a.cy() - 24.0, a.w, 24.0), 16.0, 600, c.text);
            ui.text(by, rect(a.x, a.cy() + 2.0, a.w, 20.0), 13.0, 400, c.dim);
            player(ui, bar, f);
        }
        Shows::Text(l, _) => {
            ui.card(a);
            ui.out.body = Some((a.inset(8.0, 8.0), l.iter().map(|l| l.1).sum::<f32>() + 8.0));
        }
        Shows::Pages(_, s) => ui.out.body = Some((a, s.iter().map(|s| paper(*s, a.w) + GAP).sum())),
        Shows::Shelf(s) if s.rows.is_empty() => ui.empty(a, g::STASH, said("Nothing in here", "Здесь пусто"), ""),
        Shows::Shelf(s) => ui.out.body = Some((a, s.rows.len() as f32 * ROW)),
        Shows::Folder(folders, files, look) => {
            let r = a.cut_top(118.0).center(108.0, 108.0);
            match look.and_then(|l| st.icon(&format!("{}{}", crate::desk::FOLDER, l.key()))) {
                Some(b) => ui.p.image_fit(&b, r, 1.0),
                None => ui.picture(&IconRef::File(g.path.clone()), r.center(80.0, 80.0)),
            }
            ui.center(&format!("{} · {}", plural(*folders, "folder", "folders"), plural(*files, "file", "files")), a.cut_top(28.0), 13.0, 400, c.dim);
            a.cut_top(8.0);
            folder(ui, a, &g.path, &g.name, *look);
        }
        Shows::Other(b) => {
            let r = a.cut_top(116.0);
            match b {
                Some(b) => ui.p.image_fit(b, r.center(110.0, 110.0), 1.0),
                None => ui.picture(&IconRef::File(g.path.clone()), r.center(76.0, 76.0)),
            }
            ui.center(said("There is no preview for this kind", "Для таких файлов просмотра нет"), a.cut_top(28.0), 12.5, 400, c.faint);
        }
    }
}
/// The colours and the signs a folder can have. A click is all it takes.
fn folder(ui: &mut Ui, mut a: Rect, path: &str, name: &str, look: Option<Look>) {
    let c = ui.c;
    // Without a look of ours it begins with what its name suggests.
    let now = look.unwrap_or_else(|| Look::guess(name));
    let act = |l: Look| Act::Desk(DeskAct::Look(path.into(), Some(l)));
    for (n, (col, r)) in COLOURS.into_iter().zip(a.cut_top(44.0).columns(COLOURS.len(), 0.0)).enumerate() {
        let r = r.center(32.0, 32.0);
        let on = look.is_some_and(|l| l.colour == col);
        if on {
            ui.p.ring(r.cx(), r.cy(), 15.0, 2.0, 1.0, c.text, c.text);
        }
        ui.p.circle(r.cx(), r.cy(), 12.0, smooth_core::color::rgb(col));
        let what = format!("{} {}", said("Colour", "Цвет"), n + 1);
        ui.spot(r, &what, 16.0, act(Look { colour: col, ..now })).role = Role::Radio(on);
    }
    let all: Vec<Option<char>> = std::iter::once(None).chain(signs().map(Some)).collect();
    let across = all.len().div_ceil(2);
    for row in all.chunks(across) {
        for (s, r) in row.iter().zip(a.cut_top(CELL).columns(across, 0.0)) {
            let r = r.center(34.0, 34.0);
            let on = look.is_some_and(|l| l.sign == *s);
            if on {
                ui.p.fill(r, 10.0, c.card);
                ui.p.stroke(r, 10.0, 1.5, c.accent);
            }
            match s {
                Some(s) => ui.p.icon(*s, r, 16.0, if on { c.text } else { c.dim }),
                None => ui.p.fill(r.center(12.0, 2.0), 1.0, c.dim),
            }
            let what = s.map_or(said("No sign", "Без знака").into(), |s| format!("{} {:X}", said("Sign", "Знак"), s as u32));
            ui.spot(r, &what, 10.0, act(Look { sign: *s, ..now })).role = Role::Radio(on);
        }
    }
    let foot = a.cut_bottom(34.0);
    if look.is_some() {
        let label = said("As it was", "Вернуть как было");
        let w = ui.p.measure(label, 13.0, 600) + 32.0;
        ui.button(foot.center(w, 32.0), None, label, Kind::Normal, Act::Desk(DeskAct::Look(path.into(), None)));
    } else {
        ui.center(said("Choose a colour or a sign", "Выберите цвет или знак"), foot, 12.5, 400, c.faint);
    }
}
/// What kind of thing it is, in a few words.
fn about(g: &Glance) -> String {
    let kind = g.name.rsplit_once('.').map_or(String::new(), |e| e.1.to_uppercase());
    let what = match &g.shows {
        Shows::Picture(_, (w, h)) | Shows::Film(_, (w, h)) if *w > 0 => format!("{w} × {h}"),
        Shows::Pages(n, _) => plural(*n as u64, "page", "pages"),
        Shows::Shelf(s) => plural(s.files, "file", "files"),
        Shows::Text(_, true) => said("the beginning", "начало").into(),
        _ => String::new(),
    };
    let size = if g.size > 0 { bytes(g.size) } else { String::new() };
    [if matches!(g.shows, Shows::Folder(..)) { said("Folder", "Папка").into() } else { kind }, what, size].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}
fn clock(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
fn player(ui: &mut Ui, r: Rect, f: &smooth_compose::film::Film) {
    let c = ui.c;
    let (at, all) = f.time();
    let mut r = rect(r.x, r.y + 10.0, r.w, r.h - 10.0);
    let b = r.cut_left(40.0).center(38.0, 38.0);
    let plays = f.plays();
    ui.p.circle(b.cx(), b.cy(), 18.0, c.accent);
    ui.p.icon(if plays { g::PAUSE } else { g::PLAY }, b, 15.0, c.on_accent);
    ui.spot(b, if plays { tr("Pause") } else { tr("Play") }, 19.0, Act::FilmToggle);
    r.cut_left(10.0);
    ui.right(&clock(all), r.cut_right(58.0), 12.0, 400, c.dim);
    ui.text(&clock(at), r.cut_left(58.0), 12.0, 400, c.dim);
    let part = if all > 0.0 { (at / all) as f32 } else { 0.0 };
    ui.slider(r.center(r.w - 12.0, 14.0), part, None, said("Position", "Позиция"), Slide::Film);
}
/// How high a page is when it is as wide as there is room.
fn paper(s: (f32, f32), w: f32) -> f32 {
    (w * s.1 / s.0).min(w * 4.0).ceil()
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(g) = &st.glance else { return };
    let mut a = ui.p.area();
    match &g.shows {
        Shows::Text(l, _) => {
            for (s, h) in l {
                let r = a.cut_top(*h);
                if ui.p.sees(r) {
                    ui.p.text(s, rect(r.x + 8.0, r.y, COLUMN, *h + 1.0), TextStyle { size: LETTER, weight: MONO, align: Align::Left, color: c.text, wrap: true });
                }
            }
        }
        Shows::Pages(_, s) => {
            for (n, s) in s.iter().enumerate() {
                let r = a.cut_top(paper(*s, a.w));
                a.cut_top(GAP);
                if ui.p.sees(r) {
                    ui.p.fill(r, 6.0, smooth_core::color::Color::WHITE);
                    // Twice as fine as it is large: letters are small.
                    if let Some(b) = st.icon(&format!("{PAGE}{n}:{}:{}", (r.w * 2.0) as u32, g.path)) {
                        ui.p.image(&b, r, 6.0, 1.0);
                    }
                }
            }
        }
        Shows::Shelf(s) => {
            for x in &s.rows {
                let mut r = a.cut_top(ROW);
                if ui.p.sees(r) {
                    ui.right(&bytes(x.size), r.cut_right(80.0), 12.0, 400, c.dim);
                    ui.picture(&super::archive::picture(x), r.cut_left(24.0).center(20.0, 20.0));
                    r.cut_left(8.0);
                    ui.text(&x.name, r, 13.0, if x.folder { 600 } else { 400 }, c.text);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nothing_is_blown_up() {
        assert_eq!(fit((100, 50), (1000.0, 1000.0)), (100.0, 50.0));
        assert_eq!(fit((4000, 2000), (1000.0, 1000.0)), (1000.0, 500.0));
        assert_eq!(fit((1000, 4000), (1000.0, 1000.0)), (250.0, 1000.0));
        assert_eq!(fit((0, 0), (10.0, 10.0)), (1.0, 1.0));
    }
    #[test]
    fn time_of_a_film() {
        assert_eq!([clock(0.0), clock(65.4), clock(3725.0), clock(-1.0)], ["0:00", "1:05", "1:02:05", "0:00"].map(String::from));
    }
}
