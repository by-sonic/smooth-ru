//! Pictures for the desktop: programs on tiles of one shape, folders of glass, and wallpapers. All of them are drawn here, so nothing
//! has to be shipped and nothing belongs to anybody else.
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

/// A wallpaper of any size, for the day or for the evening. Uses all processors for a moment.
pub fn paper(p: Paper, dark: bool, w: u32, h: u32) -> Art {
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    let wide = w as f32 / h.max(1) as f32;
    let draw: &(dyn Fn(f32, f32) -> [f32; 3] + Sync) = match p {
        Paper::Waves => &|x, y| waves(x, y, dark, h as f32),
        Paper::Glow => &|x, y| glow(x, y, dark),
        Paper::Dunes => &|x, y| dunes(x, y, dark, h as f32),
        Paper::Peaks => &|x, y| peaks(x, y, dark, h as f32),
        Paper::Petals => &|x, y| petals(x, y, dark, h as f32),
        Paper::Ribbons => &|x, y| ribbons(x, y, dark, h as f32),
    };
    let lines = 16;
    let work = std::sync::Mutex::new(bgra.chunks_mut((w * 4 * lines) as usize).enumerate());
    let n = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| loop {
                let Some((i, part)) = work.lock().unwrap().next() else { break };
                for (n, px) in part.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let (x, y) = (n as u32 % w, i as u32 * lines + n as u32 / w);
                    // Whatever the shape of the screen, the middle stays the middle.
                    let c = draw((x as f32 + 0.5) / h as f32 - wide / 2.0, (y as f32 + 0.5) / h as f32);
                    // A little noise, or the long gradients would show steps.
                    let r = rough(x, y) - 0.5;
                    *px = [c[2], c[1], c[0], 1.0].map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5 + r) as u8);
                    px[3] = 255;
                }
            });
        }
    });
    Art { w, h, bgra }
}
fn rough(x: u32, y: u32) -> f32 {
    let mut v = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77);
    v = (v ^ v >> 15).wrapping_mul(0x2c1b_3c6d);
    v = (v ^ v >> 12).wrapping_mul(0x297a_2d39);
    (v ^ v >> 15) as f32 / u32::MAX as f32
}
/// Smooth ups and downs along a line, 0–1.
fn noise(x: f32, seed: u32) -> f32 {
    let (i, t) = (x.floor(), x - x.floor());
    let at = |i: f32| rough((i as i32 as u32).wrapping_add(7919), seed);
    let t = t * t * (3.0 - 2.0 * t);
    at(i) + (at(i + 1.0) - at(i)) * t
}

/// Sheets of paper cut in waves, one in front of the other.
fn waves(x: f32, y: f32, dark: bool, h: f32) -> [f32; 3] {
    const DAY: [(u32, u32); 7] = [(0x9fd3ff, 0xffd9c4), (0x6db7ff, 0xffb9a8), (0x4b8df8, 0xff8fa0), (0x5a63ee, 0xf56aa6), (0x6b46d8, 0xd9539f), (0x4a35b4, 0xa43f9c), (0x2f2a86, 0x6b3390)];
    const NIGHT: [(u32, u32); 7] = [(0x1d2658, 0x46285e), (0x1c3480, 0x6a2f70), (0x2140a8, 0x8a3478), (0x3a3cb4, 0x9a3478), (0x3c2c92, 0x742a74), (0x261f6a, 0x4c2160), (0x151542, 0x2b1742)];
    let set = if dark { NIGHT } else { DAY };
    // Leaning a little, so that nothing lies level.
    let (u, v) = (x * 0.94 + y * 0.34, y * 0.94 - x * 0.34);
    let of = |k: usize| {
        let (a, b) = set[k];
        mix(rgb(a), rgb(b), 0.5 + u * 0.62 + (v - 0.5) * 0.25)
    };
    let mut c = mix(of(0), [1.0; 3], if dark { 0.0 } else { 0.25 * (1.0 - y) });
    for k in 1..7 {
        let f = k as f32;
        let (a, p) = (0.105 - f * 0.007, f * 1.9);
        let edge = -0.10 + f * 0.158 + a * (u * 2.1 + p).sin() + 0.034 * (u * 4.7 + p * 2.3).sin();
        let lean = a * 2.1 * (u * 2.1 + p).cos() + 0.034 * 4.7 * (u * 4.7 + p * 2.3).cos();
        let d = (v - edge) / (1.0 + lean * lean).sqrt();
        // It throws a shadow on what is behind it, and its own edge catches the light.
        c = mix(c, [0.0, 0.0, if dark { 0.05 } else { 0.18 }], (d.min(0.0) * 13.0).exp() * if dark { 0.34 } else { 0.24 });
        let own = mix(of(k), [1.0; 3], (-d.max(0.0) * 9.0).exp() * if dark { 0.13 } else { 0.26 });
        c = mix(c, own, d * h + 0.5);
    }
    c
}

