//! Four tray icons whose menus are made in different ways. Which of them can be used when they are called from Smooth?
//! `menus <seconds>`. Says for each click what the program was told, where its menu came up and what lies over it.
//! `Trial 1`: the menu of Windows. `Trial 2`: a window of its own, as Telegram and everything made with Qt or Electron has.
//! `Trial 3`: the same, but the program takes its time. `Trial 4`: it asks where its icon is.
use smooth_platform::{util, wins};
use std::cell::{Cell, RefCell};
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CALL: u32 = WM_APP + 1;
const LATE: usize = 1;
const LOOK: usize = 2;
const END: usize = 3;
const SIZE: (i32, i32) = (180, 120);
thread_local! {
    static MENU: Cell<isize> = const { Cell::new(0) };
    static ASKED: RefCell<(u32, Instant)> = RefCell::new((0, Instant::now()));
}

fn said() -> String {
    ASKED.with_borrow(|(n, t)| format!("Trial {n}, {:4} ms", t.elapsed().as_millis()))
}
fn icon(h: HWND, n: u32) -> NOTIFYICONDATAW {
    let mut d = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: n, uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP, uCallbackMessage: CALL, ..Default::default() };
    d.hIcon = unsafe { LoadIconW(None, [IDI_INFORMATION, IDI_WARNING, IDI_ERROR, IDI_QUESTION][n as usize - 1]) }.unwrap();
    format!("Smooth Trial {n}").encode_utf16().enumerate().for_each(|(i, c)| d.szTip[i] = c);
    d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    d
}
/// What covers the middle of the menu: the first window from the top whose shape has that point.
fn over(menu: HWND) -> String {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(menu, &mut r) };
    let p = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
    let hit = unsafe { GetAncestor(WindowFromPoint(p), GA_ROOT) };
    let whose = if hit == menu { "the menu itself".into() } else { util::process_path(wins::pid(hit)).map_or("?".into(), |p| p.rsplit('\\').next().unwrap_or("").to_string()) };
    let mut c = POINT::default();
    let _ = unsafe { GetCursorPos(&mut c) };
    format!("{}x{} at {},{} (pointer at {},{}), on top there: {whose}, has the keyboard: {}", r.right - r.left, r.bottom - r.top, r.left, r.top, c.x, c.y, unsafe { GetForegroundWindow() } == menu)
}
fn open(owner: HWND, n: u32, at: POINT) {
    unsafe {
        let mut at = at;
        if n == 4 {
            let who = NOTIFYICONIDENTIFIER { cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: owner, uID: n, ..Default::default() };
            match Shell_NotifyIconGetRect(&who) {
                Ok(r) => {
                    println!("{}: told that its icon is at {},{} to {},{}", said(), r.left, r.top, r.right, r.bottom);
                    at = POINT { x: r.left, y: r.top };
                }
                Err(e) => println!("{}: nobody knows where its icon is, {:?}", said(), e.code()),
            }
        }
        let (x, y) = (at.x.min(GetSystemMetrics(SM_CXSCREEN) - SIZE.0), (at.y - SIZE.1).max(0));
        let m = CreateWindowExW(WS_EX_TOOLWINDOW, w!("SmoothMenuTrial"), w!("menu"), WS_POPUP | WS_BORDER, x, y, SIZE.0, SIZE.1, Some(owner), None, None, None).unwrap();
        MENU.set(util::id(m));
        let _ = ShowWindow(m, SW_SHOW);
        println!("{}: its menu opens, may it come to the front: {}", said(), SetForegroundWindow(m).as_bool());
        SetTimer(Some(owner), LOOK, 350, None);
    }
}
unsafe extern "system" fn menu_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if m == WM_ACTIVATE && w.0 & 0xffff == WA_INACTIVE as usize && MENU.get() == util::id(h) {
            println!("{}: it lost the keyboard and closes", said());
            MENU.set(0);
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        DefWindowProcW(h, m, w, l)
    }
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            CALL => {
                let (what, n) = (l.0 as u32 & 0xffff, (l.0 as u32) >> 16);
                let at = POINT { x: (w.0 & 0xffff) as i16 as i32, y: (w.0 >> 16 & 0xffff) as i16 as i32 };
                match what {
                    WM_CONTEXTMENU => {
                        ASKED.set((n, Instant::now()));
                        println!("{}: told of a right click at {},{}", said(), at.x, at.y);
                        match n {
                            1 => {
                                let menu = CreatePopupMenu().unwrap();
                                let _ = AppendMenuW(menu, MF_STRING, 1, w!("Smooth trial"));
                                let _ = SetForegroundWindow(h);
                                SetTimer(Some(h), LOOK, 350, None);
                                let _ = TrackPopupMenu(menu, TPM_BOTTOMALIGN, at.x, at.y, None, h, None);
                                let _ = DestroyMenu(menu);
                                println!("{}: its menu is closed", said());
                            }
                            3 => _ = SetTimer(Some(h), LATE, 800, None),
                            _ => open(h, n, at),
                        }
                    }
                    NIN_SELECT => println!("Trial {n}: told of a left click at {},{}", at.x, at.y),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_TIMER => {
                let _ = KillTimer(Some(h), w.0);
                match w.0 {
                    LATE => {
                        let mut at = POINT::default();
                        let _ = GetCursorPos(&mut at);
                        open(h, 3, at);
                    }
                    LOOK => {
                        let menu = if MENU.get() != 0 { util::hwnd(MENU.get()) } else { FindWindowW(w!("#32768"), None).unwrap_or_default() };
                        if menu.is_invalid() {
                            println!("{}: there is NO menu any more", said());
                        } else {
                            println!("{}: {}", said(), over(menu));
                        }
                    }
                    END => PostQuitMessage(0),
                    _ => {}
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

fn main() {
    let seconds: u32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(20);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("SmoothTrayTrial"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(menu_proc), lpszClassName: w!("SmoothMenuTrial"), hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0), ..Default::default() });
        let h = CreateWindowExW(WS_EX_TOOLWINDOW, w!("SmoothTrayTrial"), w!("Smooth trial"), WS_POPUP, 0, 0, 0, 0, None, None, None, None).unwrap();
        for n in 1..=4 {
            let d = icon(h, n);
            let (there, version) = (Shell_NotifyIconW(NIM_ADD, &d), Shell_NotifyIconW(NIM_SETVERSION, &d));
            println!("Trial {n}: icon {}, version {}", there.as_bool(), version.as_bool());
        }
        SetTimer(Some(h), END, seconds * 1000, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
        for n in 1..=4 {
            let _ = Shell_NotifyIconW(NIM_DELETE, &icon(h, n));
        }
    }
}
