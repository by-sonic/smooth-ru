//! The desktop, as far as it can be thought about without Windows: what a folder looks like, what was changed and how it was before, and
//! which place every icon has.
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// The colours a folder can have.
pub const COLOURS: [u32; 10] = [0x3478f6, 0x22b8cf, 0x2fb673, 0xf4b63f, 0xf0813c, 0xe5484d, 0xe0509a, 0x8f5cf0, 0x7d8794, 0xb98a5e];

/// The signs a folder can have, from Segoe Fluent Icons, each with the beginnings of words that ask for it, and its colour.
const SIGNS: [(char, u32, &[&str]); 17] = [
    ('\u{E8D6}', 0xe0509a, &["музык", "music", "аудио", "audio", "песн", "songs", "playlist", "плейлист", "альбом", "album", "fl studio", "ableton", "beats", "биты"]),
    ('\u{E720}', 0xf0813c, &["вокал", "vocal", "голос", "voice", "подкаст", "podcast", "запис", "record", "karaoke", "караоке"]),
    ('\u{E714}', 0xe5484d, &["видео", "video", "фильм", "film", "movie", "кино", "сериал", "clips", "клип", "ролик", "reels", "shorts", "obs"]),
    ('\u{E7FC}', 0x8f5cf0, &["игры", "игра", "игров", "game", "лаунчер", "launcher", "steam", "mods", "моды", "minecraft", "emul", "эмул", "saves"]),
    ('\u{E8B9}', 0x22b8cf, &["фото", "photo", "картин", "pictur", "image", "изображ", "скрин", "screen", "обои", "wallpaper", "камера", "camera", "dcim"]),
    ('\u{E943}', 0x3478f6, &["code", "код", "project", "проект", "src", "source", "repo", "github", "dev", "script", "скрипт", "python", "rust", "program"]),
    ('\u{E8A5}', 0x3478f6, &["докум", "document", "docs", "отчёт", "отчет", "report", "договор", "contract", "текст", "text", "справк", "резюме", "cv"]),
    ('\u{E82D}', 0xb98a5e, &["книг", "book", "учёб", "учеб", "study", "school", "школ", "курс", "course", "лекци", "lecture", "универ", "univer", "диплом"]),
    ('\u{E821}', 0x7d8794, &["работ", "work", "job", "бизнес", "business", "клиент", "client", "офис", "office"]),
    ('\u{E774}', 0x22b8cf, &["site", "сайт", "web", "html", "интернет", "internet", "browser", "браузер"]),
    ('\u{E83D}', 0x2fb673, &["vpn", "впн", "zapret", "proxy", "прокси", "secur", "безопас", "парол", "password", "backup", "бэкап", "бекап", "резервн"]),
    ('\u{E896}', 0x2fb673, &["загруз", "download", "torrent", "торрент", "скачан"]),
    ('\u{E8C7}', 0x2fb673, &["финанс", "financ", "деньг", "money", "банк", "bank", "налог", "tax", "счет", "счёт", "invoice", "чеки"]),
    ('\u{E804}', 0xe5484d, &["car", "авто", "машин", "путешеств", "travel", "trip", "отпуск", "поездк"]),
    ('\u{E716}', 0xf4b63f, &["семь", "family", "друз", "friends", "люди", "people", "дети", "kids"]),
    ('\u{EB51}', 0xe5484d, &["любим", "favo", "избранн", "личн", "personal", "private"]),
    ('\u{E945}', 0xf4b63f, &["claude", "chatgpt", "нейро", "neuro", "openai", "llm", "ai", "ии", "tools", "утилит", "инструмент"]),
];
/// The signs to choose from, in the order they are shown.
pub fn signs() -> impl Iterator<Item = char> {
    SIGNS.iter().map(|s| s.0).chain(['\u{E734}', '\u{E80F}', '\u{E713}'])
}

