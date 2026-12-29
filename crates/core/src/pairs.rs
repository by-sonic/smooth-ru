//! Windows that stand side by side, as Windows puts them there: for the switcher they are also one thing.

/// `left, top, right, bottom` in pixels.
pub type Area = (i32, i32, i32, i32);
pub struct Placed {
    pub id: isize,
    pub monitor: isize,
    pub at: Area,
}
/// More would be too small to be told apart.
const MOST: usize = 6;
/// The frames of two neighbours can overlap a little.
const SLACK: i32 = 20;

fn apart(a: Area, b: Area) -> bool {
    a.2.min(b.2) - a.0.max(b.0) < SLACK || a.3.min(b.3) - a.1.max(b.1) < SLACK
}
fn size(a: Area) -> f64 {
    (a.2 - a.0).max(0) as f64 * (a.3 - a.1).max(0) as f64
}
/// Which of the windows Windows has put to an edge or a corner stand next to each other and fill their screen together. `all`
/// from the front to the back; `room` is what there is for windows on a screen. Each comes from the front to the back too.
pub fn groups(all: &[Placed], room: impl Fn(isize) -> Option<Area>) -> Vec<Vec<isize>> {
    let mut left: Vec<&Placed> = all.iter().collect();
    let mut out = vec![];
    while !left.is_empty() {
        let first = left.remove(0);
        let mut set = vec![first];
        for w in &left {
            if w.monitor == first.monitor && set.len() < MOST && set.iter().all(|s| apart(s.at, w.at)) {
                set.push(w);
            }
        }
        let filled: f64 = set.iter().map(|w| size(w.at)).sum();
        // Two with a hole between them are no pair.
        if set.len() > 1 && room(first.monitor).is_some_and(|r| filled >= size(r) * 0.85) {
            let ids: Vec<isize> = set.iter().map(|w| w.id).collect();
            left.retain(|w| !ids.contains(&w.id));
            out.push(ids);
        }
    }
    out
}

/// A group in the list of windows goes by a number no window has.
pub fn number(n: usize) -> isize {
    isize::MIN + n as isize
}
pub fn group(id: isize) -> Option<usize> {
    (id < isize::MIN + 1000).then(|| (id - isize::MIN) as usize)
}
/// What has to leave the list because its window is closed. A group is no window; it goes with the first of its own that does.
pub fn gone(list: &[isize], open: impl Fn(isize) -> bool) -> Vec<isize> {
    list.iter().copied().filter(|id| group(*id).is_none() && !open(*id)).collect()
}
/// Put them into the list, each behind the first of its windows. The first two places stay as they are: a quick press goes
/// to the window before this one. `stacked`: all windows from the front to the back. What is in front anyway is no choice.
pub fn listed(list: &[isize], groups: &[Vec<isize>], stacked: &[isize]) -> Vec<isize> {
    let mut out = list.to_vec();
    for (n, g) in groups.iter().enumerate() {
        let there = g.iter().all(|w| list.contains(w));
        let in_front = stacked.len() >= g.len() && stacked[..g.len()].iter().all(|w| g.contains(w));
        let Some(at) = out.iter().position(|w| g.contains(w)).filter(|_| there && !in_front) else { continue };
        out.insert((at + 1).max(2).min(out.len()), number(n));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    const ROOM: Area = (0, 0, 1920, 1030);
    fn find(all: &[(isize, isize, Area)]) -> Vec<Vec<isize>> {
        groups(&all.iter().map(|(id, monitor, at)| Placed { id: *id, monitor: *monitor, at: *at }).collect::<Vec<_>>(), |m| (m < 9).then_some(ROOM))
    }
    const LEFT: Area = (-7, 0, 967, 1037);
    const RIGHT: Area = (953, 0, 1927, 1037);
    #[test]
    fn two_halves_are_a_pair() {
        assert_eq!(find(&[(1, 0, LEFT), (2, 0, RIGHT)]), [[1, 2]], "the frames that nobody sees overlap");
        // A third to two thirds, and a half with two quarters.
        assert_eq!(find(&[(1, 0, (0, 0, 640, 1030)), (2, 0, (640, 0, 1920, 1030))]), [[1, 2]]);
        assert_eq!(find(&[(3, 0, (960, 0, 1920, 515)), (1, 0, LEFT), (2, 0, (960, 515, 1920, 1030))]), [[3, 1, 2]]);
    }
    #[test]
    fn what_does_not_fill_the_screen_is_none() {
        assert!(find(&[(1, 0, LEFT)]).is_empty() && find(&[]).is_empty());
        assert!(find(&[(1, 0, (0, 0, 640, 1030)), (2, 0, (1280, 0, 1920, 1030))]).is_empty(), "a hole in the middle");
        assert!(find(&[(1, 0, LEFT), (2, 0, LEFT)]).is_empty(), "one on top of the other");
        assert!(find(&[(1, 0, LEFT), (2, 1, RIGHT)]).is_empty(), "on two screens");
        assert!(find(&[(1, 9, LEFT), (2, 9, RIGHT)]).is_empty(), "a screen nobody knows");
    }
    #[test]
    fn the_one_in_front_chooses_first() {
        // Two pairs, one behind the other, and one left over.
        assert_eq!(find(&[(1, 0, LEFT), (2, 0, RIGHT), (3, 0, RIGHT), (4, 0, LEFT), (5, 0, LEFT)]), [[1, 2], [3, 4]]);
        assert_eq!(find(&[(1, 0, LEFT), (2, 1, LEFT), (3, 1, RIGHT), (4, 0, RIGHT)]), [[1, 4], [2, 3]]);
    }
    #[test]
    fn a_group_stays_while_its_windows_are_open() {
        // The windows are looked through again while the switcher is open.
        let list = [1, 2, number(0), 3];
        assert!(gone(&list, |h| h < 9).is_empty());
        assert_eq!(gone(&list, |h| h != 2), [2]);
    }
    #[test]
    fn a_quick_press_still_goes_to_the_window_before() {
        let g = [vec![2, 3]];
        let n = number(0);
        // Something large lies over the pair.
        assert_eq!(listed(&[1, 2, 3, 4], &g, &[1, 2, 3, 4]), [1, 2, n, 3, 4]);
        assert_eq!(listed(&[2, 1, 3], &g, &[2, 1, 3]), [2, 1, n, 3], "one of them is in front, the other one is covered");
        assert_eq!(listed(&[2, 3, 1], &g, &[3, 2, 1]), [2, 3, 1], "both can be seen already");
        assert_eq!(listed(&[1, 2], &g, &[1, 2, 3]), [1, 2], "one of them is not in the list");
        assert_eq!((group(n), group(number(7)), group(0x1_04D2), group(-5)), (Some(0), Some(7), None, None));
    }
}
