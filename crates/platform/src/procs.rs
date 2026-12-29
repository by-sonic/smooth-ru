//! The processes of the computer and how to end one. Read only while something shows them.
use crate::util::text;
use smooth_core::procs::{needed, Proc};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Wdk::System::SystemInformation::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;

/// The beginning of what `NtQuerySystemInformation` writes about each process, in 64-bit Windows since 7.
/// One question answers for all of them, those of the system included, and none has to be opened for it.
#[repr(C)]
#[derive(Clone, Copy)]
struct Raw {
    /// Bytes to the next one, 0 for the last.
    next: u32,
    threads: u32,
    /// What Task Manager calls memory: in use, and not shared with others.
    own_memory: i64,
    _faults: [u32; 2],
    _cycles: u64,
    born: i64,
    user: i64,
    kernel: i64,
    name_bytes: u16,
    _name_room: u16,
    name: *const u16,
    _priority: i32,
    pid: usize,
    parent: usize,
    handles: u32,
    _session: u32,
    _key: usize,
    /// Addresses, page faults, working sets, pools, pages and how often something was read or written.
    _more: [u64; 15],
    read: i64,
    written: i64,
    _other: i64,
}

/// The computer at one moment.
#[derive(Clone, Debug, Default)]
pub struct Look {
    pub procs: Vec<Proc>,
    pub threads: u32,
    pub handles: u32,
    /// What a process does for others, by its number.
    pub services: HashMap<u32, Vec<Service>>,
}

#[derive(Default)]
pub struct Watch {
    /// When it started, how long it has worked, how much it has read and written: by its number.
    seen: HashMap<u32, (u64, u64, u64)>,
    /// Where it is, asked only once.
    paths: HashMap<(u32, u64), String>,
    /// The letters of the disks and what the kernel calls them.
    disks: Vec<(String, String)>,
    total: u64,
    at: Option<Instant>,
    room: Vec<u64>,
    /// They seldom change, so they are asked for only now and then.
    services: Option<(Instant, HashMap<u32, Vec<Service>>)>,
}

impl Watch {
    /// Old numbers say nothing about the last second.
    pub fn forget(&mut self) {
        *self = Watch::default();
    }

    pub fn look(&mut self) -> Look {
        let now = Instant::now();
        if self.at.is_some_and(|t| now - t > Duration::from_secs(5)) {
            (self.seen, self.at) = Default::default();
        }
        let total = crate::stats::cpu_times().1;
        let Some(bytes) = self.ask() else { return Look::default() };
        let (dt, secs) = (total.saturating_sub(self.total), self.at.map_or(0.0, |t| (now - t).as_secs_f64()));
        let windows = std::env::var("SystemRoot").unwrap_or_default();
        if self.disks.is_empty() {
            self.disks = disks();
        }
        let (mut out, mut seen, mut paths) = (Look::default(), HashMap::with_capacity(self.seen.len() + 16), HashMap::with_capacity(self.paths.len() + 16));
        let start = self.room.as_ptr() as *const u8;
        let mut at = 0;
        while at + size_of::<Raw>() <= bytes {
            // Windows keeps every entry on a multiple of eight.
            let r = unsafe { *(start.add(at) as *const Raw) };
            let pid = r.pid as u32;
            out.threads += r.threads;
            out.handles += r.handles;
            // Number 0 is the processor doing nothing.
            if pid != 0 {
                let name = if r.name.is_null() { String::new() } else { String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(r.name, r.name_bytes as usize / 2) }) };
                let (born, used, moved) = (r.born as u64, (r.user + r.kernel) as u64, (r.read + r.written) as u64);
                let was = self.seen.get(&pid).copied();
                let same = was.filter(|w| w.0 == born);
                seen.insert(pid, (born, used, moved));
                let path = self.paths.remove(&(pid, born)).unwrap_or_else(|| path(pid).or_else(|| path_from_outside(pid, &self.disks)).unwrap_or_default());
                let known = Some(path.as_str()).filter(|p| !p.is_empty());
                out.procs.push(Proc {
                    pid,
                    parent: r.parent as u32,
                    born,
                    cpu: process_cpu(was.map(|w| (w.0, w.1)), born, used, dt),
                    memory: r.own_memory.max(0) as u64,
                    io: same.filter(|_| secs > 0.0).map_or(0.0, |w| moved.saturating_sub(w.2) as f64 / secs),
                    needed: needed(&name, pid, known, &windows),
                    exe: known.map_or(name, String::from),
                });
                paths.insert((pid, born), path);
            }
            if r.next == 0 {
                break;
            }
            at += r.next as usize;
        }
        (self.seen, self.paths, self.total, self.at) = (seen, paths, total, Some(now));
        if self.services.as_ref().is_none_or(|s| now - s.0 > Duration::from_secs(5)) {
            self.services = Some((now, services()));
        }
        out.services = self.services.as_ref().map(|s| s.1.clone()).unwrap_or_default();
        out
    }

    /// How many bytes were written into the room for them.
    fn ask(&mut self) -> Option<usize> {
        for _ in 0..6 {
            let mut n = 0;
            let size = self.room.len() * 8;
            let r = unsafe { NtQuerySystemInformation(SystemProcessInformation, self.room.as_mut_ptr() as _, size as u32, &mut n) };
            if r.is_ok() {
                return Some((n as usize).min(size));
            }
            if r != STATUS_INFO_LENGTH_MISMATCH {
                return None;
            }
            // Some more, for what starts until the next try.
            self.room.resize(n as usize / 8 + 8192, 0);
        }
        None
    }
}