/// Large soft lights that run into each other.
fn glow(x: f32, y: f32, dark: bool) -> [f32; 3] {
    const DAY: [(f32, f32, f32, u32); 7] = [
        (-0.75, 0.10, 0.52, 0x7cc7ff),
        (0.05, -0.05, 0.50, 0xc9b6ff),
        (0.80, 0.15, 0.50, 0xffb3c8),
        (-0.55, 0.85, 0.50, 0x5e8bff),
        (0.15, 0.60, 0.36, 0xff9d7a),
        (0.75, 0.90, 0.52, 0xffcf87),
        (-0.15, 1.05, 0.40, 0xb06bf0),
    ];
    const NIGHT: [(f32, f32, f32, u32); 7] = [
        (-0.75, 0.10, 0.52, 0x0c1a3f),
        (0.05, -0.05, 0.50, 0x24145a),
        (0.80, 0.15, 0.50, 0x4a1650),
        (-0.55, 0.85, 0.50, 0x123a8c),
        (0.15, 0.60, 0.36, 0xa0306a),
        (0.75, 0.90, 0.52, 0x7a2c2e),
        (-0.15, 1.05, 0.40, 0x3a1c92),
    ];
    // Bent, or one would see that they are circles.
    let (u, v) = (x + 0.10 * (y * 4.1 + 0.6).sin() + 0.04 * (y * 9.0 + x * 3.0).sin(), y + 0.11 * (x * 3.3 + 1.1).sin() + 0.03 * (x * 8.0 - y * 4.0).cos());
    let (mut s, mut n) = ([0f32; 3], 0f32);
    for (bx, by, r, col) in if dark { NIGHT } else { DAY } {
        let d = ((u - bx).powi(2) + (v - by).powi(2)) / (r * r);
        let much = (-d * 2.2).exp() + 1e-5;
        let c = rgb(col);
        (0..3).for_each(|i| s[i] += c[i] * much);
        n += much;
    }
    s.map(|v| v / n)
}

/// Sand, with the sun low above it, or the moon.
fn dunes(x: f32, y: f32, dark: bool, h: f32) -> [f32; 3] {
    let (high, low, light, lit, shade, haze) = if dark { (0x0b1230, 0x3b3a6e, 0xe8ecff, 0x6c6fa8, 0x171a3c, 0x3f4076) } else { (0x4e8fd6, 0xffd7ae, 0xfff3d6, 0xffc58a, 0x9a4a3c, 0xffcfa6) };
    let mut c = mix(rgb(high), rgb(low), smooth(-0.05, 0.62, y));
    let away = ((x - 0.42).powi(2) + (y - if dark { 0.20 } else { 0.40 }).powi(2)).sqrt();
    let disc = if dark { 0.034 } else { 0.045 };
    c = mix(c, rgb(light), (-away * if dark { 7.0 } else { 4.2 }).exp() * 0.75);
    c = mix(c, rgb(light), (disc - away) * h + 0.5);
    if dark && y < 0.5 {
        // A few stars, each on its own spot of a coarse grid.
        let (gx, gy) = ((x + 4.0) * 26.0, y * 26.0);
        let (sx, sy) = (rough(gx as u32, gy as u32), rough(gy as u32, gx as u32 + 99));
        let d = (gx.fract() - sx * 0.8 - 0.1).hypot(gy.fract() - sy * 0.8 - 0.1) / 26.0;
        c = mix(c, [1.0; 3], (0.0011 * (0.4 + sx) - d) * h * 0.9 * (1.0 - y * 2.0) * f32::from(sy > 0.45));
    }
    for k in 0..5 {
        let f = k as f32;
        let rise = |x: f32| {
            let u = x * (1.15 - f * 0.12) + f * 2.37;
            // A long slope with the wind, a short one behind the crest.
            let saw = (u * 1.9 + 0.55 * (u * 1.9).sin()).sin();
            0.50 + f * 0.105 - (0.050 + f * 0.012) * saw - 0.018 * (u * 5.3 + f).sin()
        };
        let edge = rise(x);
        let lean = (rise(x + 0.004) - rise(x - 0.004)) / 0.008;
        let d = (y - edge) / (1.0 + lean * lean).sqrt();
        if d * h < -0.5 {
            continue;
        }
        // The light comes from the right. Down the slope it becomes shade, along a line that bends.
        let fold = smooth(-0.10, 0.16, d - 0.05 - 0.05 * (x * 5.0 + f * 1.7).sin() + lean * 0.35);
        let far = 1.0 - f / 4.6;
        let own = mix(mix(rgb(lit), rgb(shade), fold * 0.80 + f * 0.05), rgb(haze), far * 0.62);
        let own = mix(own, rgb(light), (-d.max(0.0) * 60.0).exp() * 0.28);
        c = mix(c, own, d * h + 0.5);
    }
    c
}

