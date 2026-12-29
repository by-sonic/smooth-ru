//! Pictures for the desktop: programs on tiles of one shape and folders of glass. They are drawn here, so nothing has to be shipped and
//! nothing belongs to anybody else. And which wallpapers there are.
use smooth_shapes::color::Color;

/// Premultiplied BGRA.
#[derive(Clone, PartialEq)]
pub struct Art {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}
impl std::fmt::Debug for Art {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.w, self.h)
    }
}

/// The side of an icon as it is drawn. The smaller sizes are made from it.
pub const SIDE: u32 = 256;
/// What Windows asks for, from the list view to the largest icons.
pub const SIZES: [u32; 9] = [256, 128, 96, 64, 48, 40, 32, 24, 16];

/// Red, green, blue and alpha, not premultiplied, 0–1.
type Paint = [f32; 4];

fn rgb(c: u32) -> [f32; 3] {
    [(c >> 16 & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c & 255) as f32 / 255.0]
}
fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}
fn with(c: [f32; 3], a: f32) -> Paint {
    [c[0], c[1], c[2], a]
}
fn smooth(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Art {
    fn at(&self, x: i32, y: i32) -> [f32; 4] {
        let i = ((y.clamp(0, self.h as i32 - 1) as u32 * self.w + x.clamp(0, self.w as i32 - 1) as u32) * 4) as usize;
        [0, 1, 2, 3].map(|c| self.bgra[i + c] as f32)
    }
    /// Another size. Every pixel is the average of what it covers, or lies between its neighbours if there is less than one.
    pub fn scaled(&self, w: u32, h: u32) -> Art {
        if (w, h) == (self.w, self.h) || self.w == 0 || self.h == 0 {
            return self.clone();
        }
        // One direction after the other: which pixels go into each, and how much of them.
        let parts = |from: u32, to: u32| -> Vec<Vec<(i32, f32)>> {
            let k = from as f32 / to as f32;
            (0..to)
                .map(|i| {
                    if k > 1.0 {
                        let (a, b) = (i as f32 * k, (i + 1) as f32 * k);
                        (a as i32..(b.ceil() as i32).min(from as i32)).map(|p| (p, ((p + 1) as f32).min(b) - (p as f32).max(a))).filter(|p| p.1 > 0.0).map(|p| (p.0, p.1 / k)).collect()
                    } else {
                        let c = (i as f32 + 0.5) * k - 0.5;
                        let t = c - c.floor();
                        vec![(c.floor() as i32, 1.0 - t), (c.floor() as i32 + 1, t)]
                    }
                })
                .collect()
        };
        let (across, down) = (parts(self.w, w), parts(self.h, h));
        let mut mid = vec![[0f32; 4]; (w * self.h) as usize];
        for y in 0..self.h {
            for (x, p) in across.iter().enumerate() {
                let s = &mut mid[(y * w) as usize + x];
                for (from, much) in p {
                    let v = self.at(*from, y as i32);
                    (0..4).for_each(|c| s[c] += v[c] * much);
                }
            }
        }
        let mut bgra = Vec::with_capacity((w * h * 4) as usize);
        for p in &down {
            for x in 0..w {
                let mut s = [0f32; 4];
                for (from, much) in p {
                    let v = mid[(from.clamp(&0, &(self.h as i32 - 1)) * w as i32) as usize + x as usize];
                    (0..4).for_each(|c| s[c] += v[c] * much);
                }
                bgra.extend(s.map(|v| (v + 0.5) as u8));
            }
        }
        Art { w, h, bgra }
    }
    /// Where there is anything to see: left, top, right, bottom.
    fn bounds(&self) -> Option<[u32; 4]> {
        let mut b = [self.w, self.h, 0, 0];
        for (i, p) in self.bgra.as_chunks::<4>().0.iter().enumerate() {
            if p[3] > 24 {
                let (x, y) = (i as u32 % self.w, i as u32 / self.w);
                b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
            }
        }
        (b[2] > b[0]).then_some(b)
    }
    fn cut(&self, b: [u32; 4]) -> Art {
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        let line = |y: u32| ((y * self.w + b[0]) * 4) as usize..((y * self.w + b[2]) * 4) as usize;
        Art { w, h, bgra: (b[1]..b[3]).flat_map(|y| self.bgra[line(y)].iter().copied()).collect() }
    }
}

/// Something to draw on, in floating point: several thin layers of glass would show steps otherwise.
struct Canvas {
    side: u32,
    /// Premultiplied red, green, blue, alpha.
    px: Vec<[f32; 4]>,
}
impl Canvas {
    fn new(side: u32) -> Canvas {
        Canvas { side, px: vec![[0.0; 4]; (side * side) as usize] }
    }
    fn lay(&mut self, paint: impl Fn(f32, f32) -> Paint) {
        for (i, d) in self.px.iter_mut().enumerate() {
            let (x, y) = ((i as u32 % self.side) as f32 + 0.5, (i as u32 / self.side) as f32 + 0.5);
            let [r, g, b, a] = paint(x, y);
            if a > 0.0 {
                let a = a.min(1.0);
                let top = [r * a, g * a, b * a, a];
                (0..4).for_each(|c| d[c] = top[c] + d[c] * (1.0 - a));
            }
        }
    }
    fn done(self) -> Art {
        let bgra = self.px.iter().flat_map(|p| [p[2], p[1], p[0], p[3]].map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)).collect();
        Art { w: self.side, h: self.side, bgra }
    }
}