/// How a folder of glass looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Look {
    pub colour: u32,
    pub sign: Option<char>,
}
impl Look {
    /// What the name of a folder suggests. The same name always gets the same.
    pub fn guess(name: &str) -> Look {
        let low = name.to_lowercase();
        let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let asks = |b: &&str| match b {
            // Too short for a beginning: `aim` is no `ai`.
            b if b.chars().count() < 4 => words.contains(b),
            b if b.contains(' ') => low.contains(*b),
            b => words.iter().any(|w| w.starts_with(*b)),
        };
        // The longest match wins: «видеоигры» are games less than they are videos, but `source code` is code.
        let best = SIGNS.iter().filter_map(|s| s.2.iter().filter(|b| asks(b)).map(|b| b.len()).max().map(|n| (n, s))).max_by_key(|m| m.0);
        match best {
            Some((_, s)) => Look { colour: s.1, sign: Some(s.0) },
            None => {
                let sum = low.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
                Look { colour: COLOURS[(sum >> 8) as usize % COLOURS.len()], sign: None }
            }
        }
    }
    /// As a key for pictures: `3478f6:e8d6`.
    pub fn key(self) -> String {
        format!("{:06x}:{:x}", self.colour, self.sign.map_or(0, |c| c as u32))
    }
    pub fn parse(key: &str) -> Option<Look> {
        let (c, s) = key.split_once(':')?;
        Some(Look { colour: u32::from_str_radix(c, 16).ok()?, sign: char::from_u32(u32::from_str_radix(s, 16).ok()?).filter(|c| *c != '\0') })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// A shortcut to a program.
    Link,
    /// A shortcut to an address, such as a game of Steam.
    Url,
    Folder,
}
impl Kind {
    pub fn is_shortcut(self) -> bool {
        self != Kind::Folder
    }
}
/// One icon we have changed, and how to undo that.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub path: String,
    pub kind: Kind,
    /// The name of our picture for it. It stays the same when the file is renamed.
    pub ours: String,
    /// What it had before, or nothing.
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub index: i32,
    /// The whole file before, in hexadecimal, unless there was none.
    #[serde(default)]
    pub before: Option<String>,
    /// The mark of the file as we left it: if it is still that one, `before` can take its place.
    #[serde(default)]
    pub after: String,
    /// The attributes of a folder.
    #[serde(default)]
    pub attributes: u32,
    #[serde(default)]
    pub look: Option<Look>,
    /// Somebody has given this one folder its look. It has nothing to do with whether all folders get one.
    #[serde(default)]
    pub chosen: bool,
    /// Somebody has given it another icon since. It is theirs now.
    #[serde(default)]
    pub left: bool,
}
/// The wallpaper that was there before ours.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wall {
    pub path: String,
    /// One of its own for each screen: the name of the screen, and the picture.
    pub each: Vec<(String, String)>,
    /// The pictures of a slide show, or their folder.
    pub show: Vec<String>,
    pub position: i32,
    /// A picture somebody has chosen here instead of one of ours.
    pub own: String,
}
/// Everything that was changed on the desktop.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notes {
    pub icons: Vec<Note>,
    /// How large the icons were, and where.
    pub size: Option<Grid>,
    pub wall: Option<Wall>,
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}
pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

/// Another icon in a file ending in `.url`, whatever else is in it. No icon takes the lines away.
pub fn url_with(file: &[u8], icon: Option<(&str, i32)>) -> Vec<u8> {
    let nl: &[u8] = if file.windows(2).any(|w| w == b"\r\n") { b"\r\n" } else { b"\n" };
    let mut out: Vec<Vec<u8>> = vec![];
    let mut added = false;
    let add = |out: &mut Vec<Vec<u8>>| {
        if let Some((path, index)) = icon {
            out.push(format!("IconFile={path}").into_bytes());
            out.push(format!("IconIndex={index}").into_bytes());
        }
    };
    for l in file.split(|b| *b == b'\n') {
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        let low = String::from_utf8_lossy(l).trim().to_lowercase();
        if low.starts_with("iconfile=") || low.starts_with("iconindex=") {
            continue;
        }
        out.push(l.to_vec());
        if low == "[internetshortcut]" && !added {
            added = true;
            add(&mut out);
        }
    }
    if !added {
        out.insert(0, b"[InternetShortcut]".to_vec());
        let rest = out.split_off(1);
        add(&mut out);
        out.extend(rest);
    }
    out.join(nl)
}
/// Which icon such a file names.
pub fn url_icon(file: &[u8]) -> Option<(String, i32)> {
    let text = String::from_utf8_lossy(file);
    let of = |k: &str| text.lines().find_map(|l| l.split_once('=').filter(|p| p.0.trim().eq_ignore_ascii_case(k)).map(|p| p.1.trim().to_string()));
    let path = of("IconFile").filter(|p| !p.is_empty())?;
    Some((path, of("IconIndex").and_then(|i| i.parse().ok()).unwrap_or(0)))
}

