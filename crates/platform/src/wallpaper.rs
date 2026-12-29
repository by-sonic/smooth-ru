//! The desktop picture: which it is, what it looks like, and changing it.
use crate::image::{self, Pixels};
use crate::util::take;
use smooth_core::desk::Wall;
use windows::core::*;
use windows::Win32::Foundation::RECT;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

fn desktop() -> Result<IDesktopWallpaper> {
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

/// The picture shown at a point of the desktop, or a plain colour if there is none.
pub enum Picture {
    File(String),
    Colour(u8, u8, u8),
}
pub fn current(x: i32, y: i32) -> Picture {
    let read = || -> Result<Picture> {
        unsafe {
            let d = desktop()?;
            let mut path = String::new();
            for i in 0..d.GetMonitorDevicePathCount()? {
                let m = d.GetMonitorDevicePathAt(i)?;
                let r: RECT = d.GetMonitorRECT(PCWSTR(m.0)).unwrap_or_default();
                let here = x >= r.left && x < r.right && y >= r.top && y < r.bottom;
                let p = if here { d.GetWallpaper(PCWSTR(m.0)).map(take).unwrap_or_default() } else { String::new() };
                CoTaskMemFree(Some(m.0 as _));
                if here {
                    path = p;
                    break;
                }
            }
            if path.is_empty() {
                path = d.GetWallpaper(PCWSTR::null()).map(take).unwrap_or_default();
            }
            if !path.is_empty() && std::path::Path::new(&path).is_file() {
                return Ok(Picture::File(path));
            }
            // Live wallpapers leave a copy of a frame here, and so does Windows itself.
            if let Some(a) = std::env::var_os("APPDATA") {
                let p = std::path::Path::new(&a).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
                if !path.is_empty() && p.is_file() {
                    return Ok(Picture::File(p.to_string_lossy().into_owned()));
                }
            }
            let c = d.GetBackgroundColor()?.0;
            Ok(Picture::Colour(c as u8, (c >> 8) as u8, (c >> 16) as u8))
        }
    };
    read().unwrap_or(Picture::Colour(20, 22, 30))
}

/// The desktop at `w`×`h`, cropped the way Windows fills the screen.
pub fn pixels(p: &Picture, w: u32, h: u32) -> Pixels {
    let plain = |r: u8, g: u8, b: u8| Pixels { w, h, bgra: [b, g, r, 255].repeat((w * h) as usize) };
    match p {
        Picture::Colour(r, g, b) => plain(*r, *g, *b),
        Picture::File(f) => match image::load(f, w.max(h) * 2) {
            Ok(i) => crop(&i, w, h),
            Err(_) => plain(20, 22, 30),
        },
    }
}
fn crop(i: &Pixels, w: u32, h: u32) -> Pixels {
    let k = (w as f32 / i.w as f32).max(h as f32 / i.h as f32);
    let (sw, sh) = ((w as f32 / k) as u32, (h as f32 / k) as u32);
    let (x, y) = ((i.w - sw.min(i.w)) / 2, (i.h - sh.min(i.h)) / 2);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for r in 0..h {
        let sy = (y + (r as f32 / k) as u32).min(i.h - 1);
        for c in 0..w {
            let sx = (x + (c as f32 / k) as u32).min(i.w - 1);
            let at = ((sy * i.w + sx) * 4) as usize;
            out.extend_from_slice(&i.bgra[at..at + 4]);
        }
    }
    Pixels { w, h, bgra: out }
}

/// Everything about the wallpaper there is now, so that it can come back.
pub fn remember() -> Wall {
    let mut out = Wall::default();
    let mut read = || -> Result<()> {
        unsafe {
            let d = desktop()?;
            out.position = d.GetPosition().map_or(DWPOS_FILL.0, |p| p.0);
            if d.GetStatus().is_ok_and(|s| s.contains(DSS_SLIDESHOW)) {
                let all = d.GetSlideshow()?;
                for i in 0..all.GetCount()? {
                    out.show.push(all.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH).map(take)?);
                }
            }
            out.path = d.GetWallpaper(PCWSTR::null()).map(take).unwrap_or_default();
            if out.path.is_empty() {
                for i in 0..d.GetMonitorDevicePathCount()? {
                    let m = take(d.GetMonitorDevicePathAt(i)?);
                    let p = d.GetWallpaper(&HSTRING::from(&m)).map(take).unwrap_or_default();
                    if !p.is_empty() {
                        out.each.push((m, p));
                    }
                }
            }
            Ok(())
        }
    };
    let _ = read();
    out
}
/// The way it was.
pub fn give_back(w: &Wall) -> bool {
    let show = || -> Result<()> {
        unsafe {
            let d = desktop()?;
            let _ = d.SetPosition(DESKTOP_WALLPAPER_POSITION(w.position));
            if !w.show.is_empty() {
                let ids: Vec<_> = w.show.iter().map(|p| ILCreateFromPathW(&HSTRING::from(p)) as *const Common::ITEMIDLIST).filter(|p| !p.is_null()).collect();
                let all = SHCreateShellItemArrayFromIDLists(&ids);
                ids.iter().for_each(|p| ILFree(Some(*p)));
                if d.SetSlideshow(&all?).is_ok() {
                    return Ok(());
                }
            }
            for (m, p) in &w.each {
                let _ = d.SetWallpaper(&HSTRING::from(m), &HSTRING::from(p));
            }
            if w.each.is_empty() {
                d.SetWallpaper(PCWSTR::null(), &HSTRING::from(&w.path))?;
            }
            Ok(())
        }
    };
    show().is_ok()
}
/// The same picture on every screen, filling it.
pub fn fill(path: &str) -> bool {
    unsafe {
        let _ = desktop().and_then(|d| d.SetPosition(DWPOS_FILL));
    }
    set(path)
}
pub fn set(path: &str) -> bool {
    unsafe { desktop().and_then(|d| d.SetWallpaper(PCWSTR::null(), &HSTRING::from(path))).is_ok() }
}

/// Pictures to choose from: next to the current one, in Pictures\Wallpapers, and the ones that come with Windows.
pub fn choices(max: usize) -> Vec<String> {
    let mut dirs = vec![];
    if let Picture::File(f) = current(0, 0) {
        dirs.extend(std::path::Path::new(&f).parent().filter(|p| !p.ends_with("Themes")).map(|p| p.to_path_buf()));
    }
    if let Some(h) = std::env::var_os("USERPROFILE") {
        dirs.push(std::path::Path::new(&h).join(r"Pictures\Wallpapers"));
    }
    if let Some(w) = std::env::var_os("WINDIR") {
        let web = std::path::Path::new(&w).join(r"Web\Wallpaper");
        dirs.extend(std::fs::read_dir(web).into_iter().flatten().flatten().map(|d| d.path()));
    }
    let mut out: Vec<String> = vec![];
    for d in dirs {
        let mut v: Vec<_> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| ["jpg", "jpeg", "png", "bmp", "webp", "jxl"].contains(&e.to_string_lossy().to_lowercase().as_str())))
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        v.sort();
        for p in v {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out.truncate(max);
    out
}