// Shapes, as the distance to their edge: negative inside.

fn block(x: f32, y: f32, l: f32, t: f32, r: f32, b: f32, round: f32) -> f32 {
    let (qx, qy) = ((x - (l + r) / 2.0).abs() - (r - l) / 2.0 + round, (y - (t + b) / 2.0).abs() - (b - t) / 2.0 + round);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - round
}
/// Rounder than a square with round corners: the curve begins right at the middle of a side.
fn squircle(x: f32, y: f32, half: f32) -> f32 {
    let (x, y) = (((x - 128.0) / half).abs(), ((y - 128.0) / half).abs());
    ((x.powi(5) + y.powi(5)).powf(0.2) - 1.0) * half
}
fn inside(d: f32) -> f32 {
    (0.5 - d).clamp(0.0, 1.0)
}
fn shadow(d: f32, soft: f32, dark: f32) -> Paint {
    [0.0, 0.0, 0.0, (1.0 - smooth(-soft, soft, d)) * dark]
}

/// Half the width of a tile.
const HALF: f32 = 110.0;

/// The icon of a program on a tile. One that is a full square already becomes the tile itself.
pub fn tile(icon: &Art) -> Option<Art> {
    let icon = icon.cut(icon.bounds()?);
    let px = icon.bgra.as_chunks::<4>().0;
    let solid = px.iter().filter(|p| p[3] > 200).count() as f32 / px.len() as f32;
    let full = solid > 0.9 && icon.w.abs_diff(icon.h) * 12 <= icon.w.max(icon.h);
    let seen: Vec<&[u8; 4]> = px.iter().filter(|p| p[3] > 120).collect();
    let mean = |v: &mut dyn Iterator<Item = &[u8; 4]>| {
        let (mut s, mut n) = ([0f32; 3], 0f32);
        for p in v {
            (0..3).for_each(|c| s[c] += p[2 - c] as f32 / p[3] as f32);
            n += 1.0;
        }
        s.map(|v| (v / n.max(1.0)).min(1.0))
    };
    let all = mean(&mut seen.iter().copied());
    let light = all[0] * 0.3 + all[1] * 0.59 + all[2] * 0.11;
    let (top, bottom) = if full {
        // What shows through where its own corners are rounder than ours.
        let w = icon.w as usize;
        let edge = mean(&mut px.iter().enumerate().filter(|(i, p)| p[3] > 200 && (i % w < 3 || i % w + 3 >= w || i / w < 3 || i / w + 3 >= icon.h as usize)).map(|p| p.1));
        (edge, edge)
    } else if light > 0.78 {
        (rgb(0x3c3e46), rgb(0x1d1e23))
    } else {
        (rgb(0xffffff), rgb(0xe4e7ee))
    };
    let side = if full { HALF * 2.0 } else { HALF * 1.42 };
    let k = side / icon.w.max(icon.h) as f32;
    let small = icon.scaled(((icon.w as f32 * k) as u32).max(1), ((icon.h as f32 * k) as u32).max(1));
    let (left, up) = (((SIDE - small.w) / 2) as i32, ((SIDE - small.h) / 2) as i32);
    let mut c = Canvas::new(SIDE);
    c.lay(|x, y| shadow(squircle(x, y - 5.0, HALF), 9.0, 0.34));
    c.lay(|x, y| with(mix(top, bottom, (y - 18.0) / 220.0), inside(squircle(x, y, HALF))));
    c.lay(|x, y| {
        let (px, py) = (x as i32 - left, y as i32 - up);
        if px < 0 || py < 0 || px >= small.w as i32 || py >= small.h as i32 {
            return [0.0; 4];
        }
        let p = small.at(px, py);
        if p[3] == 0.0 {
            return [0.0; 4];
        }
        [p[2] / p[3], p[1] / p[3], p[0] / p[3], p[3] / 255.0 * inside(squircle(x, y, HALF))]
    });
    // Light falls on the upper edge, as on everything else here.
    c.lay(|x, y| {
        let d = squircle(x, y, HALF);
        let line = inside(d) * inside(-d - 2.2);
        with([1.0; 3], line * (0.55 * (1.0 - (y - 18.0) / 150.0)).max(0.0))
    });
    Some(c.done())
}