/// Mountains behind each other, each fainter than the one before it, and a lake.
fn peaks(x: f32, y: f32, dark: bool, h: f32) -> [f32; 3] {
    let shore = 0.735;
    let sky = |y: f32| {
        if dark {
            mix(mix(rgb(0x0a1230), rgb(0x2a2f66), y / 0.45), rgb(0x8a4f7c), smooth(0.38, 0.72, y))
        } else {
            mix(mix(rgb(0x5aa0e6), rgb(0xbfe0fb), y / 0.45), rgb(0xffe3cf), smooth(0.40, 0.72, y))
        }
    };
    let land = |x: f32, y: f32| {
        let mut c = sky(y);
        for k in 0..5 {
            let f = k as f32;
            let seed = 11 + k * 7;
            let rise = |x: f32| {
                let u = (x + 9.0) * (1.5 + f * 0.35);
                let mut v = 0.0;
                // Sharp at the top: every step is folded at its middle.
                for (o, a) in [(1.0, 0.5), (2.1, 0.26), (4.3, 0.13), (8.9, 0.065), (18.0, 0.03)] {
                    v += a * (1.0 - (noise(u * o, seed + o as u32) * 2.0 - 1.0).abs());
                }
                0.70 + f * 0.018 - (0.42 - f * 0.075) * v.powf(1.5)
            };
            let edge = rise(x);
            let lean = (rise(x + 0.003) - rise(x - 0.003)) / 0.006;
            let d = (y - edge) / (1.0 + lean * lean).sqrt();
            let t = f / 4.0;
            let (near, side) = if dark { (rgb(0x0b0f26), rgb(0x3d3a72)) } else { (rgb(0x1f4360), rgb(0x8fb6d6)) };
            let own = mix(side, near, t);
            // Lit from above: brighter along the ridge.
            let own = mix(own, sky(0.62), (0.10 + 0.22 * (-d.max(0.0) * 26.0).exp()) * (1.0 - t * 0.7));
            // Mist lies in the valleys.
            let own = mix(own, sky(0.70), smooth(edge, shore + 0.01, y) * (0.62 - t * 0.45));
            c = mix(c, own, d * h + 0.5);
        }
        c
    };
    if y < shore {
        return land(x, y);
    }
    let down = (y - shore) / (1.0 - shore);
    // Small waves: closer ones are longer and shake the picture more.
    let shake = ((y * 260.0 / (0.25 + down)).sin() + (y * 97.0 + x * 7.0).sin()) * 0.0035 * (0.2 + down);
    let seen = land(x + shake, (shore - (y - shore) * 0.92 + shake * 0.5).max(0.0));
    let deep = if dark { rgb(0x0a0f28) } else { rgb(0x2f6a94) };
    let c = mix(seen, deep, 0.16 + down * 0.42);
    mix(c, sky(0.68), (-down * 38.0).exp() * 0.5)
}

/// The leaves of a large flower that grows from below the screen.
fn petals(x: f32, y: f32, dark: bool, h: f32) -> [f32; 3] {
    let (inner, outer, back, far) = if dark { (0x2a1030, 0xc2415e, 0x0d0a1c, 0x2a1530) } else { (0xb5281e, 0xffb45e, 0xfff0dc, 0xffcf9e) };
    let mut c = mix(rgb(back), rgb(far), smooth(0.2, 1.2, (x * x * 0.6 + (y - 0.1) * (y - 0.1)).sqrt()));
    let (cx, cy) = (x, y - 1.12);
    // Those at the back first, from both sides towards the middle.
    for (ring, n, long, wide) in [(0, 9, 1.22, 0.33), (1, 8, 0.98, 0.29), (2, 7, 0.72, 0.23)] {
        for i in 0..n {
            let i = if i % 2 == 0 { i / 2 } else { n - 1 - i / 2 };
            let turn = (i as f32 - (n - 1) as f32 / 2.0) * (2.75 / n as f32) + 0.06 * ring as f32;
            let (s, co) = turn.sin_cos();
            // Along the leaf, and across it.
            let (l, a) = (cx * s - cy * co, cx * co + cy * s);
            let t = l / long;
            if !(0.0..=1.4).contains(&t) {
                continue;
            }
            // Past its tip only its shadow is left.
            let past = (l - long).max(0.0);
            let t = t.min(1.0);
            let half = wide * (t.powf(0.85) * std::f32::consts::PI).sin().max(0.0).powf(0.72);
            let d = if past > 0.0 { a.hypot(past) } else { a.abs() - half };
            if d > 0.3 {
                continue;
            }
            let own = mix(rgb(inner), rgb(outer), (t * 1.15 + ring as f32 * 0.10 - 0.08).max(0.0).powf(1.25));
            // Bent like a spoon: one half looks to the light.
            let own = mix(own, [1.0, 0.95, 0.88], (0.5 + a / (half + 0.02) * 0.5) * if dark { 0.10 } else { 0.24 } * t);
            // Along its middle a soft fold.
            let own = mix(own, rgb(inner), (-a.abs() * 30.0).exp() * 0.20);
            let own = mix(own, [1.0, 0.93, 0.85], (d.min(0.0) * 46.0).exp() * if dark { 0.22 } else { 0.42 });
            c = mix(c, mix(c, rgb(inner), 0.6), (-d.max(0.0) * 24.0).exp() * if dark { 0.45 } else { 0.30 });
            c = mix(c, own, (0.5 - d * h).clamp(0.0, 1.0) * 0.95);
        }
    }
    c
}

