//! The emoji next to what was copied: those used last, then all of them in their parts, or those that fit what was typed.
use crate::said;
use crate::state::*;
use crate::ui::*;
use smooth_core::emoji::{find, parts, toned, Emoji, TONES};
use smooth_core::i18n::tr;
use smooth_core::{rect, Rect};

pub const COLS: usize = 14;
const CELL: f32 = 50.0;
const HEAD: f32 = 28.0;
const SIGN: f32 = 27.0;
const FACE: f32 = 17.0;
/// The buttons that lead to a part.
const JUMPS: f32 = 34.0;

/// So many rows can be seen at once, and as many above and below are made ready for whoever scrolls on.
const PAGE: usize = 8;

/// What is shown, each part with its name.
pub fn shown(st: &State) -> Vec<(&'static str, Vec<&'static Emoji>)> {
    let query = st.draft(Field::Clips).trim();
    if query.is_empty() {
        return all(st);
    }
    let found: Vec<_> = find(query, &st.emoji).into_iter().filter(|e| !st.no_sign.borrow().contains(e.sign)).collect();
    if found.is_empty() {
        vec![]
    } else {
        vec![("", found)]
    }
}
fn all(st: &State) -> Vec<(&'static str, Vec<&'static Emoji>)> {
    let can = |e: &&'static Emoji| !st.no_sign.borrow().contains(e.sign);
    let recent: Vec<_> = st.emoji.recent().into_iter().filter(can).collect();
    let recent = (!recent.is_empty()).then(|| (tr("Recent"), recent));
    recent.into_iter().chain(parts().iter().map(|p| (p.name(), p.all.iter().filter(can).collect()))).collect()
}
/// The emoji that are there as soon as somebody looks at them, as they are drawn.
pub fn first_page(st: &State) -> Vec<String> {
    let rows = all(st).into_iter().flat_map(|p| p.1.chunks(COLS).map(<[_]>::to_vec).collect::<Vec<_>>());
    rows.take(PAGE).flatten().map(|e| toned(e.sign, st.emoji.tone)).chain(parts().iter().map(|p| face(p.id).into())).collect()
}
/// Have their pictures made before they are needed.
pub fn prepare(st: &State, scale: f32) {
    let faces = parts().len();
    let page = first_page(st);
    let (signs, buttons) = page.split_at(page.len() - faces);
    for (all, size) in [(signs, SIGN), (buttons, FACE)] {
        all.iter().for_each(|s| drop(st.icon(&crate::icons::sign(s, size * scale))));
    }
}
/// How many there are in each part, for the arrow keys.
pub fn sizes(st: &State) -> Vec<usize> {
    shown(st).iter().map(|p| p.1.len()).collect()
}
pub fn chosen(st: &State) -> Option<&'static Emoji> {
    shown(st).into_iter().flat_map(|p| p.1).nth(st.selected)
}
fn part_height((name, all): &(&str, Vec<&Emoji>)) -> f32 {
    let head = if name.is_empty() { 0.0 } else { HEAD };
    head + all.len().div_ceil(COLS) as f32 * CELL
}
/// How far down part `n` begins, and which of all emoji is its first.
pub fn begins(st: &State, n: usize) -> (f32, usize) {
    let all = shown(st);
    let recent = all.len() - parts().len().min(all.len());
    let before = &all[..(n + recent).min(all.len())];
    (before.iter().map(part_height).sum(), before.iter().map(|p| p.1.len()).sum())
}

