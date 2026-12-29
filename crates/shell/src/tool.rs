//! Where the archiver is. It is a program of its own (`crates/archiver`), so that a broken archive cannot take the bar with it, and it comes
//! when the first archive is opened: many never open one. This program knows its SHA-256 from when both were built, so nothing else can
//! take its place, whatever GitHub hands out.
use crate::jobs::{Link, Msg};
use crate::said;
use smooth_core::i18n::tr;
use smooth_core::release::{LARGEST, REPO};
use smooth_pack::{Tool, Wrong};
use smooth_platform::util::{self, sha256};
use smooth_platform::web;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

/// The file of a release.
const NAME: &str = if cfg!(target_arch = "aarch64") { "smooth-archiver-arm64.exe" } else { "smooth-archiver.exe" };
/// `<sha-256>:<bytes>`, set while a release is built. Without it, whatever was built next to this program is the right one.
const PRINT: Option<&str> = option_env!("SMOOTH_ARCHIVER");

fn print(of: &str) -> Option<(&str, usize)> {
    let (sum, size) = of.split_once(':')?;
    (sum.len() == 64).then_some((sum, size.parse().ok()?))
}
fn folder() -> PathBuf {
    util::data_dir().join("archiver")
}
/// Its sum is part of its name: another version does not get in the way of one that is at work.
fn kept(dir: &Path, sum: &str) -> PathBuf {
    dir.join(format!("smooth-archiver-{}.exe", &sum[..12]))
}
fn is(at: &Path, (sum, size): (&str, usize)) -> bool {
    std::fs::metadata(at).is_ok_and(|m| m.len() == size as u64) && std::fs::read(at).is_ok_and(|b| sha256(&b) == sum)
}
/// It lies next to this program: whoever has no network can put it there.
fn beside() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    [NAME, "smooth-archiver.exe"].map(|n| dir.join(n)).into_iter().find(|p| p.is_file())
}

/// Where it was last. Its sum is only looked at once.
static FOUND: Mutex<Option<PathBuf>> = Mutex::new(None);
fn look(found: &mut Option<PathBuf>) -> Option<Tool> {
    if found.as_ref().is_none_or(|p| !p.is_file()) {
        *found = match PRINT.and_then(print) {
            Some(x) => [beside(), Some(kept(&folder(), x.0))].into_iter().flatten().find(|p| is(p, x)),
            None => beside(),
        };
    }
    found.clone().map(Tool)
}
/// If it is there. Does not wait for one that is on its way.
pub fn there() -> Option<Tool> {
    look(&mut *FOUND.try_lock().ok()?)
}
/// How far it has come, if it is on its way.
pub static COMES: AtomicU32 = AtomicU32::new(0);
pub fn comes() -> Option<f32> {
    COMES.load(Relaxed).checked_sub(1).map(|p| p as f32 / 100.0)
}
/// Fetches it if need be, so not for the thread of the interface.
pub fn get(link: &Link) -> Result<Tool, Wrong> {
    // Whoever comes second waits for the first.
    let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = look(&mut found) {
        return Ok(t);
    }
    let Some(x) = PRINT.and_then(print) else {
        return Err(Wrong::NoTool(said("This copy was built without it: cargo build --release", "Эта копия собрана без него: cargo build --release").into()));
    };
    let told = |n: u32| {
        if COMES.swap(n, Relaxed) != n {
            link.send(Msg::ToolComes);
        }
    };
    told(1);
    let from = format!("https://github.com/{REPO}/releases/download/v{}/{NAME}", env!("CARGO_PKG_VERSION"));
    let r = fetch(&from, &folder(), x, |part| told(1 + part));
    told(0);
    let at = r.map_err(Wrong::NoTool)?;
    *found = Some(at.clone());
    Ok(Tool(at))
}
fn fetch(from: &str, dir: &Path, x: (&str, usize), mut part: impl FnMut(u32)) -> Result<PathBuf, String> {
    let b = web::fetch_big(from, LARGEST as usize, |n| part((n * 100 / x.1.max(1)).min(100) as u32)).map_err(|e| e.message())?;
    put(&b, dir, x)
}
fn put(b: &[u8], dir: &Path, x: (&str, usize)) -> Result<PathBuf, String> {
    if b.len() != x.1 || sha256(b) != x.0 {
        return Err(tr("What arrived is not what was published").into());
    }
    let at = kept(dir, x.0);
    let new = at.with_extension("new");
    let write = || {
        std::fs::create_dir_all(dir)?;
        std::fs::write(&new, b)?;
        std::fs::rename(&new, &at)
    };
    write().map_err(|e| e.to_string())?;
    tidy(dir, &at);
    Ok(at)
}
/// What an earlier version has left there. One that is still at work stays until the next time.
fn tidy(dir: &Path, but: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|f| f.path() != but) {
        let _ = std::fs::remove_file(f.path());
    }
}
/// After an update: whoever has opened archives before should not have to wait for the new one when they do it again.
pub fn renew(link: &Link) {
    let had = std::fs::read_dir(folder()).is_ok_and(|d| d.flatten().next().is_some());
    if had && PRINT.is_some() {
        let _ = get(link);
    }
}
/// It came with the program that is being installed: then the installed one does not have to fetch it.
pub fn bring_along() {
    if let (Some(x), Some(at)) = (PRINT.and_then(print), beside()) {
        let _ = std::fs::read(at).map(|b| put(&b, &folder(), x));
    }
}
pub fn forget() {
    let _ = std::fs::remove_dir_all(folder());
}

#[cfg(test)]
mod tests {
    use super::*;
    const SUM: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    fn room(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-tool-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    #[test]
    fn only_the_right_one_gets_there() {
        let d = room("put");
        assert_eq!(print(&format!("{SUM}:3")), Some((SUM, 3)));
        assert!(print("ab:3").is_none() && print(SUM).is_none() && print(&format!("{SUM}:x")).is_none());
        std::fs::write(d.join("smooth-archiver-000000000000.exe"), "the one before").unwrap();
        for wrong in ["abd", "abcd", ""] {
            assert!(put(wrong.as_bytes(), &d, (SUM, 3)).is_err());
        }
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "nothing has changed yet");
        let at = put(b"abc", &d, (SUM, 3)).unwrap();
        assert!(is(&at, (SUM, 3)) && at == kept(&d, SUM));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "the old one is gone");
        // Somebody has changed it on the disk.
        std::fs::write(&at, "abd").unwrap();
        assert!(!is(&at, (SUM, 3)) && !is(&d.join("none"), (SUM, 3)));
        std::fs::remove_dir_all(d).unwrap();
    }
    /// The way a release goes: `cargo test -p smooth-shell tool -- --ignored`.
    #[test]
    #[ignore = "fetches something from GitHub"]
    fn comes_from_github() {
        let d = room("web");
        let from = format!("https://github.com/{REPO}/releases/download/v0.13.0/SHA256SUMS.txt");
        let b = web::fetch(&from, 1000, |_| {}).unwrap();
        let (sum, mut last) = (sha256(&b), 0);
        let at = fetch(&from, &d, (&sum, b.len()), |p| last = p).unwrap();
        assert_eq!((std::fs::read(at).unwrap(), last), (b, 100));
        assert!(fetch(&format!("{from}.none"), &d, (&sum, 1), |_| {}).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
}
