//! The archiver as the shell uses it: another process, that can also fall.
use smooth_pack::{Effort, Format, Job, Kind, Tool, Wrong};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

fn tool() -> Tool {
    Tool(env!("CARGO_BIN_EXE_smooth-archiver").into())
}
struct Room(PathBuf);
impl Room {
    fn new(name: &str) -> Room {
        let p = std::env::temp_dir().join(format!("smooth-archiver-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Room(p)
    }
    fn write(&self, p: &str, b: &[u8]) -> PathBuf {
        let at = self.0.join(p);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, b).unwrap();
        at
    }
    fn names(&self, p: &str) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(self.0.join(p)).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }
}
impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn noise(n: usize) -> Vec<u8> {
    let mut x = 1u32;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}
/// Something that takes a few seconds to pack, whatever the computer.
fn a_lot(r: &Room) -> PathBuf {
    let b = noise(8 << 20);
    for i in 0..24 {
        r.write(&format!("in/{i}.bin"), &b);
    }
    r.0.join("in")
}
/// End the archivers that `parent` has started, as a crash would. Tests run next to each other, so each looks for its own by its folder.
fn fell(busy: impl Fn() -> Option<u32>) {
    let since = Instant::now();
    let id = loop {
        if let Some(id) = busy() {
            break id;
        }
        assert!(since.elapsed() < Duration::from_secs(20), "it never got to work");
        std::thread::sleep(Duration::from_millis(5));
    };
    unsafe {
        let p = OpenProcess(PROCESS_TERMINATE, false, id).unwrap();
        TerminateProcess(p, 0xC00000FD).unwrap();
        let _ = CloseHandle(p);
    }
}
/// Which archiver writes into a folder: its number is in the name of what it writes.
fn at_work(to: &Path) -> Option<u32> {
    std::fs::read_dir(to).ok()?.flatten().find_map(|e| e.file_name().to_string_lossy().strip_prefix("~smooth-")?.split('-').next()?.parse().ok())
}
fn running() -> Vec<u32> {
    let me = std::process::id();
    let mut out = vec![];
    unsafe {
        let s = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(s, &mut e).is_ok();
        while more {
            if e.th32ParentProcessID == me && String::from_utf16_lossy(&e.szExeFile).starts_with("smooth-archiver.exe") {
                out.push(e.th32ProcessID);
            }
            more = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
    }
    out
}

/// One after the other: some look at which archivers are running.
#[test]
fn another_process_does_it() {
    there_and_back();
    a_broken_archive_is_only_an_answer();
    stopping_leaves_nothing();
    a_fall_leaves_nothing();
    whoever_asked_is_gone();
    assert!(running().is_empty(), "nobody is left behind");
}

fn there_and_back() {
    let (r, job) = (Room::new("back"), Job::default());
    r.write("in/Проект/отчёт.txt", "Привет\n".repeat(5000).as_bytes());
    r.write("in/Проект/шум.bin", &noise(3_000_000));
    let what = [r.0.join("in/Проект")];
    for (format, password) in [(Format::Zip, None), (Format::Seven, Some("та\"й\nна"))] {
        let at = r.0.join(format!("a.{}", format.ending()));
        tool().pack(&what, &at, format, Effort::Fast, password, &job).unwrap();
        let c = tool().look(&at, password, &job).unwrap();
        assert_eq!((c.kind, c.entries.iter().filter(|e| !e.folder).count()), (if format == Format::Zip { Kind::Zip } else { Kind::Seven }, 2));
        let one = c.entries.iter().position(|e| e.path.ends_with("отчёт.txt")).unwrap();
        let seen = Job::default();
        let u = tool().unpack(&at, password, None, &r.0.join("all"), &seen).unwrap();
        assert_eq!((u.files, std::fs::read(u.at.join("шум.bin")).unwrap()), (2, noise(3_000_000)));
        let u = tool().unpack(&at, password, Some(&[one]), &r.0.join("one"), &job).unwrap();
        assert_eq!(u.files, 1);
        // It is not there twice, and says so in the words of Windows.
        let again = tool().pack(&what, &at, format, Effort::Fast, password, &job);
        assert!(matches!(again, Err(Wrong::Io(e)) if e.kind() == std::io::ErrorKind::AlreadyExists));
    }
    let locked = r.0.join("a.7z");
    assert!(matches!(tool().look(&locked, None, &job), Err(Wrong::Password { given: false })));
    assert!(matches!(tool().look(&locked, Some("x"), &job), Err(Wrong::Password { given: true })));
}
fn a_broken_archive_is_only_an_answer() {
    let (r, job) = (Room::new("broken"), Job::default());
    r.write("in/a.bin", &noise(200_000));
    let at = r.0.join("a.zip");
    tool().pack(&[r.0.join("in")], &at, Format::Zip, Effort::Fast, None, &job).unwrap();
    let mut b = std::fs::read(&at).unwrap();
    let middle = b.len() / 2;
    b[middle..middle + 400].fill(0x55);
    let bad = r.write("bad.zip", &b);
    assert!(tool().unpack(&bad, None, None, &r.0.join("o"), &job).is_err());
    assert!(r.names("o").is_empty());
    let none = r.write("words.rar", b"just some words, and a few more of them");
    assert!(matches!(tool().look(&none, None, &job), Err(Wrong::Unknown)));
}
fn stopping_leaves_nothing() {
    let r = Room::new("stop");
    let (what, at, job) = (a_lot(&r), r.0.join("a.7z"), Job::default());
    std::thread::scope(|s| {
        let t = s.spawn(|| tool().pack(&[what], &at, Format::Seven, Effort::Small, None, &job));
        let since = Instant::now();
        while job.done.load(Relaxed) == 0 {
            assert!(since.elapsed() < Duration::from_secs(20), "it tells how far it is");
            std::thread::sleep(Duration::from_millis(5));
        }
        job.stop.store(true, Relaxed);
        let since = Instant::now();
        assert!(matches!(t.join().unwrap(), Err(Wrong::Stopped)));
        assert!(since.elapsed() < Duration::from_secs(4), "it listens: {:?}", since.elapsed());
    });
    assert_eq!(r.names(""), ["in"]);
}
fn a_fall_leaves_nothing() {
    let r = Room::new("fall");
    let (what, job) = (a_lot(&r), Job::default());
    // While it packs.
    let at = r.0.join("b.7z");
    std::thread::scope(|s| {
        let t = s.spawn(|| tool().pack(std::slice::from_ref(&what), &at, Format::Seven, Effort::Small, None, &job));
        fell(|| running().first().copied().filter(|_| r.names("").iter().any(|n| n.ends_with(".part"))));
        assert!(matches!(t.join().unwrap(), Err(Wrong::Io(e)) if e.to_string().contains("0xc00000fd")));
    });
    assert_eq!(r.names(""), ["in"], "half of an archive is of no use");
    // While it unpacks. What somebody else is just unpacking there stays.
    let (at, to) = (r.0.join("a.zip"), r.0.join("o"));
    tool().pack(&[what], &at, Format::Zip, Effort::Fast, None, &Job::default()).unwrap();
    let other = to.join("other~smooth-1-0");
    std::fs::create_dir_all(&other).unwrap();
    std::thread::scope(|s| {
        let t = s.spawn(|| tool().unpack(&at, None, None, &to, &Job::default()));
        fell(|| at_work(&to));
        assert!(matches!(t.join().unwrap(), Err(Wrong::Damaged(_))));
    });
    assert_eq!(r.names("o"), ["other~smooth-1-0"]);
    // And the next one works again.
    assert_eq!(tool().unpack(&at, None, None, &to, &Job::default()).unwrap().files, 24);
}
/// The bar has ended in the middle of it, by itself or not: then there is nobody to clean up but the archiver.
fn whoever_asked_is_gone() {
    use std::io::Write;
    let r = Room::new("gone");
    let (what, at, to) = (a_lot(&r), r.0.join("a.zip"), r.0.join("o"));
    tool().pack(&[what], &at, Format::Zip, Effort::Fast, None, &Job::default()).unwrap();
    let ask = smooth_pack::wire::Ask::Unpack { at: at.into(), password: None, wanted: None, to: to.clone().into() };
    let mut p = std::process::Command::new(tool().0).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    p.stdin.as_mut().unwrap().write_all((serde_json::to_string(&ask).unwrap() + "\n").as_bytes()).unwrap();
    let since = Instant::now();
    while at_work(&to).is_none() {
        assert!(since.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(2));
    }
    drop((p.stdin.take(), p.stdout.take()));
    p.wait().unwrap();
    assert!(r.names("o").iter().all(|n| !n.starts_with('~')), "{:?}", r.names("o"));
}
