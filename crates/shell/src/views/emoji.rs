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
/// The buttons that lead to a part.
const JUMPS: f32 = 34.0;

/// What is shown, each part with its name.
pub fn shown(st: &State) -> Vec<(&'static str, Vec<&'static Emoji>)> {
    let can = |e: &&'static Emoji| !st.no_sign.borrow().contains(e.sign);
    let query = st.draft(Field::Clips).trim();
    if !query.is_empty() {
        let found: Vec<_> = find(query, &st.emoji).into_iter().filter(can).collect();
        return if found.is_empty() { vec![] } else { vec![("", found)] };
    }
    let recent: Vec<_> = st.emoji.recent().into_iter().filter(can).collect();
    let recent = (!recent.is_empty()).then(|| (tr("Recent"), recent));
    recent.into_iter().chain(parts().iter().map(|p| (p.name(), p.all.iter().filter(can).collect()))).collect()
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
        let sign = toned(e.sign, st.emoji.tone);
        ui.p.emoji(&sign, rect(foot.x, foot.y - 4.0, 28.0, 28.0), 19.0);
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
            ui.p.emoji(face(p.id), r, 17.0);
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
    let mut n = 0;
    for (name, all) in shown(st) {
        if !name.is_empty() {
            ui.text(name, a.cut_top(HEAD).inset(6.0, 0.0), 12.0, 600, c.faint);
        }
        for row in all.chunks(COLS) {
            for (e, r) in row.iter().zip(a.cut_top(CELL).columns(COLS, 0.0)) {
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
                    ui.p.emoji(&toned(e.sign, st.emoji.tone), q, SIGN);
                }
                n += 1;
            }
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
    fn what_windows_cannot_draw_is_left_out() {
        let st = state();
        let all: usize = sizes(&st).iter().sum();
        st.no_sign.borrow_mut().insert("🔥");
        assert_eq!(sizes(&st).iter().sum::<usize>(), all - 1);
    }
}
