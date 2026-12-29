//! The corners of the screen: something happens when the pointer is pushed into one of them and stays there for a moment.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}
impl Which {
    pub const ALL: [Which; 4] = [Which::TopLeft, Which::TopRight, Which::BottomLeft, Which::BottomRight];
}
/// `left, top, right, bottom` of a screen on the desktop.
pub type Area = (i32, i32, i32, i32);

/// The pointer stops at the last pixel. One more for those that do not get quite there.
const NEAR: i32 = 2;
/// It has to go this far away before the same corner counts again.
const AWAY: i32 = 60;

fn corner(a: Area, w: Which) -> (i32, i32) {
    let x = if matches!(w, Which::TopLeft | Which::BottomLeft) { a.0 } else { a.2 - 1 };
    let y = if matches!(w, Which::TopLeft | Which::TopRight) { a.1 } else { a.3 - 1 };
    (x, y)
}
fn far((x, y): (i32, i32), (cx, cy): (i32, i32)) -> i32 {
    (x - cx).abs().max((y - cy).abs())
}
/// The corner the pointer is in. Not one where it can go on to the next screen: nobody stops there on purpose.
fn at(p: (i32, i32), screens: &[Area]) -> Option<(usize, Which)> {
    let on = |x: i32, y: i32| screens.iter().any(|a| (a.0..a.2).contains(&x) && (a.1..a.3).contains(&y));
    screens.iter().enumerate().find_map(|(n, a)| {
        Which::ALL.into_iter().find_map(|w| {
            let (x, y) = corner(*a, w);
            let (dx, dy) = (if x == a.0 { -1 } else { 1 }, if y == a.1 { -1 } else { 1 });
            (far(p, (x, y)) < NEAR && !on(x + dx, y) && !on(x, y + dy)).then_some((n, w))
        })
    })
}

#[derive(Default)]
pub struct Corners {
    /// Where the pointer rests, and since when. Without a time it has to leave first.
    rests: Option<((usize, Which), Option<Instant>)>,
}
impl Corners {
    /// Where the pointer is now. `busy`: something is being dragged, or a game has the pointer. Says when it is time.
    pub fn step(&mut self, p: (i32, i32), screens: &[Area], busy: bool, wait: Duration, now: Instant) -> Option<(usize, Which)> {
        let here = at(p, screens);
        match self.rests {
            // Letting go of a window in the corner is no wish either.
            Some((c, None)) if screens.get(c.0).is_some_and(|a| far(p, corner(*a, c.1)) < AWAY) => return None,
            Some((c, Some(since))) if here == Some(c) && !busy => {
                if now - since < wait {
                    return None;
                }
                self.rests = Some((c, None));
                return Some(c);
            }
            _ => {}
        }
        self.rests = here.map(|c| (c, (!busy).then_some(now)));
        // Whoever does not want to wait does not wait for the next look either.
        self.rests.filter(|r| wait.is_zero() && r.1.is_some()).map(|r| {
            self.rests = Some((r.0, None));
            r.0
        })
    }
    /// How soon to look again: often only close to a corner.
    pub fn pace(p: (i32, i32), screens: &[Area]) -> Duration {
        let close = screens.iter().any(|a| Which::ALL.into_iter().any(|w| far(p, corner(*a, w)) < 300));
        Duration::from_millis(if close { 30 } else { 120 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Which::*;
    const ONE: [Area; 1] = [(0, 0, 1920, 1080)];
    const WAIT: Duration = Duration::from_millis(250);
    /// Goes through places at times, in milliseconds, and says at which of them something happened.
    fn go(screens: &[Area], way: &[(u64, (i32, i32), bool)]) -> Vec<(u64, usize, Which)> {
        let (mut c, start) = (Corners::default(), Instant::now());
        way.iter().filter_map(|(t, p, busy)| c.step(*p, screens, *busy, WAIT, start + Duration::from_millis(*t)).map(|(n, w)| (*t, n, w))).collect()
    }
    #[test]
    fn it_takes_a_moment_and_happens_once() {
        let rest = |p, busy| (0..100).map(|i| (i * 30, p, busy)).collect::<Vec<_>>();
        assert_eq!(go(&ONE, &rest((0, 0), false)), [(270, 0, TopLeft)]);
        assert_eq!(go(&ONE, &rest((1918, 1079), false)), [(270, 0, BottomRight)], "a pixel short");
        assert!(go(&ONE, &rest((1900, 1079), false)).is_empty() && go(&ONE, &rest((500, 0), false)).is_empty());
        // On the way past it.
        assert!(go(&ONE, &[(0, (300, 0), false), (30, (0, 0), false), (60, (0, 40), false), (400, (0, 400), false)]).is_empty());
    }
    #[test]
    fn once_more_only_after_leaving() {
        let way =
            [(0, (0, 0), false), (300, (0, 0), false), (400, (20, 20), false), (500, (0, 0), false), (900, (0, 0), false), (1000, (200, 200), false), (1100, (0, 0), false), (1400, (0, 0), false)];
        assert_eq!(go(&ONE, &way), [(300, 0, TopLeft), (1400, 0, TopLeft)], "a trembling hand does not count twice");
        let way = [(0, (0, 0), false), (300, (0, 0), false), (330, (1919, 0), false), (600, (1919, 0), false)];
        assert_eq!(go(&ONE, &way), [(300, 0, TopLeft), (600, 0, TopRight)], "the next corner is another matter");
    }
    #[test]
    fn a_window_dragged_into_a_corner_is_only_that() {
        let way = [(0, (0, 0), true), (300, (0, 0), true), (400, (0, 0), false), (900, (0, 0), false)];
        assert!(go(&ONE, &way).is_empty(), "not even when it is let go there");
        let way = [(0, (0, 0), true), (300, (300, 300), false), (400, (0, 0), false), (700, (0, 0), false)];
        assert_eq!(go(&ONE, &way), [(700, 0, TopLeft)]);
    }
    #[test]
    fn no_corner_between_two_screens() {
        // The second one is to the right, and lower.
        let two = [(0, 0, 1920, 1080), (1920, 300, 3840, 1380)];
        let all: Vec<_> = two.iter().enumerate().flat_map(|(n, a)| Which::ALL.map(|w| (n, w, at(corner(*a, w), &two).is_some()))).filter(|x| x.2).map(|x| (x.0, x.1)).collect();
        assert_eq!(all, [(0, TopLeft), (0, TopRight), (0, BottomLeft), (1, TopRight), (1, BottomLeft), (1, BottomRight)]);
        assert_eq!(at((-1920, 5), &[(0, 0, 100, 100)]), None);
        assert_eq!(at((-1920, 0), &[(0, 0, 100, 100), (-1920, 0, 0, 1080)]), Some((1, TopLeft)), "a screen on the left");
    }
    #[test]
    fn at_once_for_whoever_wants_that() {
        let mut c = Corners::default();
        assert_eq!(c.step((0, 0), &ONE, false, Duration::ZERO, Instant::now()), Some((0, TopLeft)));
        assert_eq!(c.step((0, 0), &ONE, false, Duration::ZERO, Instant::now()), None);
        assert!(Corners::pace((100, 100), &ONE) < Corners::pace((900, 500), &ONE));
    }
}
