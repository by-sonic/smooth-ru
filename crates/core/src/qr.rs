//! A QR code for a short text, by ISO/IEC 18004: bytes, the lowest level of error correction, versions 1 to 20.
//! Read from a clean screen it needs no more, and the smaller code is easier to catch.

/// Codewords for error correction in each block and the number of blocks, by version.
const BLOCKS: [(usize, usize); 20] =
    [(7, 1), (10, 1), (15, 1), (20, 1), (26, 1), (18, 2), (20, 2), (24, 2), (30, 2), (18, 4), (20, 4), (24, 4), (26, 4), (30, 4), (22, 6), (24, 6), (28, 6), (30, 6), (28, 7), (28, 8)];

/// The squares of a code, row by row; true is dark. The empty edge around it, four squares wide, is not among them.
#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub size: usize,
    dark: Vec<bool>,
}
impl Code {
    pub fn dark(&self, x: usize, y: usize) -> bool {
        self.dark[y * self.size + x]
    }
}

/// `None` when the text is too long.
pub fn code(text: &str) -> Option<Code> {
    let version = (1..=20).find(|v| text.len() + if *v < 10 { 2 } else { 3 } <= room(*v))?;
    let words = woven(&filled(text.as_bytes(), version), version);
    let blank = Sheet::new(version);
    let all = (0..8).map(|mask| {
        let mut s = blank.clone();
        s.write(&words, mask);
        s.format(mask);
        s
    });
    let best = all.min_by_key(Sheet::penalty)?;
    Some(Code { size: best.n, dark: best.dark })
}

/// Squares left for data when everything fixed is drawn.
fn squares(version: usize) -> usize {
    let n = version * 4 + 17;
    let marks = if version == 1 { 0 } else { version / 7 + 2 };
    // Three corners with their edges, both dotted lines, the format, the small marks and the version.
    let small = if marks == 0 { 0 } else { (marks * marks - 3) * 25 - (marks - 2) * 2 * 5 };
    n * n - 3 * 64 - 2 * (n - 16) - 31 - small - if version >= 7 { 36 } else { 0 }
}
/// Codewords left for data.
fn room(version: usize) -> usize {
    let (ec, blocks) = BLOCKS[version - 1];
    squares(version) / 8 - ec * blocks
}

/// The text with what goes before it and what fills it up.
fn filled(text: &[u8], version: usize) -> Vec<u8> {
    let mut bits = vec![];
    let mut put = |v: usize, n: usize| bits.extend((0..n).rev().map(|i| v >> i & 1 == 1));
    put(4, 4);
    put(text.len(), if version < 10 { 8 } else { 16 });
    text.iter().for_each(|b| put(*b as usize, 8));
    let room = room(version);
    bits.resize((bits.len() + 4).next_multiple_of(8).min(room * 8), false);
    let mut out: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0, |b, on| b << 1 | *on as u8)).collect();
    out.extend([0xec, 0x11].iter().cycle().take(room - out.len()));
    out
}

/// Cut into blocks, each with its error correction, and taken from all of them in turn.
fn woven(data: &[u8], version: usize) -> Vec<u8> {
    let (ec, n) = BLOCKS[version - 1];
    let (short, long) = (data.len() / n, data.len() % n);
    let divisor = divisor(ec);
    let mut rest = data;
    let blocks: Vec<_> = (0..n).map(|i| rest.split_off(..short + (i >= n - long) as usize).unwrap_or_default()).collect();
    let checks: Vec<_> = blocks.iter().map(|b| remainder(b, &divisor)).collect();
    let turn = |i: usize| blocks.iter().filter_map(move |b| b.get(i).copied());
    (0..=short).flat_map(turn).chain((0..ec).flat_map(|i| checks.iter().map(move |c| c[i]))).collect()
}

/// In the field of 256 elements that goes with 0x11d.
fn times(a: u8, b: u8) -> u8 {
    (0..8).rev().fold(0, |z: u8, i| (z << 1) ^ ((z >> 7) * 0x1d) ^ ((b >> i & 1) * a))
}
fn divisor(degree: usize) -> Vec<u8> {
    let mut out = vec![0; degree];
    out[degree - 1] = 1;
    let mut root = 1;
    for _ in 0..degree {
        for i in 0..degree {
            out[i] = times(out[i], root) ^ out.get(i + 1).copied().unwrap_or(0);
        }
        root = times(root, 2);
    }
    out
}
fn remainder(data: &[u8], divisor: &[u8]) -> Vec<u8> {
    let mut out = vec![0; divisor.len()];
    for b in data {
        let k = b ^ out[0];
        out.rotate_left(1);
        *out.last_mut().unwrap() = 0;
        out.iter_mut().zip(divisor).for_each(|(o, d)| *o ^= times(*d, k));
    }
    out
}