/// Which part of all processors a process has used since the last look.
fn process_cpu(old: Option<(u64, u64)>, born: u64, used: u64, dt: u64) -> f32 {
    match old {
        // A number used again belongs to another process, which has not done what the one before did.
        Some((b, u)) if b == born && dt > 0 => used.saturating_sub(u) as f32 / dt as f32,
        _ => 0.0,
    }
}
fn path(pid: u32) -> Option<String> {
    let mut b = [0u16; 1024];
    let mut n = b.len() as u32;
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        r.ok().map(|_| text(&b[..n as usize]))
    }
}

/// The same for services, which do not let us open them. Windows tells the name of the file anyway, the way the kernel writes it.
fn path_from_outside(pid: u32, disks: &[(String, String)]) -> Option<String> {
    #[repr(C)]
    struct Ask {
        pid: usize,
        name: UNICODE_STRING,
    }
    const BY_NUMBER: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(88);
    let mut b = [0u16; 1024];
    let mut ask = Ask { pid: pid as usize, name: UNICODE_STRING { Length: 0, MaximumLength: size_of_val(&b) as u16, Buffer: PWSTR(b.as_mut_ptr()) } };
    unsafe { NtQuerySystemInformation(BY_NUMBER, &mut ask as *mut _ as _, size_of::<Ask>() as u32, std::ptr::null_mut()) }.ok().ok()?;
    let n = ask.name.Length as usize / 2;
    with_letter(&String::from_utf16_lossy(b.get(..n)?), disks)
}
/// `\Device\HarddiskVolume3\Windows` → `C:\Windows`.
fn with_letter(path: &str, disks: &[(String, String)]) -> Option<String> {
    disks.iter().find_map(|(letter, name)| Some(format!("{letter}{}", path.strip_prefix(name.as_str()).filter(|r| r.starts_with('\\'))?)))
}
fn disks() -> Vec<(String, String)> {
    let name = |letter: &String| {
        let mut b = [0u16; 512];
        let n = unsafe { windows::Win32::Storage::FileSystem::QueryDosDeviceW(&HSTRING::from(letter), Some(&mut b)) };
        (n > 0).then(|| text(&b))
    };
    crate::stats::fixed().into_iter().map(|l| format!("{l}:")).filter_map(|l| name(&l).map(|n| (l, n))).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    /// It had ended by itself, or its number belongs to somebody else now.
    Gone,
    /// It runs with more rights than we have.
    Denied,
}
/// End exactly the process that was shown, and no other that got its number since.
pub fn end(pid: u32, born: u64) -> End {
    unsafe {
        let p = match OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(p) => p,
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => return End::Denied,
            Err(_) => return End::Gone,
        };
        let (mut a, mut b, mut k, mut u) = Default::default();
        let same = GetProcessTimes(p, &mut a, &mut b, &mut k, &mut u).is_ok() && crate::stats::ft(a) == born;
        let r = match () {
            _ if !same => End::Gone,
            _ if TerminateProcess(p, 1).is_ok() => End::Done,
            // It says no to those that are about to be gone, too.
            _ if WaitForSingleObject(p, 0) == WAIT_OBJECT_0 => End::Gone,
            _ => End::Denied,
        };
        let _ = CloseHandle(p);
        r
    }
}
/// What a copy of us is started with to end processes as an administrator, followed by their numbers and when they started.
pub const ARGUMENT: &str = "--end";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Done,
    /// The user would rather not.
    No,
    Failed,
}
/// The same with the rights of an administrator. Windows asks the user first. Blocks until it is over.
///
/// Another copy of us does it, and not `taskkill`: about a service we may not even ask whether its number still belongs to it, so whoever
/// is allowed to has to look.
pub fn end_as_admin(all: &[(u32, u64)]) -> Asked {
    let list: String = all.iter().map(|(pid, born)| format!(" {pid}:{born}")).collect();
    let Ok(me) = std::env::current_exe() else { return Asked::Failed };
    match crate::util::run_as_admin(&me.to_string_lossy(), &format!("{ARGUMENT}{list}"), Duration::from_secs(60)) {
        Ok(Some(0)) => Asked::Done,
        Ok(_) => Asked::Failed,
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Asked::No,
        Err(_) => Asked::Failed,
    }
}
/// The other copy: how many it could not end.
pub fn serve(args: &[String]) -> i32 {
    see_all();
    let l = Watch::default().look();
    let mut left = 0;
    for a in args {
        let Some((pid, born)) = a.split_once(':').and_then(|(p, b)| Some((p.parse::<u32>().ok()?, b.parse::<u64>().ok()?))) else { continue };
        let Some(p) = l.procs.iter().find(|p| p.pid == pid && p.born == born) else { continue };
        // Whoever has started us, this must not end the session.
        if p.needed {
            left += 1;
            continue;
        }
        // Windows starts a service again that has only gone away. One that was told to stop stays so.
        let told = l.services.get(&pid).is_some_and(|s| s.iter().any(|s| stop(&s.name)));
        for _ in 0..if told { 30 } else { 0 } {
            if !alive(pid, born) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if alive(pid, born) && end(pid, born) == End::Denied {
            left += 1;
        }
    }
    left
}
fn alive(pid: u32, born: u64) -> bool {
    unsafe {
        let p = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(p) => p,
            // One that may not be looked at is there all the same.
            Err(e) => return e.code() == ERROR_ACCESS_DENIED.to_hresult(),
        };
        let ((mut a, mut b, mut k, mut u), mut code) = (Default::default(), 0);
        let same = GetProcessTimes(p, &mut a, &mut b, &mut k, &mut u).is_ok() && crate::stats::ft(a) == born;
        let runs = GetExitCodeProcess(p, &mut code).is_ok() && code == STILL_ACTIVE.0 as u32;
        let _ = CloseHandle(p);
        same && runs
    }
}
/// An administrator may look at the processes of the system only after saying so.
fn see_all() {
    use windows::Win32::Security::*;
    unsafe {
        let mut t = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t).is_err() {
            return;
        }
        let mut p = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
        p.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        if LookupPrivilegeValueW(None, SE_DEBUG_NAME, &mut p.Privileges[0].Luid).is_ok() {
            let _ = AdjustTokenPrivileges(t, false, Some(&p), 0, None, None);
        }
        let _ = CloseHandle(t);
    }
}

