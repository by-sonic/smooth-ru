//! Which file is selected in Explorer or on the desktop. Explorer is asked for it, so this blocks: call it on a thread of its own.
use crate::util::{hwnd, id, take};
use crate::wins::class;
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Whether the keys go to a list of files: not to a name that is being changed, not to the address and not to the search.
/// Quick enough for the keyboard hook.
pub fn in_a_list() -> bool {
    unsafe {
        let front = GetForegroundWindow();
        if !is_explorer(&class(front)) {
            return false;
        }
        let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(GetWindowThreadProcessId(front, None), &mut g).is_ok() && matches!(class(g.hwndFocus).as_str(), "DirectUIHWND" | "SysListView32" | "SHELLDLL_DefView")
    }
}
fn is_explorer(class: &str) -> bool {
    matches!(class, "CabinetWClass" | "ExploreWClass") || is_desktop(class)
}
fn is_desktop(class: &str) -> bool {
    matches!(class, "Progman" | "WorkerW")
}

/// The path of what is selected in a window of Explorer; the one with the focus, if there are several.
pub fn selected(window: isize) -> Option<String> {
    unsafe {
        let view: IFolderView2 = browser(hwnd(window))?.QueryActiveShellView().ok()?.cast().ok()?;
        let all: IShellItemArray = view.GetSelection(false).ok()?;
        let path = |i: &IShellItem| i.GetDisplayName(SIGDN_FILESYSPATH).ok().map(take);
        let picked: Vec<String> = (0..all.GetCount().ok()?.min(200)).filter_map(|n| path(&all.GetItemAt(n).ok()?)).collect();
        let focused = view.GetFocusedItem().ok().and_then(|n| path(&view.GetItem::<IShellItem>(n).ok()?));
        focused.filter(|f| picked.contains(f)).or(picked.into_iter().next())
    }
}
fn of(d: IDispatch) -> Option<IShellBrowser> {
    unsafe { d.cast::<IServiceProvider>().ok()?.QueryService(&SID_STopLevelBrowser).ok() }
}
/// The part of Explorer that shows the desktop.
pub(crate) fn desktop() -> Option<IShellBrowser> {
    unsafe {
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
        let (mut h, nothing) = (0, VARIANT::default());
        of(all.FindWindowSW(&VARIANT::from(CSIDL_DESKTOP as i32), &nothing, SWC_DESKTOP, &mut h, SWFO_NEEDDISPATCH).ok()?)
    }
}
unsafe fn browser(front: HWND) -> Option<IShellBrowser> {
    unsafe {
        if is_desktop(&class(front)) {
            return desktop();
        }
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
        // Every tab is one of them, and all of a window say the same window. The one that is seen is the topmost.
        let tab = FindWindowExW(Some(front), None, w!("ShellTabWindowClass"), None).ok();
        let mut only = None;
        for i in 0..all.Count().ok()? {
            let Some(d) = all.Item(&VARIANT::from(i)).ok() else { continue };
            if d.cast::<IWebBrowserApp>().and_then(|b| b.HWND()).is_ok_and(|h| h.0 == id(front)) {
                let Some(b) = of(d) else { continue };
                if tab.is_none_or(|t| b.GetWindow().is_ok_and(|w| w == t)) {
                    return Some(b);
                }
                only = Some(b);
            }
        }
        only
    }
}
