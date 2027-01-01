//! A window that has the keyboard and still lies behind that of another program, as it happens with browsers in front. Does
//! `wins::front` bring it out? Shows two small windows for about two seconds.
use smooth_platform::{util, wins};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn window(title: PCWSTR, at: i32) -> HWND {
    unsafe { CreateWindowExW(WS_EX_APPWINDOW, w!("STATIC"), title, WS_OVERLAPPEDWINDOW | WS_VISIBLE, at, at, 420, 260, None, None, None, None) }.unwrap()
}
fn wait(ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        let mut m = MSG::default();
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&m) };
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
/// Which of the two is nearer to the one who looks.
fn first(a: HWND, b: HWND) -> HWND {
    wins::all().into_iter().find(|h| *h == a || *h == b).unwrap()
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("other") {
        window(w!("Smooth: the other program"), 200);
        return wait(4000);
    }
    let mut other = std::process::Command::new(std::env::current_exe().unwrap()).arg("other").spawn().unwrap();
    wait(600);
    let theirs = unsafe { FindWindowW(None, w!("Smooth: the other program")) }.unwrap();
    let before = wins::foreground();
    let ours = window(w!("Smooth: the window that was chosen"), 260);
    util::foreground(ours);
    wait(200);
    let back = |h| unsafe { SetWindowPos(h, Some(theirs), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) }.unwrap();
    for turn in 1..=3 {
        back(ours);
        wait(100);
        let (hidden, keyboard) = (first(ours, theirs) == theirs, unsafe { GetForegroundWindow() } == ours);
        wins::front(util::id(ours));
        // What only asking for the keyboard once more would have done.
        wait(60);
        let asked = first(ours, theirs) == ours;
        back(ours);
        wait(300);
        println!("{turn}: behind with the keyboard: {}, in front after asking again: {asked}, after the second look: {}", hidden && keyboard, first(ours, theirs) == ours);
    }
    let _ = unsafe { DestroyWindow(ours) };
    let _ = other.kill();
    let _ = other.wait();
    util::foreground(util::hwnd(before));
    wait(100);
}