/// A service of Windows or of a program that runs all the time.
#[derive(Clone, Debug, PartialEq)]
pub struct Service {
    pub name: String,
    /// For people.
    pub title: String,
}
/// Those that run, by their process. Several can share one.
pub fn services() -> HashMap<u32, Vec<Service>> {
    use windows::Win32::System::Services::*;
    let mut out: HashMap<u32, Vec<Service>> = HashMap::new();
    unsafe {
        let Ok(m) = OpenSCManagerW(None, None, SC_MANAGER_ENUMERATE_SERVICE) else { return out };
        let (mut size, mut n) = (0, 0);
        let _ = EnumServicesStatusExW(m, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE, None, &mut size, &mut n, None, None);
        // Some more room, for one that starts in between.
        let mut b = vec![0u64; size as usize / 8 + 1024];
        let room = std::slice::from_raw_parts_mut(b.as_mut_ptr() as *mut u8, b.len() * 8);
        if EnumServicesStatusExW(m, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE, Some(room), &mut size, &mut n, None, None).is_ok() {
            for s in std::slice::from_raw_parts(b.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, n as usize) {
                let text = |p: PWSTR| p.to_string().unwrap_or_default();
                out.entry(s.ServiceStatusProcess.dwProcessId).or_default().push(Service { name: text(s.lpServiceName), title: text(s.lpDisplayName) });
            }
        }
        let _ = CloseServiceHandle(m);
    }
    out
}
/// Whether it has heard us.
fn stop(name: &str) -> bool {
    use windows::Win32::System::Services::*;
    unsafe {
        let Ok(m) = OpenSCManagerW(None, None, SC_MANAGER_CONNECT) else { return false };
        let done = OpenServiceW(m, &HSTRING::from(name), SERVICE_STOP).is_ok_and(|s| {
            let mut now = SERVICE_STATUS::default();
            let r = ControlService(s, SERVICE_CONTROL_STOP, &mut now).is_ok();
            let _ = CloseServiceHandle(s);
            r
        });
        let _ = CloseServiceHandle(m);
        done
    }
}

