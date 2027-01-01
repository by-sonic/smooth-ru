//! What the pill would have said while nobody could see it: the session was locked, or the screen was off. It waits, and is told
//! when somebody is back: what is ours one by one, and the messages of others at the end, all in one if there are several.
use crate::state::{To, Toast};
use smooth_platform::notify::Note;
use std::mem::discriminant;

#[derive(Default)]
pub struct Meanwhile(Vec<Toast>);

/// More than this nobody reads. The list of notifications has them all.
const MOST: usize = 50;

impl Meanwhile {
    /// Keep it for later, if it will still mean something then.
    pub fn keep(&mut self, t: Toast) {
        match t.to {
            // The icon on the bar goes on telling that.
            To::Flash => {}
            // A word of ours about a click, such as what was copied.
            To::Sender if t.note.id == 0 && t.note.tray.is_none() => {}
            To::Sender => {
                self.0.retain(|o| t.note.id == 0 || o.to != To::Sender || o.note.id != t.note.id);
                self.0.push(t);
            }
            // Each appointment is one of its own. Of everything else the last one counts.
            To::Event(_) => self.0.push(t),
            _ => {
                self.0.retain(|o| discriminant(&o.to) != discriminant(&t.to));
                self.0.push(t);
            }
        }
        if self.0.len() > MOST {
            self.0.remove(0);
        }
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// What to tell next: one thing, or several messages of which only the senders can be named. `still`: whether a message is still there and wanted. `late`: an appointment told about longer ago than
    /// that, in seconds, has long begun.
    pub fn next(&mut self, now: i64, late: i64, still: impl Fn(&Note) -> bool) -> Vec<Toast> {
        self.0.retain(|t| match t.to {
            To::Event(_) => now - t.note.at <= late,
            To::Sender => still(&t.note),
            _ => true,
        });
        match self.0.iter().position(|t| t.to != To::Sender) {
            Some(i) => vec![self.0.remove(i)],
            None => std::mem::take(&mut self.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    fn toast(id: u32, title: &str, at: i64, to: To) -> Toast {
        let note = Note { id, app: title.into(), aumid: String::new(), title: title.into(), body: String::new(), at, face: None, click: None, source: None, tray: None, asks: false };
        Toast { note, until: Instant::now(), to }
    }
    fn told(m: &mut Meanwhile, now: i64, gone: &[u32]) -> Vec<String> {
        let mut all = vec![];
        loop {
            let next = m.next(now, 900, |n| !gone.contains(&n.id));
            if next.is_empty() {
                return all;
            }
            all.push(next.iter().map(|t| t.note.title.as_str()).collect::<Vec<_>>().join("+"));
        }
    }
    #[test]
    fn what_came_while_nobody_was_there_is_told_later() {
        let mut m = Meanwhile::default();
        m.keep(toast(1, "Anna", 100, To::Sender));
        m.keep(toast(0, "Meeting", 110, To::Event(None)));
        m.keep(toast(2, "Mail", 120, To::Sender));
        m.keep(toast(0, "Time is up", 130, To::Timer(false)));
        m.keep(toast(0, "Copied", 140, To::Sender));
        m.keep(toast(0, "Wants your attention", 150, To::Flash));
        assert_eq!(told(&mut m, 200, &[]), ["Meeting", "Time is up", "Anna+Mail"]);
        assert!(m.is_empty(), "once");
    }
    #[test]
    fn one_message_is_shown_as_it_is() {
        let mut m = Meanwhile::default();
        m.keep(toast(1, "Anna", 100, To::Sender));
        m.keep(toast(2, "Mail", 120, To::Sender));
        assert_eq!(told(&mut m, 200, &[2]), ["Anna"], "the other was read on the phone");
        m.keep(toast(3, "Bank", 100, To::Sender));
        assert!(told(&mut m, 200, &[3]).is_empty());
    }
    #[test]
    fn a_meeting_that_is_long_over_is_not_called_out() {
        let mut m = Meanwhile::default();
        m.keep(toast(0, "Breakfast", 1000, To::Event(None)));
        m.keep(toast(0, "Lunch", 5000, To::Event(None)));
        assert_eq!(told(&mut m, 5600, &[]), ["Lunch"]);
    }
    #[test]
    fn a_week_away_does_not_fill_the_memory() {
        let mut m = Meanwhile::default();
        (1..500).for_each(|id| m.keep(toast(id, "x", 100, To::Sender)));
        assert_eq!(m.next(200, 900, |_| true).len(), MOST);
    }
    #[test]
    fn of_many_downloads_the_last_one_counts() {
        let mut m = Meanwhile::default();
        for n in ["a", "b", "c"] {
            m.keep(toast(0, n, 100, To::File(n.into())));
            m.keep(toast(7, "Anna", 100, To::Sender));
        }
        assert_eq!(told(&mut m, 200, &[]), ["c", "Anna"]);
    }
}
