//! A program whose icon only Explorer has, as when it came while Explorer's window was in front of ours, and that does not
//! hear when it is asked for it again: `deaf <seconds> [guid]`. The bar has to find the icon all the same.
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const HEARD: u32 = WM_APP + 7;
const GUID_OF_IT: u128 = 0x5f0a_91d2_7c43_4b1e_9a66_3d20_ce18_b701;

unsafe extern "system" fn hear(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == HEARD {
        println!("heard {:#x} {:#x}", w.0, l.0);
    }
    unsafe { DefWindowProcW(h, m, w, l) }
}
/// Explorer's window comes to the front for a moment, as it does by itself now and then, so that Windows sends the icon there.
fn send(explorer: HWND, what: NOTIFY_ICON_MESSAGE, h: HWND, guid: bool) -> bool {
    let mut d = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 5, uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP, uCallbackMessage: HEARD, ..Default::default() };
    if guid {
        d.uFlags |= NIF_GUID;
        d.guidItem = GUID::from_u128(GUID_OF_IT);
    }
    for (to, u) in d.szTip.iter_mut().zip("Smooth RU: deaf".encode_utf16()) {
        *to = u;
    }
    unsafe {
        d.hIcon = LoadIconW(None, IDI_INFORMATION).unwrap_or_default();
        let _ = SetWindowPos(explorer, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        println!("explorer in front: {}", FindWindowW(w!("Shell_TrayWnd"), None).ok() == Some(explorer));
        Shell_NotifyIconW(what, &d).as_bool()
    }
}
fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let time = Duration::from_secs(args.first().and_then(|a| a.parse().ok()).unwrap_or(30));
    let guid = args.iter().any(|a| a == "guid");
    let explorer = smooth_platform::taskbar::main_bar();
    let explorer = HWND(explorer as _);
    unsafe {
        let wc = WNDCLASSW { lpfnWndProc: Some(hear), lpszClassName: w!("SmoothDeaf"), ..Default::default() };
        RegisterClassW(&wc);
        let h = CreateWindowExW(Default::default(), wc.lpszClassName, None, Default::default(), 0, 0, 0, 0, None, None, None, None)?;
        println!("explorer took it: {}", send(explorer, NIM_ADD, h, guid));
        let end = Instant::now() + time;
        SetTimer(Some(h), 1, 200, None);
        let mut m = MSG::default();
        while Instant::now() < end && GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        println!("and gave it up: {}", send(explorer, NIM_DELETE, h, guid));
    }
    Ok(())
}
