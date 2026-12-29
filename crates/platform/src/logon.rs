//! Starting with Windows, before Explorer does. See `core/logon.rs`.
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::System::Com::*;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::Variant::VARIANT;

/// What Windows calls the user, whatever their name is.
fn sid() -> Result<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        // Aligned like what it is to hold.
        let mut room = [0u64; 32];
        let mut n = 0;
        let r = GetTokenInformation(token, TokenUser, Some(room.as_mut_ptr() as _), size_of_val(&room) as u32, &mut n);
        let _ = CloseHandle(token);
        r?;
        let mut text = PWSTR::null();
        ConvertSidToStringSidW((*(room.as_ptr() as *const TOKEN_USER)).User.Sid, &mut text)?;
        let s = text.to_string().unwrap_or_default();
        LocalFree(Some(HLOCAL(text.0 as _)));
        Ok(s)
    }
}

/// The tasks of everybody on this computer lie in one place, so each user has one with their name.
pub fn name(app: &str) -> String {
    let user: String = std::env::var("USERNAME").unwrap_or_default().chars().filter(|c| !r#"\/:*?"<>|"#.contains(*c) && *c >= ' ').collect();
    format!("{app} ({user})")
}

/// The scheduler is asked on a thread of its own: whoever asks may have set up COM in another way, or not at all.
fn ask<T: Send + 'static>(what: impl FnOnce(&ITaskFolder) -> Result<T> + Send + 'static) -> Result<T> {
    let done = std::thread::Builder::new().name("logon".into()).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let none = VARIANT::default();
        s.Connect(&none, &none, &none, &none)?;
        what(&s.GetFolder(&BSTR::from(r"\"))?)
    });
    done.map_err(|e| Error::new(E_FAIL, e.to_string()))?.join().unwrap_or_else(|_| Err(E_FAIL.into()))
}

/// Start this program whenever the user signs in. Needs no administrator, and is left as it is if it says the same already.
pub fn start(name: &str, about: &str, exe: &str, args: &str) -> Result<()> {
    if xml(name).is_some_and(|t| smooth_core::logon::does(&t, exe, args)) {
        return Ok(());
    }
    let (name, task) = (name.to_string(), smooth_core::logon::task(&sid()?, about, exe, args));
    ask(move |f| unsafe {
        let none = VARIANT::default();
        f.RegisterTask(&BSTR::from(name), &BSTR::from(task), TASK_CREATE_OR_UPDATE.0, &none, &none, TASK_LOGON_INTERACTIVE_TOKEN, &none).map(drop)
    })
}
pub fn xml(name: &str) -> Option<String> {
    let name = name.to_string();
    ask(move |f| unsafe { Ok(f.GetTask(&BSTR::from(name))?.Xml()?.to_string()) }).ok()
}
/// No longer. A program that it has started goes on.
pub fn stop(name: &str) -> Result<()> {
    let name = name.to_string();
    if xml(&name).is_none() {
        return Ok(());
    }
    ask(move |f| unsafe { f.DeleteTask(&BSTR::from(name), 0) })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_task_comes_and_goes_without_an_administrator() {
        assert!(sid().unwrap().starts_with("S-1-5-"));
        let n = format!("smooth-test-{}", std::process::id());
        // Nothing would happen even if somebody signed in right now.
        let exe = crate::util::system("where.exe");
        assert!(xml(&n).is_none() && stop(&n).is_ok());
        start(&n, "A test of Smooth", &exe, "/q where").unwrap();
        let t = xml(&n).unwrap();
        assert!(smooth_core::logon::does(&t, &exe, "/q where"), "{t}");
        assert!(t.contains("<LogonTrigger>") && !t.contains("HighestAvailable"), "{t}");
        // Once more with something else, as after the program was moved.
        start(&n, "A test of Smooth", &exe, "/q cmd").unwrap();
        assert!(smooth_core::logon::does(&xml(&n).unwrap(), &exe, "/q cmd"));
        stop(&n).unwrap();
        assert!(xml(&n).is_none());
    }
}
