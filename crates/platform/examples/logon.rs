//! What can be seen at the bottom of the screen while Windows starts: `logon folder [seconds]`. Writes down when the taskbar of
//! Windows and our bar appear and go, and takes a picture ten times a second.
// No console: it would be in the picture.
#![windows_subsystem = "windows"]
use smooth_platform::image::{self, Pixels};
use smooth_platform::{taskbar, util};
use std::fmt::Write;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The desktop that gets what is typed: `Winlogon` as long as the welcome is there, then `Default`.
fn desktop() -> String {
    unsafe {
        let Ok(d) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) else { return "Winlogon".into() };
        let (mut b, mut n) = ([0u16; 64], 0);
        let _ = GetUserObjectInformationW(windows::Win32::Foundation::HANDLE(d.0), UOI_NAME, Some(b.as_mut_ptr() as _), 128, Some(&mut n));
        let _ = CloseDesktop(d);
        String::from_utf16_lossy(&b).trim_end_matches('\0').into()
    }
}
/// `none`, `there` or `seen`.
fn windows_bar() -> &'static str {
    let Some(h) = taskbar::explorer_bars().first().copied() else { return "none" };
    unsafe {
        let (mut a, mut how) = (255, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
        let clear = GetLayeredWindowAttributes(h, None, Some(&mut a), Some(&mut how)).is_ok() && how.contains(LWA_ALPHA) && a == 0;
        if IsWindowVisible(h).as_bool() && !clear {
            "seen"
        } else {
            "there"
        }
    }
}
fn our_bar() -> &'static str {
    match unsafe { FindWindowW(w!("SmoothShell"), None) } {
        Ok(h) if unsafe { IsWindowVisible(h) }.as_bool() => "seen",
        Ok(_) => "there",
        Err(_) => "none",
    }
}
fn picture() -> Option<Pixels> {
    unsafe {
        let (w, h, high) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN), 110);
        let screen = GetDC(None);
        let (dc, b) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, w, high));
        let old = SelectObject(dc, b.into());
        let ok = BitBlt(dc, 0, 0, w, high, Some(screen), 0, h - high, SRCCOPY).is_ok();
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -high, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; (w * high * 4) as usize];
        GetDIBits(dc, b, 0, high as u32, Some(px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        SelectObject(dc, old);
        let _ = (DeleteObject(b.into()), DeleteDC(dc), ReleaseDC(None, screen), COLORREF(0));
        px.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
        ok.then_some(Pixels { w: w as u32, h: high as u32, bgra: px })
    }
}
fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder"));
    let secs: u64 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(25);
    let _ = std::fs::create_dir_all(&dir);
    let clock = || {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        format!("{:02}:{:02}:{:02}.{:03}", t / 3_600_000 % 24, t / 60_000 % 60, t / 1000 % 60, t % 1000)
    };
    let (since, mut was, mut log) = (Instant::now(), Default::default(), String::new());
    let _ = writeln!(log, "{} UTC start", clock());
    let (tx, rx) = std::sync::mpsc::channel::<(u128, Pixels)>();
    let to = dir.clone();
    let (done, end) = std::sync::mpsc::channel::<()>();
    util::thread("film", move || {
        rx.into_iter().for_each(|(ms, p)| drop(image::save_png(&to.join(format!("{ms:06}.png")), &p)));
        drop(done);
    });
    let mut next = Duration::ZERO;
    while since.elapsed() < Duration::from_secs(secs) {
        let now = (desktop(), windows_bar(), our_bar());
        if now != was {
            let _ = writeln!(log, "{} {:>6} ms  desktop {:<9} windows {:<6} smooth {}", clock(), since.elapsed().as_millis(), now.0, now.1, now.2);
            let _ = std::fs::write(dir.join("log.txt"), &log);
            was = now;
        }
        if since.elapsed() >= next {
            next = since.elapsed() + Duration::from_millis(100);
            if let Some(p) = picture() {
                let _ = tx.send((since.elapsed().as_millis(), p));
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    drop(tx);
    let _ = end.recv();
}
