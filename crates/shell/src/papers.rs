//! The wallpapers. They were made for this program, see `tools/wallpapers.py`, and are as fine as the finest screens, which makes them too
//! large to be carried around by everybody. So the program only has small pictures of them, and gets the ones somebody has chosen from
//! GitHub, once.
use crate::jobs::{Link, Msg};
use smooth_core::art::Paper;
use smooth_platform::image::{self, Pixels};
use smooth_platform::util::sha256;
use smooth_platform::web;
use std::path::{Path, PathBuf};

/// The release they are in. A new set gets a new one, because what is in it never changes.
const FROM: &str = "https://github.com/by-sonic/smooth-ru/releases/download/wallpapers-1/";

/// One picture: its size and its SHA-256, so that nothing else can take its place.
struct Print {
    name: &'static str,
    size: usize,
    sum: &'static str,
}
include!("papers.in");

macro_rules! small {
    ($($p:ident $f:literal),* $(,)?) => {
        fn small(p: Paper) -> &'static [u8] {
            match p { $(Paper::$p => include_bytes!(concat!("../res/papers/", $f, ".jpg"))),* }
        }
    };
}
small! { Waves "waves", Glow "glow", Dunes "dunes", Peaks "peaks", Petals "petals", Ribbons "ribbons" }

pub fn file(p: Paper, dark: bool) -> String {
    format!("{}-{}.jpg", p.id(), if dark { "evening" } else { "day" })
}
/// The day on one side and the evening on the other.
pub fn preview(p: Paper) -> Option<Pixels> {
    image::decode(small(p), 0).ok()
}
fn print(p: Paper, dark: bool) -> Option<&'static Print> {
    let name = file(p, dark);
    PRINTS.iter().find(|x| x.name == name)
}
fn whole(b: &[u8], x: &Print) -> bool {
    b.len() == x.size && sha256(b) == x.sum
}
/// Where it is on this computer. Fetches it if it is not there yet, and tells how far that has come.
pub fn get(dir: &Path, p: Paper, dark: bool, link: &Link) -> Result<PathBuf, String> {
    let x = print(p, dark).ok_or("?")?;
    let at = dir.join(x.name);
    // Only its size: it was looked at closely when it came.
    if std::fs::metadata(&at).is_ok_and(|m| m.len() == x.size as u64) {
        return Ok(at);
    }
    let mut told = 0;
    let part = |n: usize| {
        let now = n * 100 / x.size.max(1);
        if now >= told + 4 {
            told = now;
            link.send(Msg::PaperComes(p, (now as f32 / 100.0).min(1.0)));
        }
    };
    let b = web::fetch(&format!("{FROM}{}", x.name), x.size + 1, part).map_err(|e| e.message());
    if !b.as_ref().is_ok_and(|b| whole(b, x)) {
        return Err(b.err().unwrap_or_else(|| smooth_core::i18n::tr("What arrived is not what was published").into()));
    }
    let put = || -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let new = at.with_extension("new");
        std::fs::write(&new, b.as_deref().unwrap_or_default())?;
        std::fs::rename(new, &at)
    };
    put().map_err(|e| e.to_string())?;
    Ok(at)
}
/// Drop what an earlier version has left there.
pub fn tidy(dir: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if !PRINTS.iter().any(|x| f.file_name() == *x.name) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_wallpaper_has_a_day_and_an_evening() {
        smooth_platform::util::keep_objects();
        assert_eq!(PRINTS.len(), Paper::ALL.len() * 2);
        for p in Paper::ALL {
            let small = preview(p).unwrap();
            assert_eq!((small.w, small.h), (480, 270), "{p:?}");
            for dark in [false, true] {
                let x = print(p, dark).unwrap();
                assert!(x.size > 200_000 && x.size < 8_000_000 && x.sum.len() == 64, "{}", x.name);
            }
        }
    }
    /// `cargo test -p smooth-shell papers -- --ignored`, after a new set was published.
    #[test]
    #[ignore = "fetches all of them"]
    fn what_is_published_is_what_was_made() {
        smooth_platform::util::keep_objects();
        let dir = std::env::temp_dir().join(format!("smooth-papers-{}", std::process::id()));
        let (link, _rx) = Link::new(0);
        for p in Paper::ALL {
            for dark in [false, true] {
                let at = get(&dir, p, dark, &link).unwrap();
                let i = image::load(&at.to_string_lossy(), 0).unwrap();
                assert_eq!((i.w, i.h), (3840, 2160), "{at:?}");
            }
        }
        std::fs::write(dir.join("dunes-day-1920x1080.png"), "old").unwrap();
        tidy(&dir);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), PRINTS.len());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