/// What the processor is called.
pub fn processor() -> String {
    let name = crate::util::reg_text(windows::Win32::System::Registry::HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString").unwrap_or_default();
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_layout_is_the_one_of_windows() {
        assert_eq!(size_of::<Raw>(), 256);
        let r = std::mem::MaybeUninit::<Raw>::uninit();
        let p = r.as_ptr();
        let at = |q: *const u8| q as usize - p as usize;
        unsafe {
            assert_eq!(
                [at(&raw const (*p).born as _), at(&raw const (*p).name as _), at(&raw const (*p).pid as _), at(&raw const (*p).handles as _), at(&raw const (*p).read as _)],
                [32, 64, 80, 96, 232]
            );
        }
    }
    #[test]
    fn this_process_is_among_them() {
        let mut w = Watch::default();
        let first = w.look();
        let me = std::process::id();
        let p = first.procs.iter().find(|p| p.pid == me).expect("this test runs, so it has to be there").clone();
        assert!(p.exe.eq_ignore_ascii_case(&std::env::current_exe().unwrap().to_string_lossy()), "{}", p.exe);
        assert!(p.memory > 100_000 && p.born > 0 && !p.needed);
        assert!(first.procs.len() > 20 && first.threads > 100);
        assert!(first.procs.iter().any(|p| p.exe.to_lowercase().contains("csrss") && p.needed));
        // Half a second of work shows.
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(500) {
            std::hint::black_box(t.elapsed());
        }
        let cpu = w.look().procs.iter().find(|p| p.pid == me).unwrap().cpu;
        assert!(cpu > 0.0 && cpu <= 1.0, "{cpu}");
    }
    #[test]
    fn a_path_without_opening_the_process() {
        let me = std::process::id();
        assert!(path_from_outside(me, &disks()).is_some_and(|p| path(me).is_some_and(|q| q.eq_ignore_ascii_case(&p))), "both ways lead to the same file");
        let two = [("C:".to_string(), r"\Device\HarddiskVolume3".to_string()), ("D:".to_string(), r"\Device\HarddiskVolume31".to_string())];
        assert_eq!(with_letter(r"\Device\HarddiskVolume31\a.exe", &two).as_deref(), Some(r"D:\a.exe"));
        assert_eq!(with_letter(r"\Device\Mup\server\a.exe", &two), None);
    }
    #[test]
    fn only_the_very_process_is_ended() {
        use std::os::windows::process::CommandExt;
        let mut child = std::process::Command::new("ping.exe").args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn().unwrap();
        let all = Watch::default().look();
        let p = all.procs.iter().find(|p| p.pid == child.id()).unwrap();
        assert_eq!(end(p.pid, p.born + 1), End::Gone, "the same number, but another process");
        assert!(child.try_wait().unwrap().is_none(), "it still runs");
        assert_eq!(end(p.pid, p.born), End::Done);
        assert_eq!(child.wait().unwrap().code(), Some(1));
    }
    #[test]
    fn a_number_used_again_has_done_nothing_yet() {
        assert_eq!(process_cpu(None, 10, 50, 100), 0.0);
        assert_eq!(process_cpu(Some((10, 20)), 10, 45, 100), 0.25);
        assert_eq!(process_cpu(Some((10, 20)), 99, 45, 100), 0.0);
    }
    #[test]
    fn services_are_known_by_their_process() {
        let all = services();
        let l = Watch::default().look();
        // Any Windows has a few dozen of them, in processes we have in the list too.
        assert!(all.len() > 10 && all.values().flatten().all(|s| !s.name.is_empty() && !s.title.is_empty()));
        assert!(all.keys().filter(|pid| l.procs.iter().any(|p| p.pid == **pid)).count() * 10 > all.len() * 8);
    }
    #[test]
    fn the_copy_with_rights_ends_only_what_was_meant() {
        use std::os::windows::process::CommandExt;
        let start = || std::process::Command::new("ping.exe").args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn().unwrap();
        let (mut one, mut two) = (start(), start());
        let l = Watch::default().look();
        let born = |pid| l.procs.iter().find(|p| p.pid == pid).unwrap().born;
        let needed = l.procs.iter().find(|p| p.needed && p.pid > 4).unwrap();
        // The right one; another that only has the number; nonsense; and one Windows needs.
        let args = [format!("{}:{}", one.id(), born(one.id())), format!("{}:{}", two.id(), born(two.id()) + 1), "x".into(), "12".into()];
        assert_eq!(serve(&args), 0);
        assert_eq!(one.wait().unwrap().code(), Some(1));
        assert!(two.try_wait().unwrap().is_none(), "somebody else's number");
        assert_eq!(serve(&[format!("{}:{}", needed.pid, needed.born)]), 1);
        // Few may look at this one, and it always runs.
        let closed = l.procs.iter().find(|p| p.exe.to_lowercase().ends_with("csrss.exe")).unwrap();
        assert!(alive(closed.pid, closed.born) && !alive(one.id(), born(one.id())));
        two.kill().unwrap();
        two.wait().unwrap();
    }
}
