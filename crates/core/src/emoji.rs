//! Every emoji with the words people look for it by, in Russian and English, and which of them have been used.
use crate::i18n::language_code;
use crate::search::plain;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// `# id  English  Русский` for each part, and below it a line for each emoji: itself, its Russian words, its English ones.
const ALL: &str = include_str!("emoji.txt");

pub struct Emoji {
    pub sign: &'static str,
    ru: &'static str,
    en: &'static str,
    /// Both, small and without accents, with a space in front of each word.
    words: String,
}
impl Emoji {
    /// What it is called, in the language on the screen.
    pub fn name(&self) -> &'static str {
        if language_code().starts_with("ru") {
            self.ru
        } else {
            self.en
        }
    }
    /// Whether it can have another colour of the skin.
    pub fn skin(&self) -> bool {
        let mut c = self.sign.chars().filter(|c| *c != '\u{fe0f}');
        // Of those put together only a person with a thing in the hand.
        c.next().is_some_and(modifies) && !self.sign.contains(['\u{2764}', '\u{1f91d}'])
    }
}
pub struct Part {
    pub id: &'static str,
    en: &'static str,
    ru: &'static str,
    pub all: Vec<Emoji>,
}
impl Part {
    pub fn name(&self) -> &'static str {
        if language_code().starts_with("ru") {
            self.ru
        } else {
            self.en
        }
    }
}

/// All of them in their parts.
pub fn parts() -> &'static [Part] {
    static PARTS: OnceLock<Vec<Part>> = OnceLock::new();
    PARTS.get_or_init(|| {
        let mut out: Vec<Part> = vec![];
        for line in ALL.lines() {
            let mut f = line.trim_start_matches("# ").split('\t');
            let (a, b, c) = (f.next().unwrap_or(""), f.next().unwrap_or(""), f.next().unwrap_or(""));
            if line.starts_with("# ") {
                out.push(Part { id: a, en: b, ru: c, all: vec![] });
            } else if let Some(p) = out.last_mut() {
                let words = [b, c].iter().flat_map(|t| t.split_whitespace()).fold(String::new(), |s, w| s + " " + &plain(w));
                p.all.push(Emoji { sign: a, ru: b, en: c, words });
            }
        }
        out
    })
}
pub fn known(sign: &str) -> Option<&'static Emoji> {
    let bare = without_tone(sign);
    parts().iter().flat_map(|p| &p.all).find(|e| e.sign == bare)
}

/// Those that fit what was typed: every word of it begins one of theirs. The most used come first, then those where it is the
/// first word, so that `сердце` brings the red heart before the cat with hearts for eyes.
pub fn find(query: &str, used: &Used) -> Vec<&'static Emoji> {
    // Somebody may also have pasted one.
    if let Some(e) = known(query.trim()) {
        return vec![e];
    }
    let words: Vec<String> = query.split_whitespace().map(|w| format!(" {}", plain(w))).collect();
    if words.is_empty() {
        return vec![];
    }
    let mut found: Vec<(i64, usize, &Emoji)> = vec![];
    for (n, e) in parts().iter().flat_map(|p| &p.all).enumerate() {
        let Some(at) = words.iter().map(|w| place(&e.words, w)).collect::<Option<Vec<usize>>>() else { continue };
        let whole = words.iter().all(|w| e.words.split_whitespace().any(|x| x == w.trim_start()));
        let score = at.iter().sum::<usize>() as i64 * 10 - whole as i64 * 15 - used.weight(e.sign) as i64 * 8;
        found.push((score, n, e));
    }
    found.sort_by_key(|f| (f.0, f.1));
    found.into_iter().map(|f| f.2).collect()
}
/// Which of the words of an emoji begins like this, counted within its language.
fn place(all: &str, word: &str) -> Option<usize> {
    let at = all.find(word)?;
    let latin = |w: &&str| w.is_ascii();
    let before: Vec<&str> = all[..at].split_whitespace().collect();
    let mine = word.is_ascii();
    Some(before.iter().filter(|w| latin(w) == mine).count())
}

