//! Reads the QR codes in a picture. Nothing leaves the computer.
use crate::image::{decode, Pixels};
use windows::core::Result;

/// Larger than any screen, and small enough to be looked through in no time.
const MOST: u32 = 4000;

/// What the codes in a picture say, from the top to the bottom. Takes a moment.
pub fn read(path: &str) -> Result<Vec<String>> {
    Ok(find(&decode(&crate::vault::read(path)?, MOST)?))
}

/// How light each place is. What can be seen through lies on white, as in a picture without a ground.
fn grey(p: &Pixels) -> Vec<u8> {
    p.bgra.as_chunks::<4>().0.iter().map(|[b, g, r, a]| (((*r as u32 * 77 + *g as u32 * 150 + *b as u32 * 29) >> 8) + 255 - *a as u32).min(255) as u8).collect()
}
fn find(p: &Pixels) -> Vec<String> {
    let (w, h, all) = (p.w as usize, p.h as usize, grey(p));
    if w * h == 0 || all.len() != w * h {
        return vec![];
    }
    // As it is, larger for one with very small squares, smaller for one that is blurred or noisy. Each also with light and
    // dark the other way round, as many draw it on a dark page.
    let ways: &[(usize, usize)] = match w.max(h) {
        0..=900 => &[(1, 1), (3, 1), (1, 2)],
        901..=2000 => &[(1, 1), (1, 2), (2, 1)],
        _ => &[(1, 1), (1, 2), (1, 4)],
    };
    for &(up, down) in ways {
        let (nw, nh) = (w * up / down, h * up / down);
        if nw < 21 || nh < 21 || nw * nh > 40_000_000 {
            continue;
        }
        for turned in [false, true] {
            let at = |x: usize, y: usize| {
                let v = if down == 1 {
                    all[y / up * w + x / up]
                } else {
                    // The middle of all that become one.
                    let sum: u32 = (0..down * down).map(|i| all[(y * down + i / down) * w + x * down + i % down] as u32).sum();
                    (sum / (down * down) as u32) as u8
                };
                if turned {
                    255 - v
                } else {
                    v
                }
            };
            let found = grids(nw, nh, at);
            if !found.is_empty() {
                return found;
            }
        }
    }
    vec![]
}
fn grids(w: usize, h: usize, at: impl FnMut(usize, usize) -> u8) -> Vec<String> {
    let mut picture = rqrr::PreparedImage::prepare_from_greyscale(w, h, at);
    let mut found: Vec<(i32, i32, String)> = vec![];
    for g in picture.detect_grids() {
        let mut bytes = vec![];
        if g.decode_to(&mut bytes).is_err() || bytes.is_empty() {
            continue;
        }
        // Few say in which letters they are written. What is no UTF-8 is most often the old way of Windows.
        let text = String::from_utf8(bytes).unwrap_or_else(|e| crate::util::from_ansi(e.as_bytes()));
        let corner = g.bounds[0];
        if !found.iter().any(|f| f.2 == text) {
            found.push((corner.y, corner.x, text));
        }
    }
    // Those next to each other are read like words, even if one is a little higher.
    found.sort_by_key(|f| (f.0 / 40, f.1));
    found.into_iter().map(|f| f.2).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::qr::code;

    /// Codes on a page, each with its place and the size of its squares.
    fn page(w: u32, h: u32, codes: &[(&str, usize, usize, usize)], dark: [u8; 4], light: [u8; 4]) -> Pixels {
        let mut p = Pixels { w, h, bgra: light.repeat((w * h) as usize) };
        for (text, x0, y0, k) in codes {
            let c = code(text).unwrap();
            for (y, x) in (0..c.size * k).flat_map(|y| (0..c.size * k).map(move |x| (y, x))) {
                if c.dark(x / k, y / k) {
                    let at = ((y + y0) * w as usize + x + x0) * 4;
                    p.bgra[at..at + 4].copy_from_slice(&dark);
                }
            }
        }
        p
    }
    const BLACK: [u8; 4] = [0, 0, 0, 255];
    const WHITE: [u8; 4] = [255; 4];
    const LINK: &str = "https://github.com/by-sonic/smooth-ru?tab=readme";

    #[test]
    fn a_code_on_a_screenshot_is_read() {
        for k in [2, 3, 5, 9] {
            assert_eq!(find(&page(700, 560, &[(LINK, 60, 40, k)], BLACK, WHITE)), [LINK], "squares of {k}");
        }
        // On a dark page, in the colours of somebody's shop, and on nothing at all.
        assert_eq!(find(&page(500, 400, &[(LINK, 60, 40, 5)], WHITE, [30, 24, 24, 255])), [LINK]);
        assert_eq!(find(&page(500, 400, &[(LINK, 60, 40, 5)], [120, 40, 20, 255], [235, 245, 250, 255])), [LINK]);
        assert_eq!(find(&page(500, 400, &[(LINK, 60, 40, 5)], BLACK, [0; 4])), [LINK]);
    }
    #[test]
    fn several_codes_come_in_the_order_one_reads() {
        let all = page(1600, 1000, &[("third", 200, 600, 6), ("Привет, мир", 1000, 90, 6), ("first", 200, 80, 6), ("first", 1000, 600, 6)], BLACK, WHITE);
        assert_eq!(find(&all), ["first", "Привет, мир", "third"], "and none twice");
    }
    #[test]
    fn a_picture_without_one_says_nothing() {
        assert!(find(&page(300, 200, &[], BLACK, WHITE)).is_empty());
        assert!(find(&Pixels { w: 0, h: 0, bgra: vec![] }).is_empty());
        assert!(find(&Pixels { w: 5, h: 5, bgra: vec![9; 7] }).is_empty(), "cut off");
        // Noise that looks a little like everything.
        let mut n = 7u32;
        let bgra = (0..400 * 300).flat_map(|_| {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let v = (n >> 16) as u8;
            [v, v, v, 255]
        });
        assert!(find(&Pixels { w: 400, h: 300, bgra: bgra.collect() }).is_empty());
    }
}
