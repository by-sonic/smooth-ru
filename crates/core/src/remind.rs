//! What to remind of, and when. It goes by what somebody was told already, not by when that was looked at last: whoever looks at
//! the clock in between, a calendar that is read late or a second appointment at the same time must not swallow one.
use std::collections::HashSet;

/// Told this long after the beginning, it still helps.
const BEGUN: i64 = 300;

#[derive(Default)]
pub struct Reminders {
    told: HashSet<(i64, String)>,
    /// Typed in when less time was left than that. Whoever did it knows, and hears of it when it begins.
    typed: HashSet<(i64, String)>,
}

impl Reminders {
    /// Somebody has just typed this in.
    pub fn typed(&mut self, start: i64, title: &str, before: i64, now: i64) {
        if start <= now {
            self.told.insert((start, title.into()));
        } else if start - before <= now {
            self.typed.insert((start, title.into()));
        }
    }
    /// What to tell now, `before` seconds ahead; the earliest, if there are several. The others come when this is asked again.
    pub fn due<'a, T>(&mut self, events: impl Iterator<Item = (i64, &'a str, T)>, before: i64, now: i64) -> Option<(i64, &'a str, T)> {
        for all in [&mut self.told, &mut self.typed] {
            all.retain(|e| e.0 > now - 86_400);
        }
        let from = |e: &(i64, String)| if self.typed.contains(e) { e.0 } else { e.0 - before };
        let now_or_never = |start: i64, title: &str| {
            // Most are not even today.
            (start - before..start + BEGUN).contains(&now) && {
                let e = (start, title.to_string());
                now >= from(&e) && !self.told.contains(&e)
            }
        };
        let next = events.filter(|e| now_or_never(e.0, e.1)).min_by_key(|e| e.0)?;
        self.told.insert((next.0, next.1.into()));
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TEN: i64 = 600;
    fn ask(r: &mut Reminders, events: &[(i64, &str)], now: i64) -> Option<String> {
        r.due(events.iter().map(|e| (e.0, e.1, ())), TEN, now).map(|e| e.1.to_string())
    }
    #[test]
    fn comes_once_and_not_too_late() {
        let mut r = Reminders::default();
        let all = [(36_000, "Dentist")];
        assert_eq!(ask(&mut r, &all, 35_399), None);
        assert_eq!(ask(&mut r, &all, 35_400).as_deref(), Some("Dentist"));
        for now in [35_400, 35_460, 36_000, 36_200] {
            assert_eq!(ask(&mut r, &all, now), None, "once is enough");
        }
        assert_eq!(ask(&mut Reminders::default(), &all, 36_200).as_deref(), Some("Dentist"), "asleep in between, but it has only just begun");
        assert_eq!(ask(&mut Reminders::default(), &all, 36_300), None);
    }
    /// The clock on the bar had moved on by then, and with it what was looked at last.
    #[test]
    fn it_does_not_matter_when_somebody_asked_before() {
        let mut r = Reminders::default();
        assert_eq!(ask(&mut r, &[], 35_400), None);
        assert_eq!(ask(&mut r, &[(36_000, "Read late from the network")], 35_400).as_deref(), Some("Read late from the network"));
        assert_eq!(ask(&mut r, &[(36_000, "Sent only now")], 35_900).as_deref(), Some("Sent only now"));
    }
    #[test]
    fn two_at_the_same_time_are_both_told() {
        let mut r = Reminders::default();
        let all = [(36_060, "Third"), (36_000, "First"), (36_000, "Second")];
        assert_eq!(ask(&mut r, &all, 35_460).as_deref(), Some("First"));
        assert_eq!(ask(&mut r, &all, 35_520).as_deref(), Some("Second"));
        assert_eq!(ask(&mut r, &all, 35_580).as_deref(), Some("Third"));
        assert_eq!(ask(&mut r, &all, 35_640), None);
    }
    #[test]
    fn moved_to_another_time_it_is_new() {
        let mut r = Reminders::default();
        assert!(ask(&mut r, &[(36_000, "Dentist")], 35_400).is_some());
        assert!(ask(&mut r, &[(39_600, "Dentist")], 35_460).is_none());
        assert!(ask(&mut r, &[(39_600, "Dentist")], 39_000).is_some());
    }
    #[test]
    fn whoever_types_it_in_knows_that_it_is_soon() {
        let mut r = Reminders::default();
        r.typed(36_000, "Tea", TEN, 35_700);
        r.typed(39_600, "Walk", TEN, 35_700);
        let all = [(36_000, "Tea"), (39_600, "Walk")];
        assert_eq!(ask(&mut r, &all, 35_700), None);
        assert_eq!(ask(&mut r, &all, 36_000).as_deref(), Some("Tea"), "when it begins");
        assert_eq!(ask(&mut r, &all, 39_000).as_deref(), Some("Walk"), "there was time enough");
        r.typed(36_000, "What I just did", TEN, 36_060);
        assert_eq!(ask(&mut r, &[(36_000, "What I just did")], 36_060), None);
    }
    #[test]
    fn nothing_is_kept_for_ever() {
        let mut r = Reminders::default();
        for day in 1..50 {
            let start = day * 86_400;
            r.typed(start, "x", TEN, start - 60);
            assert!(ask(&mut r, &[(start, "x")], start).is_some());
        }
        assert!(r.told.len() < 3 && r.typed.len() < 3);
    }
}
