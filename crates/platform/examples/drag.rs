//! Does a hidden bar come out for a file that is dragged to its edge? `drag <process id of Smooth> <top|bottom> <move|drag> <file>`
//! Takes the pointer for about three seconds: to the edge, a little way back, and where it was. `move` does the same with
//! nothing in hand. Says when the window of Smooth that takes the clicks changed its size. The file is never dropped.
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static STOP: AtomicBool = AtomicBool::new(false);
thread_local!(static FILE: RefCell<Option<IDataObject>> = const { RefCell::new(None) });

#[implement(IDropSource)]
struct Hand;
impl IDropSource_Impl for Hand_Impl {
    fn QueryContinueDrag(&self, _: BOOL, _: MODIFIERKEYS_FLAGS) -> HRESULT {
        if STOP.load(Relaxed) {
            DRAGDROP_S_CANCEL
        } else {
            S_OK
        }
    }
    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if m == WM_LBUTTONDOWN {
            if let Some(d) = FILE.with_borrow(|f| f.clone()) {
                let (source, mut did): (IDropSource, _) = (Hand.into(), DROPEFFECT_NONE);
                let r = DoDragDrop(&d, &source, DROPEFFECT_COPY | DROPEFFECT_LINK, &mut did);
                println!("the drag ended with {r:?}");
            }
            return LRESULT(0);
        }
        DefWindowProcW(h, m, w, l)
    }
}

fn mouse(flags: MOUSE_EVENT_FLAGS, to: (i32, i32)) {
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let part = |v: i32, of: i32| ((v as i64 * 65535 + of as i64 / 2) / (of as i64 - 1)) as i32;
    let mi = MOUSEINPUT { dx: part(to.0, w), dy: part(to.1, h), dwFlags: flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_MOVE, ..Default::default() };
    unsafe { SendInput(&[INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }], size_of::<INPUT>() as i32) };
}
/// The window of that process which takes the clicks: how much room it takes now.
fn bar(pid: u32) -> Option<RECT> {
    let mut next = None;
    while let Ok(h) = unsafe { FindWindowExW(None, next, w!("SmoothShell"), None) } {
        next = Some(h);
        let (mut of, mut r) = (0, RECT::default());
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut of));
            if of == pid && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 == 0 && IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() {
                return Some(r);
            }
        }
    }
    None
}

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (pid, top, drag) = (a[0].parse::<u32>().expect("a process id"), a[1] == "top", a[2] == "drag");
    unsafe {
        let _ = SetProcessDPIAware();
        OleInitialize(None)?;
        if drag {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(a[3].as_str()), None)?;
            FILE.set(Some(item.BindToHandler(None, &BHID_DataObject)?));
        }
        let name = w!("SmoothDragTrial");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: name, ..Default::default() });
        let (w, high) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let from = (w / 2, high / 2);
        let h = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            name,
            w!("Smooth: drag trial"),
            WS_POPUP | WS_BORDER | WS_VISIBLE,
            from.0 - 120,
            from.1 - 50,
            240,
            100,
            None,
            None,
            None,
            None,
        )?;
        let mut was = POINT::default();
        GetCursorPos(&mut was)?;
        let (began, me) = (Instant::now(), h.0 as isize);
        std::thread::spawn(move || {
            let (edge, inside) = if top { (0, 40) } else { (high - 1, high - 41) };
            let watch = |what: &str, ms: u64, last: &mut Option<RECT>| {
                let until = Instant::now() + Duration::from_millis(ms);
                while Instant::now() < until {
                    let now = bar(pid);
                    if now != *last {
                        println!("{:5} ms, {what}: {}", began.elapsed().as_millis(), now.map_or("no window".into(), |r| format!("{}x{} at {},{}", r.right - r.left, r.bottom - r.top, r.left, r.top)));
                        *last = now;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            };
            let glide = |a: (i32, i32), b: (i32, i32)| {
                for i in 1..=20 {
                    mouse(Default::default(), (a.0 + (b.0 - a.0) * i / 20, a.1 + (b.1 - a.1) * i / 20));
                    std::thread::sleep(Duration::from_millis(12));
                }
            };
            let mut last = None;
            mouse(Default::default(), from);
            watch("waiting", 150, &mut last);
            if drag {
                mouse(MOUSEEVENTF_LEFTDOWN, from);
            }
            watch("pressed", 100, &mut last);
            glide(from, (from.0, edge));
            watch("at the edge", 900, &mut last);
            glide((from.0, edge), (from.0, inside));
            watch("a little inside", 700, &mut last);
            STOP.store(true, Relaxed);
            glide((from.0, inside), from);
            if drag {
                mouse(MOUSEEVENTF_LEFTUP, from);
            }
            let _ = SetCursorPos(was.x, was.y);
            watch("gone", 250, &mut last);
            let _ = PostMessageW(Some(HWND(me as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        });
        let mut m = MSG::default();
        while IsWindow(Some(h)).as_bool() && GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
        FILE.take();
        OleUninitialize();
    }
    Ok(())
}