#[derive(Clone)]
struct Sheet {
    n: usize,
    dark: Vec<bool>,
    /// Belongs to the frame and not to the data.
    fixed: Vec<bool>,
}
impl Sheet {
    fn new(version: usize) -> Sheet {
        let n = version * 4 + 17;
        let mut s = Sheet { n, dark: vec![false; n * n], fixed: vec![false; n * n] };
        for i in 0..n {
            s.set(6, i, i % 2 == 0);
            s.set(i, 6, i % 2 == 0);
        }
        // The marks in three corners, with the light edge around them.
        for (cx, cy) in [(3, 3), (n as i32 - 4, 3), (3, n as i32 - 4)] {
            for (dx, dy) in (-4..=4).flat_map(|y: i32| (-4..=4).map(move |x: i32| (x, y))) {
                let (x, y, far) = (cx + dx, cy + dy, dx.abs().max(dy.abs()));
                if (0..n as i32).contains(&x) && (0..n as i32).contains(&y) {
                    s.set(x as usize, y as usize, far != 2 && far != 4);
                }
            }
        }
        let at = marks(version);
        for (i, x) in at.iter().enumerate() {
            for (k, y) in at.iter().enumerate() {
                let last = at.len() - 1;
                if ![(0, 0), (0, last), (last, 0)].contains(&(i, k)) {
                    for (dx, dy) in (0..5).flat_map(|y: usize| (0..5).map(move |x: usize| (x, y))) {
                        s.set(x + dx - 2, y + dy - 2, dx.abs_diff(2).max(dy.abs_diff(2)) != 1);
                    }
                }
            }
        }
        s.format(0);
        if version >= 7 {
            let rest = (0..12).fold(version, |r, _| (r << 1) ^ ((r >> 11) * 0x1f25));
            let bits = version << 12 | rest;
            for i in 0..18 {
                let (a, b) = (n - 11 + i % 3, i / 3);
                s.set(a, b, bits >> i & 1 == 1);
                s.set(b, a, bits >> i & 1 == 1);
            }
        }
        s
    }
    fn set(&mut self, x: usize, y: usize, dark: bool) {
        self.dark[y * self.n + x] = dark;
        self.fixed[y * self.n + x] = true;
    }
    /// The level of error correction and the mask, twice.
    fn format(&mut self, mask: usize) {
        let data = 1 << 3 | mask;
        let rest = (0..10).fold(data, |r, _| (r << 1) ^ ((r >> 9) * 0x537));
        let bits = (data << 10 | rest) ^ 0x5412;
        let n = self.n;
        for i in 0..15 {
            let on = bits >> i & 1 == 1;
            match i {
                0..=5 => self.set(8, i, on),
                6 => self.set(8, 7, on),
                7 => self.set(8, 8, on),
                8 => self.set(7, 8, on),
                _ => self.set(14 - i, 8, on),
            }
            if i < 8 {
                self.set(n - 1 - i, 8, on);
            } else {
                self.set(8, n - 15 + i, on);
            }
        }
        self.set(8, n - 8, true);
    }
    /// Up and down in pairs of columns from the right, around everything that is fixed.
    fn write(&mut self, words: &[u8], mask: usize) {
        let mut bits = words.iter().flat_map(|w| (0..8).rev().map(move |i| w >> i & 1 == 1));
        let n = self.n;
        let pairs = (0..n).rev().step_by(2).map(|x| if x <= 6 { x - 1 } else { x });
        for (k, right) in pairs.take(n / 2).enumerate() {
            for i in 0..n {
                let y = if k % 2 == 0 { n - 1 - i } else { i };
                for x in [right, right - 1] {
                    if !self.fixed[y * n + x] {
                        self.dark[y * n + x] = bits.next().unwrap_or(false) ^ masked(mask, x, y);
                    }
                }
            }
        }
    }
    /// How hard it is to read: long runs, blocks, what looks like a corner, too much of one kind.
    fn penalty(&self) -> usize {
        let (n, at) = (self.n, |x: usize, y: usize| self.dark[y * self.n + x]);
        let mut sum = 0;
        for line in 0..2 * n {
            let v: Vec<bool> = (0..n).map(|i| if line < n { at(i, line) } else { at(line - n, i) }).collect();
            sum += v.chunk_by(|a, b| a == b).filter(|r| r.len() >= 5).map(|r| r.len() - 2).sum::<usize>();
            const CORNER: [bool; 11] = [true, false, true, true, true, false, true, false, false, false, false];
            sum += 40 * v.windows(11).filter(|w| *w == CORNER || w.iter().rev().eq(&CORNER)).count();
        }
        let same = |(x, y): (usize, usize)| [at(x, y), at(x + 1, y), at(x, y + 1)] == [at(x + 1, y + 1); 3];
        sum += 3 * (1..n).flat_map(|y| (1..n).map(move |x| (x - 1, y - 1))).filter(|p| same(*p)).count();
        let dark = self.dark.iter().filter(|d| **d).count();
        sum + (dark * 20).abs_diff(n * n * 10) / (n * n) * 10
    }
}
/// Where the small marks stand, across and down.
fn marks(version: usize) -> Vec<usize> {
    if version == 1 {
        return vec![];
    }
    let (n, last) = (version / 7 + 2, version * 4 + 10);
    let step = (version * 8 + n * 3 + 5) / (n * 4 - 4) * 2;
    std::iter::once(6).chain((0..n - 1).rev().map(|i| last - i * step)).collect()
}
fn masked(mask: usize, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y).is_multiple_of(2),
        1 => y.is_multiple_of(2),
        2 => x.is_multiple_of(3),
        3 => (x + y).is_multiple_of(3),
        4 => (x / 3 + y / 2).is_multiple_of(2),
        5 => x * y % 2 + x * y % 3 == 0,
        6 => (x * y % 2 + x * y % 3).is_multiple_of(2),
        _ => ((x + y) % 2 + x * y % 3).is_multiple_of(2),
    }
}