/// The five colours a skin can have, from light to dark. 0 is the yellow of all of them.
pub const TONES: u8 = 5;
fn without_tone(sign: &str) -> String {
    sign.chars().filter(|c| !matches!(c, '\u{1f3fb}'..='\u{1f3ff}')).collect()
}
/// The same with another colour of the skin.
pub fn toned(sign: &str, tone: u8) -> String {
    let bare = without_tone(sign);
    let Some(t) = (1..=TONES).contains(&tone).then(|| char::from_u32(0x1f3fa + tone as u32)).flatten() else { return bare };
    if !known(&bare).is_some_and(|e| e.skin()) {
        return bare;
    }
    let mut out = String::new();
    let mut c = bare.chars();
    out.extend(c.next());
    out.push(t);
    // The colour takes the place of the sign that says to show it as a picture.
    out.extend(c.skip_while(|c| *c == '\u{fe0f}'));
    out
}
/// `Emoji_Modifier_Base` of Unicode.
fn modifies(c: char) -> bool {
    matches!(c as u32,
        0x261d | 0x26f9 | 0x270a..=0x270d | 0x1f385 | 0x1f3c2..=0x1f3c4 | 0x1f3c7 | 0x1f3ca..=0x1f3cc | 0x1f442 | 0x1f443 | 0x1f446..=0x1f450 | 0x1f466..=0x1f478
        | 0x1f47c | 0x1f481..=0x1f483 | 0x1f485..=0x1f487 | 0x1f4aa | 0x1f574 | 0x1f575 | 0x1f57a | 0x1f590 | 0x1f595 | 0x1f596 | 0x1f645..=0x1f647
        | 0x1f64b..=0x1f64f | 0x1f6a3 | 0x1f6b4..=0x1f6b6 | 0x1f6c0 | 0x1f6cc | 0x1f90c | 0x1f90f | 0x1f918..=0x1f91f | 0x1f926 | 0x1f930..=0x1f939 | 0x1f93d | 0x1f93e
        | 0x1f977 | 0x1f9b5 | 0x1f9b6 | 0x1f9b8 | 0x1f9b9 | 0x1f9bb | 0x1f9cd..=0x1f9cf | 0x1f9d1..=0x1f9dd | 0x1fac3..=0x1fac5 | 0x1faf0..=0x1faf8)
        // Families and couples have one for each of them.
        && !matches!(c as u32, 0x1f46a..=0x1f46d | 0x1f46f)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
}
/// Where a key leads from the one at `at`. `parts`: how many there are in each part, which begins with a row of its own.
pub fn step(parts: &[usize], cols: usize, at: usize, to: Step) -> usize {
    // Each row: its first, and how many there are in it.
    let mut rows: Vec<(usize, usize)> = vec![];
    let mut first = 0;
    for n in parts {
        rows.extend((0..n.div_ceil(cols)).map(|r| (first + r * cols, cols.min(n - r * cols))));
        first += n;
    }
    let Some(row) = rows.iter().position(|r| (r.0..r.0 + r.1).contains(&at)) else { return 0 };
    let column = at - rows[row].0;
    let go = |by: isize| {
        let r = rows[(row as isize + by).clamp(0, rows.len() as isize - 1) as usize];
        r.0 + column.min(r.1 - 1)
    };
    match to {
        Step::Left => at.saturating_sub(1),
        Step::Right => (at + 1).min(first - 1),
        Step::Up => go(-1),
        Step::Down => go(1),
        Step::PageUp => go(-6),
        Step::PageDown => go(6),
    }
}