/// A folder of glass, with a sheet in it and a sign on its front. Of `sign` only the alpha counts.
pub fn folder(col: Color, sign: Option<&Art>) -> Art {
    let base = [col.r, col.g, col.b];
    let (white, black) = ([1.0; 3], [0.0; 3]);
    let back = |x: f32, y: f32| {
        let tab = block(x, y, 18.0, 28.0, 112.0, 110.0, 13.0);
        // The slope from the tab down to the edge of the back.
        let slope = ((x - 104.0) * 0.55 + (y - 28.0) * -0.835).max(28.0 - y).max(x - 140.0).max(y - 80.0);
        tab.min(slope.max(90.0 - x)).min(block(x, y, 18.0, 40.0, 238.0, 200.0, 13.0))
    };
    let front = |x: f32, y: f32| block(x, y, 12.0, 84.0, 244.0, 226.0, 14.0);
    let mut c = Canvas::new(SIDE);
    c.lay(|x, y| shadow(front(x, y - 6.0), 11.0, 0.32));
    c.lay(|x, y| with(mix(mix(base, black, 0.14), mix(base, black, 0.36), (y - 28.0) / 150.0), inside(back(x, y))));
    c.lay(|x, y| with(mix(white, mix(base, white, 0.72), (y - 58.0) / 130.0), inside(block(x, y, 32.0, 58.0, 224.0, 200.0, 10.0)) * 0.93));
    // The glass lets what is behind it shine through at the top.
    c.lay(|x, y| {
        let t = (y - 84.0) / 142.0;
        with(mix(mix(base, white, 0.42), base, t), inside(front(x, y)) * (0.72 + 0.27 * t.clamp(0.0, 1.0)))
    });
    c.lay(|x, y| {
        let d = front(x, y);
        with(white, inside(d) * inside(-d - 2.0) * (0.75 - 0.5 * (y - 84.0) / 142.0))
    });
    if let Some(s) = sign.and_then(|s| Some(s.cut(s.bounds()?))) {
        let k = 74.0 / s.w.max(s.h) as f32;
        let s = s.scaled(((s.w as f32 * k) as u32).max(1), ((s.h as f32 * k) as u32).max(1));
        let (left, up) = ((SIDE as i32 - s.w as i32) / 2, 155 - s.h as i32 / 2);
        let on = |x: f32, y: f32| {
            let (px, py) = (x as i32 - left, y as i32 - up);
            let there = px >= 0 && py >= 0 && px < s.w as i32 && py < s.h as i32;
            if there {
                s.at(px, py)[3] / 255.0
            } else {
                0.0
            }
        };
        // The lines of the font are thin. Here they have to be seen from afar.
        let bold = |x: f32, y: f32| [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)].iter().map(|o| on(x + o.0, y + o.1)).fold(0.0, f32::max);
        c.lay(|x, y| with(mix(base, black, 0.55), bold(x, y - 3.0) * 0.30));
        c.lay(|x, y| with(white, bold(x, y) * 0.97));
    }
    c.done()
}