/// What the words in a code are for.
#[derive(Clone, Debug, PartialEq)]
pub enum Says {
    /// An address to open: of a page, for a letter or for a call.
    Link(String),
    /// How to join a Wi-Fi network. Without a password it is open to everybody.
    Wifi {
        name: String,
        password: Option<String>,
    },
    /// The key that makes login codes, and for which account. Whoever sees it can make them too.
    Key {
        of: String,
    },
    Text,
}
pub fn says(t: &str) -> Says {
    let t = t.trim();
    let begins = |s: &str| t.get(..s.len()).is_some_and(|b| b.eq_ignore_ascii_case(s));
    if begins("otpauth://") || begins("otpauth-migration://") {
        return Says::Key { of: account(t) };
    }
    if begins("WIFI:") {
        let all = fields(&t[5..]);
        let field = |k: &str| all.iter().find(|f| f.0.eq_ignore_ascii_case(k)).map(|f| f.1.clone()).filter(|v| !v.is_empty());
        if let Some(name) = field("S") {
            let open = field("T").is_none_or(|t| t.eq_ignore_ascii_case("nopass"));
            return Says::Wifi { name, password: field("P").filter(|_| !open || field("T").is_none()) };
        }
    }
    let link = ["https://", "http://", "mailto:", "tel:"].into_iter().any(|s| begins(s) && t.len() > s.len());
    if link && !t.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return Says::Link(t.into());
    }
    Says::Text
}
/// `S:My net;P:a\;b;;`: a sign that would end a field has a backslash in front of it.
fn fields(t: &str) -> Vec<(String, String)> {
    let (mut out, mut key, mut now, mut quoted) = (vec![], None, String::new(), false);
    for c in t.chars() {
        match c {
            _ if quoted => {
                now.push(c);
                quoted = false;
            }
            '\\' => quoted = true,
            ':' if key.is_none() => key = Some(std::mem::take(&mut now)),
            ';' => out.extend(key.take().map(|k| (k, std::mem::take(&mut now)))),
            _ => now.push(c),
        }
    }
    out.extend(key.map(|k| (k, now)));
    out
}
/// `otpauth://totp/Shop:ann@example.com?secret=…&issuer=Shop` is for `Shop · ann@example.com`.
fn account(t: &str) -> String {
    let (path, query) = t.split_once('?').unwrap_or((t, ""));
    let label = readable(path.splitn(4, '/').nth(3).unwrap_or(""));
    let issuer = query.split('&').find_map(|p| p.split_once('=').filter(|p| p.0.eq_ignore_ascii_case("issuer"))).map(|p| readable(p.1)).unwrap_or_default();
    let (from, who) = label.split_once(':').map_or((issuer.as_str(), label.as_str()), |(a, b)| (a, b.trim()));
    [from.trim(), who.trim()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}
/// With `%20` and the like put back.
fn readable(t: &str) -> String {
    let (b, mut out, mut i) = (t.as_bytes(), vec![], 0);
    while i < b.len() {
        let coded = (b[i] == b'%').then(|| t.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(coded.unwrap_or(b[i]));
        i += if coded.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}
/// The part of an address that says whose it is.
pub fn host(link: &str) -> &str {
    let rest = link.split_once("://").map_or(link, |l| l.1);
    let whose = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    // What stands before an @ only looks like a site.
    whose.rsplit('@').next().unwrap_or(whose).trim_start_matches("www.")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_code_is_known_by_what_it_says() {
        let link = |t: &str| Says::Link(t.into());
        for t in ["https://a.example/x?y=1", "HTTP://A.EXAMPLE", "mailto:ann@example.com", "tel:+1555010000"] {
            assert_eq!(says(t), link(t));
        }
        // Nobody should be able to start a program or run a script with a poster.
        for t in ["https://", "file:///C:/Windows/notepad.exe", "ms-settings:about", "javascript:alert(1)", "https://a.example/ b", "https://a\nb", "Table 7", ""] {
            assert_eq!(says(t), Says::Text, "{t}");
        }
        assert_eq!(says(" https://a.example\n"), link("https://a.example"));
    }
    #[test]
    fn a_network_and_its_password() {
        let net = |name: &str, password: Option<&str>| Says::Wifi { name: name.into(), password: password.map(Into::into) };
        assert_eq!(says("WIFI:T:WPA;S:Кафе на углу;P:kofe2026;;"), net("Кафе на углу", Some("kofe2026")));
        assert_eq!(says(r"WIFI:S:a\;b\:c\\d;T:WPA;P:p\;q\,r;H:true;;"), net(r"a;b:c\d", Some("p;q,r")));
        assert_eq!(says("wifi:T:nopass;S:Free;P:;;"), net("Free", None));
        assert_eq!(says("WIFI:S:Old;P:secret"), net("Old", Some("secret")), "without an end or a kind");
        assert_eq!(says("WIFI:T:WPA;P:lonely;;"), Says::Text, "no name");
    }
    #[test]
    fn a_key_for_login_codes_is_told_by_its_account() {
        let key = |of: &str| Says::Key { of: of.into() };
        assert_eq!(says("otpauth://totp/Shop:ann%40example.com?secret=JBSWY3DP&issuer=Shop"), key("Shop · ann@example.com"));
        assert_eq!(says("otpauth://totp/ann?secret=JBSWY3DP&issuer=My%20Shop"), key("My Shop · ann"));
        assert_eq!(says("otpauth-migration://offline?data=CjEKCkhlbGxv"), key(""));
        assert!(!format!("{:?}", says("otpauth://totp/a?secret=JBSWY3DP")).contains("JBSW"), "the key itself goes nowhere");
    }
    #[test]
    fn the_site_is_the_one_that_opens() {
        assert_eq!(host("https://www.a.example/login"), "a.example");
        assert_eq!(host("https://bank.example@evil.example/x"), "evil.example");
        assert_eq!((host("http://a.example:8080?x"), host("mailto:ann@example.com")), ("a.example:8080", "example.com"));
    }
    /// Read it back the way a camera would, from the squares alone.
    fn read(c: &Code) -> String {
        let (n, version) = (c.size, (c.size - 17) / 4);
        let format = (0..15).fold(0, |b, i| b | (c.dark(if i < 8 { n - 1 - i } else { 8 }, if i < 8 { 8 } else { n - 15 + i }) as usize) << i) ^ 0x5412;
        assert_eq!(format >> 13, 1, "the lowest level");
        let frame = Sheet::new(version);
        let mut bits = vec![];
        let mut x = n - 1;
        for k in 0..n / 2 {
            for i in 0..n {
                let y = if k % 2 == 0 { n - 1 - i } else { i };
                bits.extend([x, x - 1].into_iter().filter(|x| !frame.fixed[y * n + x]).map(|x| c.dark(x, y) ^ masked(format >> 10 & 7, x, y)));
            }
            x = x.saturating_sub(if x == 8 { 3 } else { 2 });
        }
        let words: Vec<u8> = bits.as_chunks::<8>().0.iter().map(|c| c.iter().fold(0, |b, on| b << 1 | *on as u8)).collect();
        let ((ec, blocks), room) = (BLOCKS[version - 1], room(version));
        assert_eq!(words.len(), room + ec * blocks);
        let (short, long) = (room / blocks, room % blocks);
        let mut data: Vec<u8> = vec![];
        for b in 0..blocks {
            let own = short + (b >= blocks - long) as usize;
            let mut block: Vec<u8> = (0..own).map(|i| words[if i < short { i * blocks + b } else { short * blocks + b - (blocks - long) }]).collect();
            data.extend(&block);
            block.extend((0..ec).map(|i| words[room + i * blocks + b]));
            let mut root = 1;
            for _ in 0..ec {
                assert_eq!(block.iter().fold(0, |z, w| times(z, root) ^ w), 0, "the error correction fits");
                root = times(root, 2);
            }
        }
        let bits: Vec<bool> = data.iter().flat_map(|w| (0..8).rev().map(move |i| w >> i & 1 == 1)).collect();
        let take = |from: usize, n: usize| bits[from..from + n].iter().fold(0, |v, b| v << 1 | *b as usize);
        let wide = if version < 10 { 8 } else { 16 };
        assert_eq!(take(0, 4), 4);
        String::from_utf8((0..take(4, wide)).map(|i| take(4 + wide + i * 8, 8) as u8).collect()).unwrap()
    }
    #[test]
    fn every_size_says_what_was_put_in() {
        for v in 1..=20 {
            let most = room(v) - if v < 10 { 2 } else { 3 };
            let text: String =
                "https://a.example/ż?q=1&x=".chars().cycle().scan(0, |n, c| Some((*n, c, *n += c.len_utf8()))).take_while(|(n, c, _)| n + c.len_utf8() <= most).map(|(_, c, _)| c).collect();
            let c = code(&text).unwrap();
            assert!(c.size <= v * 4 + 17 && c.size + 4 >= v * 4 + 17);
            assert_eq!(read(&c), text, "version {v}");
        }
        assert_eq!((room(1), room(10), room(20)), (19, 274, 861));
        assert_eq!(code(&"x".repeat(859)), None, "too long");
    }
    #[test]
    fn the_frame_is_the_one_of_the_standard() {
        let c = code("https://a.example").unwrap();
        assert_eq!(c.size, 21);
        let row = |y: usize| (0..8).map(|x| if c.dark(x, y) { '#' } else { '.' }).collect::<String>();
        assert_eq!([0, 1, 2, 3, 6, 7].map(row), ["#######.", "#.....#.", "#.###.#.", "#.###.#.", "#######.", "........"]);
        assert_eq!((marks(2), marks(7), marks(14), marks(20)), (vec![6, 18], vec![6, 22, 38], vec![6, 26, 46, 66], vec![6, 34, 62, 90]));
        // Printed in the standard: version 7, and the lowest level with the first mask.
        let s = Sheet::new(7);
        assert_eq!((0..18).fold(0, |b, i| b | (s.dark[i / 3 * s.n + s.n - 11 + i % 3] as u32) << i), 0b000111110010010100);
        assert_eq!((0..8).fold(0, |b, i| b | (s.dark[8 * s.n + s.n - 1 - i] as u32) << i), 0b111011111000100 & 255);
    }
    #[test]
    fn the_masks_are_the_ones_of_the_standard() {
        // Reading undoes the same mask that writing laid on, so a wrong one would only show in front of a camera.
        let tile = |m: usize| (0..6).map(|y| (0..6).map(|x| if masked(m, x, y) { '#' } else { '.' }).collect::<String>()).collect::<Vec<_>>().join(" ");
        assert_eq!(tile(0), "#.#.#. .#.#.# #.#.#. .#.#.# #.#.#. .#.#.#");
        assert_eq!(tile(1), "###### ...... ###### ...... ###### ......");
        assert_eq!(tile(2), "#..#.. #..#.. #..#.. #..#.. #..#.. #..#..");
        assert_eq!(tile(3), "#..#.. ..#..# .#..#. #..#.. ..#..# .#..#.");
        assert_eq!(tile(4), "###... ###... ...### ...### ###... ###...");
        assert_eq!(tile(5), "###### #..... #..#.. #.#.#. #..#.. #.....");
        assert_eq!(tile(6), "###### ###... ##.##. #.#.#. #.##.# #...##");
        assert_eq!(tile(7), "#.#.#. ...### #...## .#.#.# ###... .###..");
    }
}
