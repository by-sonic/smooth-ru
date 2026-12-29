//! Where pictures come from. A key is an app id, a path, or one of these prefixes.
use smooth_core::procs::runs_others;
use smooth_platform::image::Pixels;
use smooth_platform::{apps, image, vault, wins};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};

/// Pixels of an app icon; depends on how fine the screens are.
pub static SIZE: AtomicI32 = AtomicI32::new(64);

/// Are they seen on a light ground? Some apps have another picture for it.
pub static LIGHT: AtomicBool = AtomicBool::new(false);

/// Do full squares get round corners?
pub static ROUND: AtomicBool = AtomicBool::new(false);

/// Pictures that came with notifications.
pub const FACE: &str = "face:";

/// Pictures to look at closely: only a few of them are kept.
pub const BIG: &str = "big:";

/// What files of a kind look like that are not on this computer: `kind:.txt`, and `kind:` for a folder.
pub const KIND: &str = "kind:";

/// Emoji, with the height of the letters in pixels: `sign:27:🚀`.
pub const SIGN: &str = "sign:";
pub fn sign(sign: &str, size: f32) -> String {
    format!("{SIGN}{size}:{sign}")
}

/// Slow; runs on a worker thread. `window` is one of the app's, if it has any.
pub fn load(key: &str, window: Option<isize>) -> Option<Pixels> {
    // Windows cannot look into the pictures that were copied.
    let ours = |p, max| vault::ours(p).then(|| image::decode(&vault::read(p).ok()?, max).ok()).flatten();
    if let Some(p) = key.strip_prefix("preview:") {
        return ours(p, 256).or_else(|| apps::preview(p, 256));
    }
    if let Some(p) = key.strip_prefix(BIG) {
        let big = crate::jobs::BIG;
        return ours(p, big).or_else(|| image::load(p, big).ok()).or_else(|| apps::preview(p, 256));
    }
    if let Some((size, sign)) = key.strip_prefix(SIGN).and_then(|k| k.split_once(':')) {
        return smooth_platform::signs::draw(sign, size.parse().ok()?);
    }
    if let Some(p) = key.strip_prefix("wall:") {
        return image::load(p, 280).ok();
    }
    if let Some(p) = key.strip_prefix(FACE) {
        return image::load(p, 128).ok();
    }
    if let Some(page) = key.strip_prefix(crate::glance::PAGE) {
        let mut p = page.splitn(3, ':');
        let (n, w, path) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?);
        return smooth_platform::pdf::page(path, n, w).ok();
    }
    if key.starts_with(crate::desk::FOLDER) || key.starts_with(crate::desk::PAPER) {
        return crate::desk::picture(key);
    }
    if let Some(end) = key.strip_prefix(KIND) {
        return apps::kind_icon(end);
    }
    if key.starts_with("tray:") || key.is_empty() {
        return None;
    }
    let round = |p| if ROUND.load(Relaxed) { image::round_off(p) } else { p };
    let ext = std::path::Path::new(key).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    // An icon chosen by the user.
    if key.contains(":\\") && ["png", "jpg", "jpeg", "ico", "webp", "bmp"].contains(&ext.as_str()) {
        return image::load(key, SIZE.load(Relaxed).max(96) as u32).ok().map(round);
    }
    // Without an icon in the program Windows would only give a blank one. And Java has one, but a game in Java is not Java.
    let own = window.filter(|_| matches!(ext.as_str(), "exe" | "lnk") && (runs_others(key) || !apps::has_icon(key))).and_then(wins::icon);
    let app = || apps::icon(key, SIZE.load(Relaxed), LIGHT.load(Relaxed));
    own.or_else(app).or_else(|| apps::sender_icon(key)).or_else(|| window.and_then(wins::icon)).map(round)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::{w, HSTRING};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// A window with an icon that is red all over.
    fn red_window() -> HWND {
        unsafe {
            let colour = [0u8, 0, 255, 255].repeat(32 * 32);
            let icon = CreateIcon(None, 32, 32, 1, 32, [0u8; 128].as_ptr(), colour.as_ptr()).unwrap();
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), &HSTRING::from("Game 1.2"), WS_POPUP, 0, 0, 9, 9, None, None, None, None).unwrap();
            SendMessageW(h, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(icon.0 as isize)));
            h
        }
    }
    #[test]
    fn a_game_in_java_looks_like_the_game() {
        smooth_platform::util::keep_objects();
        let dir = std::env::temp_dir().join(format!("smooth-java-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (java, other) = (dir.join("javaw.exe"), dir.join("editor.exe"));
        for to in [&java, &other] {
            std::fs::copy(format!(r"{}\regedit.exe", std::env::var("SystemRoot").unwrap()), to).unwrap();
        }
        let h = red_window();
        let red = |p: &std::path::Path, w: Option<isize>| {
            let p = load(&p.to_string_lossy(), w).unwrap();
            let q = &p.bgra[((p.h / 2 * p.w + p.w / 2) * 4) as usize..][..4];
            q[2] > 240 && q[0] < 10 && q[1] < 10
        };
        let id = smooth_platform::util::id(h);
        assert!(red(&java, Some(id)), "the icon of the window, not the one of Java");
        assert!(!red(&java, None), "without a window there is only that one");
        assert!(!red(&other, Some(id)), "any other program knows best what it looks like");
        let _ = unsafe { DestroyWindow(h) };
        let _ = std::fs::remove_dir_all(dir);
    }
}