/// The wallpapers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Paper {
    Waves,
    Glow,
    Dunes,
    Peaks,
    Petals,
    Ribbons,
}
impl Paper {
    pub const ALL: [Paper; 6] = [Paper::Waves, Paper::Glow, Paper::Dunes, Paper::Peaks, Paper::Petals, Paper::Ribbons];
    /// In file names and in the settings.
    pub fn id(self) -> &'static str {
        match self {
            Paper::Waves => "waves",
            Paper::Glow => "glow",
            Paper::Dunes => "dunes",
            Paper::Peaks => "peaks",
            Paper::Petals => "petals",
            Paper::Ribbons => "ribbons",
        }
    }
    pub fn find(id: &str) -> Option<Paper> {
        Paper::ALL.into_iter().find(|p| p.id() == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(w: u32, h: u32, p: [u8; 4]) -> Art {
        Art { w, h, bgra: p.repeat((w * h) as usize) }
    }
    fn px(a: &Art, x: u32, y: u32) -> [u8; 4] {
        a.bgra[((y * a.w + x) * 4) as usize..][..4].try_into().unwrap()
    }
    /// Something round in the middle of nothing.
    fn dot(side: u32, r: f32, p: [u8; 4]) -> Art {
        let c = side as f32 / 2.0;
        let on = |i: u32| ((i % side) as f32 + 0.5 - c).hypot((i / side) as f32 + 0.5 - c) < r;
        Art { w: side, h: side, bgra: (0..side * side).flat_map(|i| if on(i) { p } else { [0; 4] }).collect() }
    }

    #[test]
    fn another_size_keeps_the_colour() {
        for (w, h) in [(16, 16), (7, 33), (300, 5), (64, 64)] {
            let a = plain(64, 64, [10, 100, 200, 255]).scaled(w, h);
            assert_eq!((a.w, a.h, a.bgra.len()), (w, h, (w * h * 4) as usize));
            assert!(a.bgra.as_chunks::<4>().0.iter().all(|p| *p == [10, 100, 200, 255]), "{w}x{h}");
        }
        // Half of it is there: half as much of everything.
        let mut two = plain(2, 1, [0; 4]);
        two.bgra[..4].copy_from_slice(&[200, 100, 50, 255]);
        assert_eq!(two.scaled(1, 1).bgra, [100, 50, 25, 128]);
    }
    #[test]
    fn a_square_icon_becomes_the_tile() {
        let t = tile(&plain(48, 48, [40, 60, 230, 255])).unwrap();
        assert_eq!((t.w, t.h), (SIDE, SIDE));
        assert_eq!(px(&t, 128, 128), [40, 60, 230, 255]);
        assert_eq!(px(&t, 30, 128)[3], 255, "up to its edge");
        assert!(px(&t, 24, 24)[3] < 60, "but not into the corner");
    }
    #[test]
    fn any_other_lies_on_a_plate() {
        // A small dark dot in a large picture: it must not stay small.
        let t = tile(&dot(256, 12.0, [30, 30, 30, 255])).unwrap();
        assert_eq!(px(&t, 128, 128), [30, 30, 30, 255]);
        assert_eq!(px(&t, 70, 128), [30, 30, 30, 255], "grown");
        assert!(px(&t, 128, 32)[0] > 230, "white behind it");
        // A white one would not be seen on white.
        let t = tile(&dot(64, 30.0, [255; 4])).unwrap();
        assert!(px(&t, 128, 32)[0] < 90);
        assert!(tile(&plain(32, 32, [0; 4])).is_none(), "nothing to see");
    }
    #[test]
    fn a_folder_has_its_colour_and_its_sign() {
        let blue = Color::parse("#3478f6").unwrap();
        let (bare, signed) = (folder(blue, None), folder(blue, Some(&dot(40, 18.0, [255; 4]))));
        let p = px(&bare, 128, 200);
        assert!(p[0] > p[2] && p[3] > 240, "{p:?}");
        assert_eq!(px(&bare, 4, 4)[3], 0);
        assert!(px(&signed, 128, 155).iter().all(|v| *v > 245), "white on it");
        assert_eq!(px(&bare, 128, 70), px(&signed, 128, 70), "and nothing else changes");
    }
    #[test]
    fn wallpapers_have_names() {
        for p in Paper::ALL {
            assert_eq!(Paper::find(p.id()), Some(p));
        }
        assert_eq!(Paper::find("photo"), None);
    }
}