pub fn draw(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let mut foot = a.cut_bottom(20.0);
    a.cut_bottom(12.0);
    if let Some(e) = chosen(st) {
        // The picture from the list, only smaller: another one would come too late when the arrow keys go fast.
        if let Some(b) = st.icon(&crate::icons::sign(&toned(e.sign, st.emoji.tone), SIGN * ui.p.scale)) {
            ui.p.image_fit(&b, rect(foot.x, foot.y - 4.0, 28.0, 28.0), 1.0);
        }
        foot.cut_left(36.0);
        let words = e.name();
        // The words it is found by, for the next time.
        let w = (ui.p.measure(words, 12.5, 400) + 8.0).min(foot.w * 0.42);
        ui.text(words, foot.cut_left(w), 12.5, 400, c.dim);
        foot.cut_left(14.0);
    }
    let mut keys = vec![("Enter", tr("Paste")), ("Ctrl + Enter", tr("Only copy")), ("Esc", tr("Close"))];
    if chosen(st).is_some_and(Emoji::skin) {
        keys.insert(2, ("Shift + F10", said("Skin colour", "Цвет кожи")));
    }
    // At the right end, so that they stay where they are when the name changes.
    let wide = |k: &(&str, &str)| ui.p.measure(k.0, 11.0, 600) + 12.0 + 7.0 + ui.p.measure(k.1, 11.5, 400) + 16.0;
    while keys.len() > 1 && keys.iter().map(wide).sum::<f32>() > foot.w {
        keys.pop();
    }
    let all: f32 = keys.iter().map(wide).sum();
    foot.cut_left(foot.w - all);
    for (key, what) in keys {
        let k = foot.cut_left(ui.p.measure(key, 11.0, 600) + 12.0);
        ui.plate(k, 6.0, c.track);
        ui.center(key, k, 11.0, 600, c.dim);
        foot.cut_left(7.0);
        ui.text(what, foot.cut_left(ui.p.measure(what, 11.5, 400) + 16.0), 11.5, 400, c.faint);
    }

    let all = shown(st);
    if all.is_empty() {
        return ui.empty(a, g::SEARCH, tr("Nothing found"), st.draft(Field::Clips));
    }
    if st.draft(Field::Clips).trim().is_empty() {
        let row = a.cut_top(JUMPS);
        a.cut_top(6.0);
        for (n, (p, r)) in parts().iter().zip(row.columns(parts().len(), 6.0)).enumerate() {
            ui.plate(r, 10.0, c.well);
            ui.sign(face(p.id), r, FACE);
            ui.spot(r, p.name(), 10.0, Act::EmojiPart(n)).tip = Some(p.name().into());
        }
    }
    ui.out.body = Some((a, all.iter().map(part_height).sum()));
}
/// The one that stands for its part.
fn face(id: &str) -> &'static str {
    match id {
        "smileys" => "😀",
        "people" => "👋",
        "nature" => "🐻",
        "food" => "🍔",
        "activity" => "⚽",
        "travel" => "🚗",
        "objects" => "💡",
        _ => "❤️",
    }
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    let (mut n, mut row, mut seen, mut ready) = (0, 0, (usize::MAX, 0), true);
    let mut later: Vec<(usize, &Emoji)> = vec![];
    for (name, all) in shown(st) {
        if !name.is_empty() {
            ui.text(name, a.cut_top(HEAD).inset(6.0, 0.0), 12.0, 600, c.faint);
        }
        for line in all.chunks(COLS) {
            for (e, r) in line.iter().zip(a.cut_top(CELL).columns(COLS, 0.0)) {
                let q = r.center(r.w.min(CELL) - 3.0, CELL - 3.0);
                let on = n == st.selected;
                if on {
                    ui.out.ring = Some((q, 12.0));
                }
                let s = ui.spot(q, e.name(), 12.0, Act::Emoji(e.sign));
                s.role = Role::Radio(on);
                if e.skin() {
                    s.alt = Act::Open(What::Menu(Menu::Tone(e.sign)));
                }
                if ui.p.sees(q) {
                    ready &= ui.sign(&toned(e.sign, st.emoji.tone), q, SIGN);
                    seen = (seen.0.min(row), seen.1.max(row));
                } else {
                    later.push((row, e));
                }
                n += 1;
            }
            row += 1;
        }
    }
    // Those in sight come first.
    if ready {
        for (_, e) in later.into_iter().filter(|(r, _)| *r + PAGE >= seen.0 && *r <= seen.1 + PAGE) {
            drop(st.icon(&crate::icons::sign(&toned(e.sign, st.emoji.tone), SIGN * ui.p.scale)));
        }
    }
}

pub fn tone_name(t: u8) -> &'static str {
    [said("Yellow", "Жёлтый"), said("Light", "Светлый"), said("Rather light", "Светловатый"), said("Medium", "Средний"), said("Rather dark", "Темноватый"), said("Dark", "Тёмный")]
        [t.min(TONES) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::edit::TextBox;
    use smooth_core::emoji::RECENT;
    fn state() -> State {
        State::new(Default::default(), smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None })
    }
    #[test]
    fn a_button_leads_to_its_part() {
        let mut st = state();
        assert_eq!((begins(&st, 0), sizes(&st).len()), ((0.0, 0), 8));
        let first = parts()[0].all.len();
        assert_eq!(begins(&st, 1), (HEAD + first.div_ceil(COLS) as f32 * CELL, first));
        // Those used last come before all others.
        st.emoji.learn("🔥");
        assert_eq!((begins(&st, 0), begins(&st, 1).1), ((HEAD + CELL, 1), first + 1));
        assert_eq!(chosen(&st).map(|e| e.sign), Some("🔥"));
        assert!(RECENT.is_multiple_of(COLS), "whole rows");
    }
    #[test]
    fn the_first_page_is_ready_before_somebody_looks() {
        let mut st = state();
        st.emoji.learn("🔥");
        prepare(&st, 1.5);
        let wanted = st.wanted.borrow().clone();
        // One row of those used last, seven more, and the eight buttons.
        assert_eq!(wanted.len(), 1 + 7 * COLS + 8);
        assert!(wanted.contains("sign:40.5:🔥") && wanted.contains("sign:25.5:🐻"));
        // What is being looked for makes no difference to what stays.
        st.drafts.insert(Field::Clips, TextBox { text: "рак".into(), ..Default::default() });
        assert_eq!(first_page(&st).len(), 1 + 7 * COLS + 8);
    }
    #[test]
    fn what_windows_cannot_draw_is_left_out() {
        let st = state();
        let all: usize = sizes(&st).iter().sum();
        st.no_sign.borrow_mut().insert("🔥");
        assert_eq!(sizes(&st).iter().sum::<usize>(), all - 1);
    }
}