/// Which were used, the last one first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Used {
    pub signs: Vec<(String, u32)>,
    /// The colour of the skin that was chosen last.
    pub tone: u8,
}
/// So many are remembered, two rows of them.
pub const RECENT: usize = 28;
impl Used {
    pub fn learn(&mut self, sign: &str) {
        let bare = without_tone(sign);
        if known(&bare).is_none() {
            return;
        }
        let times = self.signs.iter().position(|s| s.0 == bare).map_or(0, |i| self.signs.remove(i).1);
        self.signs.insert(0, (bare, times.saturating_add(1)));
        self.signs.truncate(RECENT);
    }
    fn weight(&self, sign: &str) -> u32 {
        self.signs.iter().find(|s| s.0 == sign).map_or(0, |s| s.1.min(5))
    }
    /// As they are shown.
    pub fn recent(&self) -> Vec<&'static Emoji> {
        self.signs.iter().filter_map(|s| known(&s.0)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn first(q: &str) -> &'static str {
        find(q, &Used::default()).first().map_or("", |e| e.sign)
    }
    #[test]
    fn all_of_them_are_there_once_and_have_words() {
        let all: Vec<&Emoji> = parts().iter().flat_map(|p| &p.all).collect();
        assert!(all.len() > 1300 && parts().len() == 8);
        let mut seen = std::collections::HashSet::new();
        for e in all {
            assert!(seen.insert(e.sign), "{} twice", e.sign);
            assert!(!e.ru.is_empty() && !e.en.is_empty() && e.en.is_ascii() && !e.ru.chars().any(|c| c.is_ascii_alphabetic()), "{}: {} / {}", e.sign, e.ru, e.en);
        }
    }
    #[test]
    fn they_are_found_by_what_people_call_them() {
        for (q, sign) in [
            ("сердце", "❤️"),
            ("Сердц", "❤️"),
            ("heart", "❤️"),
            ("лайк", "👍"),
            ("огонь", "🔥"),
            ("ржу", "🤣"),
            ("спасибо", "🙏"),
            ("ракета", "🚀"),
            ("елка", "🌲"),
            ("пицца", "🍕"),
            ("party", "🥳"),
            ("tada", "🎉"),
            ("разбитое сердце", "💔"),
            ("галочка", "✅"),
            ("ok", "👌"),
            ("хз", "🤷"),
            ("🔥", "🔥"),
        ] {
            assert_eq!(first(q), sign, "{q}: {:?}", find(q, &Used::default()).iter().take(5).map(|e| e.sign).collect::<Vec<_>>());
        }
        assert!(find("ъъъ", &Used::default()).is_empty() && find("  ", &Used::default()).is_empty());
        assert!(find("кот", &Used::default()).len() >= 10);
    }
    #[test]
    fn what_is_used_comes_first() {
        let mut u = Used::default();
        (0..3).for_each(|_| u.learn("💙"));
        u.learn("🔥");
        assert_eq!(u.recent().iter().map(|e| e.sign).collect::<Vec<_>>(), ["🔥", "💙"]);
        assert_eq!(find("сердце", &u)[0].sign, "💙");
        u.learn("nonsense");
        parts()[2].all.iter().for_each(|e| u.learn(e.sign));
        assert_eq!(u.signs.len(), RECENT);
    }
    #[test]
    fn the_arrows_go_from_part_to_part() {
        // 3 in one row, then 7 in two, five next to each other.
        let go = |at, to| step(&[3, 7], 5, at, to);
        assert_eq!([go(0, Step::Left), go(2, Step::Right), go(9, Step::Right)], [0, 3, 9]);
        assert_eq!([go(1, Step::Down), go(7, Step::Down), go(8, Step::Up), go(6, Step::Up)], [4, 9, 3, 2], "a short row gives its last");
        assert_eq!([go(9, Step::PageUp), go(0, Step::PageDown), go(9, Step::Down), go(1, Step::Up)], [1, 8, 9, 1]);
        assert_eq!((step(&[], 5, 3, Step::Down), step(&[2], 5, 9, Step::Up)), (0, 0));
    }
    #[test]
    fn hands_come_in_other_colours() {
        assert_eq!((toned("👍", 1), toned("👍", 5), toned("👍🏽", 0)), ("👍🏻".into(), "👍🏿".into(), "👍".into()));
        assert_eq!(toned("🧑‍💻", 3), "🧑🏽‍💻");
        assert_eq!(toned("✌️", 2), "✌🏼", "without the sign for a picture");
        for same in ["🔥", "🐱", "👪", "🤝", "💑", "👀"] {
            assert_eq!(toned(same, 3), same);
        }
        assert_eq!((toned("👍", 9), known("👍🏽").map(|e| e.sign)), ("👍".into(), Some("👍")));
    }
}