/// Ribbons of glass across the screen.
fn ribbons(x: f32, y: f32, dark: bool, h: f32) -> [f32; 3] {
    let (a, b) = if dark { (0x050b1e, 0x101f4a) } else { (0xdff1ff, 0x9cc8f5) };
    let mut c = mix(rgb(a), rgb(b), 0.5 + (y - 0.5) * 0.8 + x * 0.25);
    const DAY: [u32; 6] = [0x6fb6ff, 0x3f8bff, 0x7fd8f0, 0x5f7bff, 0xa9c8ff, 0x2f6cf0];
    const NIGHT: [u32; 6] = [0x1c4fb8, 0x2f7bff, 0x1a8fb0, 0x3a45c8, 0x5a7fe0, 0x1b49c0];
    let set = if dark { NIGHT } else { DAY };
    for (k, col) in set.into_iter().enumerate() {
        let f = k as f32;
        let u = x * 1.25 + f * 0.41;
        let middle = 0.16 + f * 0.145 + 0.21 * (u * 1.7 + f * 0.9).sin() + 0.045 * (u * 4.1 - f).sin();
        let lean = 1.25 * (0.21 * 1.7 * (u * 1.7 + f * 0.9).cos() + 0.045 * 4.1 * (u * 4.1 - f).cos());
        let half = 0.085 + 0.055 * (u * 1.3 + f * 2.0).cos();
        let d = (y - middle) / (1.0 + lean * lean).sqrt();
        let t = d / half;
        let out = (t.abs() - 1.0) * half;
        // Its shadow, a little below it.
        c = mix(c, if dark { [0.0, 0.0, 0.04] } else { [0.10, 0.25, 0.55] }, (-(out + 0.0).max(0.0) * 22.0).exp() * if d > 0.0 { 0.20 } else { 0.06 });
        if out * h > 1.0 {
            continue;
        }
        let own = mix(rgb(col), [1.0; 3], if dark { 0.05 } else { 0.22 } + 0.30 * smooth(0.2, -1.0, t));
        let mut own = mix(own, rgb(col).map(|v| v * 0.72), smooth(0.1, 1.0, t) * 0.55);
        // Thick glass gathers the light along both edges.
        own = mix(own, [1.0; 3], (-(1.0 - t.abs()) * half * 95.0).exp() * if t < 0.0 { 0.75 } else { 0.35 });
        own = mix(own, [1.0; 3], (-((t + 0.55) * 7.0).powi(2)).exp() * if dark { 0.16 } else { 0.34 });
        c = mix(c, own, (0.5 - out * h).clamp(0.0, 1.0) * 0.80);
    }
    c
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
    fn wallpapers_for_any_screen() {
        for p in Paper::ALL {
            assert_eq!(Paper::find(p.id()), Some(p));
            let light = |a: &Art| a.bgra.iter().map(|v| *v as u64).sum::<u64>() / a.bgra.len() as u64;
            let (day, night) = (paper(p, false, 192, 108), paper(p, true, 192, 108));
            assert_eq!(day.bgra.len(), 192 * 108 * 4);
            assert!(day.bgra.as_chunks::<4>().0.iter().all(|q| q[3] == 255));
            assert!(light(&day) > light(&night) + 25, "{p:?}: {} and {}", light(&day), light(&night));
            for (w, h) in [(1, 1), (108, 192), (344, 72)] {
                assert_eq!(paper(p, true, w, h).bgra.len(), (w * h * 4) as usize);
            }
        }
        assert_eq!(Paper::find("photo"), None);
    }
}
