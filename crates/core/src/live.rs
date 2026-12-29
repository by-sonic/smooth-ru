//! What plays without an end: a call, a stream, a radio station. Some write their title anew all the time, with the seconds a
//! call has lasted or who is speaking. That is no other thing that plays, so nothing should make way for it.
use std::time::{Duration, Instant};

/// So long a title has to stand before the next one is news.
const STANDS: Duration = Duration::from_secs(8);

#[derive(Default)]
pub struct Live {
    since: Option<Instant>,
    /// Counts the things that have played.
    pub part: u32,
    /// The title keeps changing, so nobody could read one that scrolls by.
    pub restless: bool,
}
impl Live {
    /// The title is another one. `on`: the same program plays on, and neither has an end. Whether something else plays now.
    pub fn title(&mut self, on: bool, now: Instant) -> bool {
        let stood = self.since.replace(now).is_none_or(|t| now - t >= STANDS);
        let news = !on || stood;
        self.part += news as u32;
        self.restless = !news;
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_call_that_counts_its_seconds_stays_the_same_one() {
        let (mut l, start) = (Live::default(), Instant::now());
        let at = |s| start + Duration::from_secs(s);
        assert!(l.title(false, at(0)));
        assert!((1..60).all(|s| !l.title(true, at(s))) && l.restless);
        assert_eq!(l.part, 1);
        // Another program, or a song with an end.
        assert!(l.title(false, at(60)) && !l.restless);
    }
    #[test]
    fn the_next_song_on_the_radio_is_news() {
        let (mut l, start) = (Live::default(), Instant::now());
        let at = |s| start + Duration::from_secs(s);
        assert!(l.title(false, at(0)));
        // The station first says its own name.
        assert!(!l.title(true, at(2)));
        assert!(l.title(true, at(200)) && !l.restless);
        assert_eq!(l.part, 2);
    }
}
