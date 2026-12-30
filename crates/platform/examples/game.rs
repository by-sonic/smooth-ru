//! Something like a game, to see what the bar does to one: `game <window|borderless|exclusive|below> <seconds> [win] [eats]`. Esc or a
//! click ends it, and `below` disturbs nobody: a window behind all others. It fills its window with one colour through Direct3D and says once a second
//! - whose windows lie over it, by the rule of the programs that share a window (`cropping_window_capturer_win.cc` of WebRTC):
//!   whatever is visible and touches it, see-through or not;
//! - what such a program would get: from the screen, and from the window itself as they do when it is covered;
//! - how often it has lost the keyboard.
//!
//! `win` presses the Windows key after 1.5 and 3 seconds and says who comes to the front, and for how long Windows has its own Start
//! open. `eats`: it keeps the keys that no finger has pressed and that mean nothing, as what protects games from cheats does.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[link(name = "user32")]
unsafe extern "system" {
    fn PrintWindow(h: HWND, to: HDC, flags: u32) -> BOOL;
}

/// Blue, green, red, as they lie in a picture.
const COLOR: [u8; 3] = [120, 30, 200];
thread_local!(static LOST: Cell<u32> = const { Cell::new(0) });

unsafe extern "system" fn hear(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_KILLFOCUS => LOST.set(LOST.get() + 1),
        // Whoever is there can end it with any key or click.
        WM_KEYDOWN if w.0 != VK_ESCAPE.0 as usize => {}
        WM_KEYDOWN | WM_LBUTTONDOWN | WM_CLOSE => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(h, m, w, l) },
    }
    LRESULT(0)
}
unsafe extern "system" fn eat(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        if code == HC_ACTION as i32 && k.vkCode == 0xE8 && k.flags.contains(LLKHF_INJECTED) {
            return LRESULT(1);
        }
        CallNextHookEx(None, code, w, l)
    }
}
fn exe_of(h: HWND) -> String {
    let path = smooth_platform::util::process_path(smooth_platform::wins::pid(h)).unwrap_or_default();
    path.rsplit('\\').next().unwrap_or_default().to_owned()
}
fn press_win() {
    let key = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_LWIN, dwFlags: if up { KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY } else { KEYEVENTF_EXTENDEDKEY }, ..Default::default() } },
    };
    let sent = unsafe { SendInput(&[key(false)], size_of::<INPUT>() as i32) };
    std::thread::sleep(Duration::from_millis(60));
    println!("  Win pressed: {}", sent + unsafe { SendInput(&[key(true)], size_of::<INPUT>() as i32) } == 2);
}
static OVER: AtomicBool = AtomicBool::new(false);
/// Who is in front, and is the Start of Windows open?
fn look_out() {
    let (start, mut front, mut open) = (Instant::now(), String::new(), None::<Instant>);
    while !OVER.load(Relaxed) {
        let now = exe_of(unsafe { GetForegroundWindow() });
        if now != front {
            println!("  {:.2} s in front: {now}", start.elapsed().as_secs_f32());
            front = now;
        }
        match (smooth_platform::wins::start_open(), open) {
            (true, None) => {
                println!("  {:.2} s THE START OF WINDOWS opens", start.elapsed().as_secs_f32());
                open = Some(Instant::now());
            }
            (false, Some(t)) => {
                println!("  {:.2} s it is gone after {:?}", start.elapsed().as_secs_f32(), t.elapsed());
                open = None;
            }
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}
fn rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(h, &mut r) };
    r
}
fn over(game: HWND) -> Vec<String> {
    let (q, mut out, mut next) = (rect(game), vec![], None);
    while let Ok(h) = unsafe { FindWindowExW(None, next, None, None) } {
        if h == game {
            break;
        }
        next = Some(h);
        let (r, mut cloaked) = (rect(h), 0u32);
        unsafe {
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
            let there = IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && cloaked == 0;
            if !there || r.left.max(q.left) >= r.right.min(q.right) || r.top.max(q.top) >= r.bottom.min(q.bottom) {
                continue;
            }
            let mut name = [0u16; 64];
            let n = GetClassNameW(h, &mut name) as usize;
            out.push(format!("{}:{} {}x{} at {},{}", exe_of(h), String::from_utf16_lossy(&name[..n]), r.right - r.left, r.bottom - r.top, r.left, r.top));
        }
    }
    out
}
/// The colour in the middle: as it is on the screen, or as the window gives it.
fn middle(h: HWND, from_screen: bool) -> &'static str {
    let r = rect(h);
    let (w, high) = (r.right - r.left, r.bottom - r.top);
    let c = unsafe {
        let screen = GetDC(None);
        let to = CreateCompatibleDC(Some(screen));
        let map = CreateCompatibleBitmap(screen, w, high);
        let was = SelectObject(to, map.into());
        let done = if from_screen { BitBlt(to, 0, 0, w, high, Some(screen), r.left, r.top, SRCCOPY).is_ok() } else { PrintWindow(h, to, 2).as_bool() };
        let c = GetPixel(to, w / 2, high / 2).0;
        SelectObject(to, was);
        let _ = DeleteObject(map.into());
        let _ = DeleteDC(to);
        ReleaseDC(None, screen);
        done.then_some(c)
    };
    let ours = u32::from_be_bytes([0, COLOR[0], COLOR[1], COLOR[2]]);
    let far = |c: u32| (0..3).any(|n| ((c >> (8 * n)) as u8).abs_diff((ours >> (8 * n)) as u8) > 6);
    match c {
        None => "refused",
        Some(0) => "BLACK",
        Some(c) if far(c) => "something else",
        _ => "the game",
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let how = args.first().map_or("borderless", String::as_str).to_owned();
    let time = Duration::from_secs(args.get(1).and_then(|a| a.parse().ok()).unwrap_or(5));
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let wc = WNDCLASSW { lpfnWndProc: Some(hear), lpszClassName: w!("SmoothGame"), ..Default::default() };
        RegisterClassW(&wc);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let (style, x, y, w, h) = if how == "window" || how == "below" { (WS_OVERLAPPEDWINDOW, sw / 8, sh / 8, sw * 3 / 4, sh * 3 / 4) } else { (WS_POPUP, 0, 0, sw, sh) };
        let game = CreateWindowExW(WS_EX_APPWINDOW, wc.lpszClassName, w!("Smooth RU: проба"), style, x, y, w, h, None, None, None, None)?;
        let desc = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC { Format: DXGI_FORMAT_B8G8R8A8_UNORM, ..Default::default() },
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            OutputWindow: game,
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            Flags: DXGI_SWAP_CHAIN_FLAG_ALLOW_MODE_SWITCH.0 as u32,
        };
        let (mut chain, mut device, mut to) = (None, None, None);
        D3D11CreateDeviceAndSwapChain(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            Default::default(),
            None,
            D3D11_SDK_VERSION,
            Some(&desc),
            Some(&mut chain),
            Some(&mut device),
            None,
            Some(&mut to),
        )?;
        let (Some(chain), Some(device), Some(to)): (Option<IDXGISwapChain>, Option<ID3D11Device>, Option<ID3D11DeviceContext>) = (chain, device, to) else { return Err(E_FAIL.into()) };
        if how == "below" {
            let _ = SetWindowPos(game, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        } else {
            let _ = ShowWindow(game, SW_SHOW);
            smooth_platform::util::foreground(game);
        }
        if how == "exclusive" {
            println!("exclusive: {:?}", chain.SetFullscreenState(true, None).map_err(|e| e.code()));
            chain.ResizeBuffers(0, 0, 0, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG_ALLOW_MODE_SWITCH)?;
        }
        let has = |what: &str| args.iter().any(|a| a == what);
        if has("eats") {
            smooth_platform::util::thread("eats", || {
                let _ = SetWindowsHookExW(WH_KEYBOARD_LL, Some(eat), None, 0).inspect_err(|e| println!("{e}"));
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).as_bool() {}
            });
        }
        if has("win") {
            smooth_platform::util::thread("looks", look_out);
            smooth_platform::util::thread("presses", || {
                for _ in 0..2 {
                    std::thread::sleep(Duration::from_millis(1500));
                    press_win();
                }
            });
        }
        LOST.set(0);
        let (start, mut look, mut away) = (Instant::now(), Duration::from_millis(1000), 0);
        'all: while start.elapsed() < time {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT {
                    break 'all;
                }
                DispatchMessageW(&m);
            }
            let back: ID3D11Texture2D = chain.GetBuffer(0)?;
            let mut view = None;
            device.CreateRenderTargetView(&back, None, Some(&mut view))?;
            if let Some(v) = &view {
                to.ClearRenderTargetView(v, &[COLOR[2] as f32 / 255.0, COLOR[1] as f32 / 255.0, COLOR[0] as f32 / 255.0, 1.0]);
            }
            let _ = chain.Present(1, Default::default());
            away += (GetForegroundWindow() != game) as u32;
            if start.elapsed() >= look {
                look += Duration::from_millis(1000);
                println!(
                    "{how} {:.1} s: screen: {}, window: {}, pictures without the keyboard {away}, lost it {}x",
                    start.elapsed().as_secs_f32(),
                    middle(game, true),
                    middle(game, false),
                    LOST.get()
                );
                println!("  over it: {:?}", over(game));
                println!("  Windows says a game has the screen: {}", smooth_platform::wins::game_running());
            }
        }
        OVER.store(true, Relaxed);
        let _ = chain.SetFullscreenState(false, None);
        let _ = DestroyWindow(game);
    }
    Ok(())
}
