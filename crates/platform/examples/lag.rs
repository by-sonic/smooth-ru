//! How long a notification takes from its program to us: `lag [times] [seconds of quiet before each]`.
//! It shows real notifications in the name of PowerShell, without a banner, and takes each away again.
//! `lag click <title>` clicks the one with this title, as our panel does.
use smooth_platform::notify::{self, Cmd, Event};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{Result, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

const SENDER: &str = r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe";
/// Longer than this it only came because somebody looked anyway.
const LONG: Duration = Duration::from_secs(70);

fn show(title: &str) -> Result<ToastNotification> {
    let xml = XmlDocument::new()?;
    xml.LoadXml(&HSTRING::from(format!("<toast><visual><binding template=\"ToastGeneric\"><text>{title}</text><text>Проверка задержки</text></binding></visual></toast>")))?;
    let toast = ToastNotification::CreateToastNotification(&xml)?;
    toast.SetSuppressPopup(true)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(SENDER))?.Show(&toast)?;
    Ok(toast)
}

fn click(title: &str) {
    let (tx, rx) = channel();
    let listener = notify::start(Arc::new(move |e| {
        let _ = tx.send(e);
    }));
    while let Ok(e) = rx.recv_timeout(Duration::from_secs(10)) {
        let Event::All(notes, _) = e else { continue };
        let Some(n) = notes.iter().find(|n| n.title == title) else { continue };
        println!("{} | {:?}", n.aumid, n.click);
        println!("told: {}", n.click.as_ref().is_some_and(|c| notify::clicked(&n.aumid, c)));
        break;
    }
    let _ = listener.send(Cmd::Stop);
}

fn main() -> Result<()> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    if let [what, title] = &words[..] {
        if what == "click" {
            click(title);
            return Ok(());
        }
    }
    let mut args = words.iter().filter_map(|a| a.parse::<u64>().ok());
    let (times, quiet) = (args.next().unwrap_or(5), args.next().unwrap_or(25));
    let (tx, rx) = channel();
    let listener = notify::start(Arc::new(move |e| {
        let _ = tx.send((Instant::now(), e));
    }));
    let mut all = vec![];
    for i in 1..=times {
        std::thread::sleep(Duration::from_secs(quiet));
        while let Ok((_, e)) = rx.try_recv() {
            if e == Event::Denied {
                println!("Windows does not let us read them");
            }
        }
        let title = format!("Smooth RU {i}");
        let start = Instant::now();
        let toast = show(&title)?;
        let took = loop {
            match rx.recv_timeout(LONG.saturating_sub(start.elapsed())) {
                Ok((at, Event::All(notes, _))) if notes.iter().any(|n| n.title == title) => break Some(at - start),
                Ok(_) => {}
                Err(_) => break None,
            }
        };
        println!("{i}: {}", took.map_or("not at all".into(), |t| format!("{:.2} s", t.as_secs_f32())));
        all.extend(took);
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(SENDER))?.Hide(&toast)?;
    }
    all.sort();
    if let (Some(first), Some(last)) = (all.first(), all.last()) {
        println!("{} of {times} came, {:.2} to {:.2} s, middle {:.2} s", all.len(), first.as_secs_f32(), last.as_secs_f32(), all[all.len() / 2].as_secs_f32());
    }
    let _ = listener.send(Cmd::Stop);
    Ok(())
}