/// Where an icon is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    /// Its path, or the name Windows has for it.
    pub name: String,
    pub x: i32,
    pub y: i32,
}
/// The icons of the desktop, on the grid Windows keeps them on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grid {
    /// How large the pictures are.
    pub icon: i32,
    /// From one place to the next.
    pub step: (i32, i32),
    /// The room for them.
    pub area: (i32, i32),
    pub spots: Vec<Spot>,
}
type Cell = (i32, i32);
impl Grid {
    fn fine(&self) -> bool {
        self.step.0 > 0 && self.step.1 > 0 && self.area.0 >= self.step.0 && self.area.1 >= self.step.1
    }
    fn count(&self) -> Cell {
        (self.area.0 / self.step.0, self.area.1 / self.step.1)
    }
    /// Pictures are in the middle of their place, and at its top.
    fn margin(&self) -> i32 {
        (self.step.0 - self.icon) / 2
    }
    fn cell(&self, s: &Spot) -> Cell {
        let near = |v: i32, step: i32| (v as f32 / step as f32).round() as i32;
        (near(s.x - self.margin(), self.step.0), near(s.y - 2, self.step.1))
    }
    fn at(&self, c: Cell) -> (i32, i32) {
        (c.0 * self.step.0 + self.margin(), c.1 * self.step.1 + 2)
    }
    /// Where everything of `was` belongs on this grid, which may be a finer or a coarser one. Empty if it is all there already.
    /// What was on the right stays on the right. Icons `was` knows nothing about keep their place, unless it belongs to another.
    pub fn back_to(&self, was: &Grid) -> Vec<Spot> {
        if !self.fine() || !was.fine() {
            return vec![];
        }
        let (cols, rows) = self.count();
        let before = was.count();
        let known: HashMap<&str, Cell> = was.spots.iter().map(|s| (s.name.as_str(), was.cell(s))).collect();
        let mut taken: HashSet<Cell> = HashSet::new();
        let mut out: Vec<(usize, Cell)> = vec![];
        let mut homeless: Vec<usize> = vec![];
        for (i, s) in self.spots.iter().enumerate() {
            let Some(&(c, r)) = known.get(s.name.as_str()) else { continue };
            let c = if c * 2 >= before.0 { cols - (before.0 - c) } else { c };
            let cell = (c, r);
            if (0..cols).contains(&c) && (0..rows).contains(&r) && taken.insert(cell) {
                out.push((i, cell));
            } else {
                homeless.push(i);
            }
        }
        for (i, s) in self.spots.iter().enumerate().filter(|s| !known.contains_key(s.1.name.as_str())) {
            let cell = self.cell(s);
            if !taken.insert(cell) {
                homeless.push(i);
            }
        }
        // The nearest free place, looking down the columns as Windows fills them.
        for i in homeless {
            let from = known.get(self.spots[i].name.as_str()).copied().unwrap_or_else(|| self.cell(&self.spots[i]));
            let free = (0..cols).flat_map(|c| (0..rows).map(move |r| (c, r))).filter(|c| !taken.contains(c)).min_by_key(|c| (c.0 - from.0).abs() * 3 + (c.1 - from.1).abs());
            if let Some(cell) = free {
                taken.insert(cell);
                out.push((i, cell));
            }
        }
        let moved: Vec<Spot> = out
            .into_iter()
            .filter(|(i, cell)| self.cell(&self.spots[*i]) != *cell)
            .map(|(i, cell)| {
                let (x, y) = self.at(cell);
                Spot { name: self.spots[i].name.clone(), x, y }
            })
            .collect();
        moved
    }
    /// Different places for the same icons on the same grid.
    pub fn same_as(&self, o: &Grid) -> bool {
        self.back_to(o).is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_get_what_their_name_says() {
        let sign = |n: &str| Look::guess(n).sign;
        assert_eq!(sign("Музыка"), sign("My music"));
        assert_eq!(sign("Vocal preset`s - Pepel Nahudi (V17)"), Some('\u{E720}'));
        assert_eq!(sign("FL Studio"), Some('\u{E8D6}'));
        assert_eq!(sign("лаунчер"), Some('\u{E7FC}'));
        assert_eq!(sign("MSCO-Recovered-Source"), Some('\u{E943}'));
        assert_eq!(sign("nmitusov-site"), Some('\u{E774}'));
        assert_eq!(sign("zapret-discord-youtube-1.10.2"), Some('\u{E83D}'));
        assert_eq!(sign("My-Winter-Car-Coop-Reference"), Some('\u{E804}'));
        assert_eq!(sign("Новые игры"), Some('\u{E7FC}'));
        for none in ["Новая папка", "aim", "carton", "разное", "123", ""] {
            assert_eq!(sign(none), None, "{none}");
        }
        assert_eq!(Look::guess("разное"), Look::guess("Разное"));
        assert!(SIGNS.iter().all(|s| COLOURS.contains(&s.1)));
        let all: HashSet<char> = signs().collect();
        assert_eq!(all.len(), 20);
    }
    #[test]
    fn a_look_can_be_written_down() {
        for l in [Look { colour: 0x3478f6, sign: Some('\u{E8D6}') }, Look { colour: 0x0000ff, sign: None }] {
            assert_eq!(Look::parse(&l.key()), Some(l));
        }
        assert_eq!(Look::parse("x"), None);
    }
    #[test]
    fn bytes_come_back() {
        let b: Vec<u8> = (0..=255).collect();
        assert_eq!(unhex(&hex(&b)), Some(b));
        assert_eq!((unhex("0"), unhex("zz"), unhex("яя")), (None, None, None));
    }
    #[test]
    fn the_icon_of_an_address() {
        let epic = b"[{000214A0-0000-0000-C000-000000000046}]\r\nProp3=19,0\r\n[InternetShortcut]\r\nIDList=\r\nIconIndex=2\r\nURL=com.epic://apps/1?a=b\r\nIconFile=C:\\G\\game.exe\r\n";
        assert_eq!(url_icon(epic), Some((r"C:\G\game.exe".into(), 2)));
        let ours = url_with(epic, Some((r"C:\S\a.ico", 0)));
        assert_eq!(url_icon(&ours), Some((r"C:\S\a.ico".into(), 0)));
        let text = String::from_utf8(ours.clone()).unwrap();
        assert!(text.contains("\r\nURL=com.epic://apps/1?a=b\r\n") && text.contains("Prop3=19,0") && text.matches("Icon").count() == 2, "{text}");
        assert_eq!(url_icon(&url_with(&ours, None)), None);
        assert_eq!(url_icon(&url_with(b"", Some(("x.ico", 0)))), Some(("x.ico".into(), 0)));
        // A name in the letters of an old code page is not touched.
        let old = b"[InternetShortcut]\nURL=file:///C:/\xcf\xf0\xe8\n";
        assert!(url_with(old, Some(("a", 0))).windows(3).any(|w| w == b"\xcf\xf0\xe8"));
    }

    /// The desktop this was made for: 32 pixels, three columns on the left, three on the right.
    fn his() -> Grid {
        let at = [(22, 2), (22, 85), (22, 334), (174, 2), (326, 251), (1694, 2), (1770, 85), (1846, 2), (1846, 500)];
        Grid { icon: 32, step: (76, 83), area: (1920, 1022), spots: at.iter().enumerate().map(|(i, p)| Spot { name: format!("{i}"), x: p.0, y: p.1 }).collect() }
    }
    #[test]
    fn everything_stays_where_it_is() {
        assert_eq!(his().back_to(&his()), []);
        // The bar is higher than the taskbar: the rows move a little, but nothing has changed its place.
        let mut now = his();
        (now.step.1, now.area.1) = (85, 1032);
        now.spots.iter_mut().for_each(|s| s.y = (s.y - 2) / 83 * 85 + 2);
        assert!(now.same_as(&his()));
    }
    #[test]
    fn scrambled_icons_go_back() {
        let mut now = his();
        now.spots.iter_mut().enumerate().for_each(|(i, s)| (s.x, s.y) = (22, 2 + i as i32 * 83));
        // A new one has come in the meantime and sits where another belongs.
        now.spots.push(Spot { name: "new".into(), x: 174, y: 2 });
        let back = now.back_to(&his());
        for s in &back {
            let n = now.spots.iter_mut().find(|n| n.name == s.name).unwrap();
            (n.x, n.y) = (s.x, s.y);
        }
        assert!(now.spots[..9] == his().spots[..]);
        let new = now.spots.last().unwrap();
        assert!((new.x, new.y) != (174, 2) && now.spots.iter().filter(|s| (s.x, s.y) == (new.x, new.y)).count() == 1, "{new:?}");
        assert!(now.same_as(&his()));
    }
    #[test]
    fn larger_icons_keep_their_columns() {
        let on = |icon, step| {
            let mut now = Grid { icon, step, ..his() };
            for b in now.back_to(&his()) {
                let s = now.spots.iter_mut().find(|s| s.name == b.name).unwrap();
                (s.x, s.y) = (b.x, b.y);
            }
            now.spots.iter().map(|s| now.cell(s)).collect::<Vec<_>>()
        };
        let cells = on(48, (76, 100));
        assert_eq!((cells[1], cells[8]), ((0, 1), (24, 6)), "still the last column and the seventh row");
        // On a grid with fewer and wider places the right side stays on the right.
        let cells = on(96, (120, 160));
        assert_eq!((cells[0], cells[7]), ((0, 0), (15, 0)));
        assert_eq!(cells.iter().collect::<HashSet<_>>().len(), cells.len(), "one place each");
    }
    #[test]
    fn nonsense_moves_nothing() {
        assert_eq!(his().back_to(&Grid::default()), []);
        assert_eq!(Grid::default().back_to(&his()), []);
        let small = Grid { area: (80, 90), ..his() };
        assert!(small.back_to(&his()).len() <= 9);
    }
}
