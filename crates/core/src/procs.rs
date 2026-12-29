//! What runs on the computer, one line per program instead of one per process.
use std::cmp::Ordering;
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proc {
    pub pid: u32,
    /// Whoever started it. The number may belong to somebody else by now.
    pub parent: u32,
    /// When it started. Together with the number it means this process and no later one.
    pub born: u64,
    /// The path, or only a name where Windows does not tell more.
    pub exe: String,
    /// The part of the whole processor, 0–1.
    pub cpu: f32,
    pub memory: u64,
    /// Bytes read and written per second, wherever to.
    pub io: f64,
    /// Windows cannot do without it, or does not let go of it.
    pub needed: bool,
}

/// A program: its own processes and those of its helpers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    /// The file it is known by.
    pub exe: String,
    /// The largest first.
    pub all: Vec<Proc>,
    pub cpu: f32,
    pub memory: u64,
    pub io: f64,
}
impl Group {
    pub fn needed(&self) -> bool {
        self.all.iter().any(|p| p.needed)
    }
}

/// What the list is sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Name,
    Cpu,
    Memory,
    Io,
}

/// Ending one of these ends the session or the computer. `path`: where it is, if Windows tells.
pub fn needed(name: &str, pid: u32, path: Option<&str>, windows: &str) -> bool {
    const CORE: [&str; 12] =
        ["csrss.exe", "dwm.exe", "fontdrvhost.exe", "lsaiso.exe", "lsass.exe", "securityhealthservice.exe", "services.exe", "sihost.exe", "smss.exe", "svchost.exe", "wininit.exe", "winlogon.exe"];
    // Without `.exe` they are parts of the kernel: Registry, Memory Compression, Secure System.
    if pid <= 4 || !name.contains('.') {
        return true;
    }
    let name = name.to_lowercase();
    // Somebody else's program may have the same name; that one can go.
    let path = path.map(str::to_lowercase);
    let own = path.as_ref().is_none_or(|p| p.starts_with(&(windows.trim_end_matches('\\').to_lowercase() + "\\")));
    // The antivirus of Windows says no even to an administrator, so there is no point in asking for one.
    own && CORE.contains(&name.as_str()) || path.is_some_and(|p| p.get(1..).is_some_and(|p| p.starts_with(r":\programdata\microsoft\windows defender\")))
}

fn folder(exe: &str) -> &str {
    exe.rfind('\\').map_or("", |i| &exe[..i])
}
fn file(exe: &str) -> &str {
    exe.rsplit('\\').next().unwrap_or(exe)
}
/// Whether a program came with the one that started it, so that for a person both are one. Both in small letters.
pub(crate) fn helper(exe: &str, of: &str) -> bool {
    // The browser inside other programs. By itself it is nobody.
    if file(exe) == "msedgewebview2.exe" {
        return true;
    }
    let home = folder(of);
    // `C:\Steam` belongs to one program, `C:\Windows` and `C:\Program Files` to many.
    let last = home.rsplit('\\').next().unwrap_or_default();
    let shared = home.split('\\').count() < 2 || home.split('\\').any(|f| f == "windows") || ["program files", "program files (x86)", "programs"].contains(&last);
    // Where a launcher keeps the games it starts. Those are programs of their own.
    let game = |r: &str| matches!(r.split('\\').nth(1), Some("steamapps" | "games"));
    !shared && exe.strip_prefix(home).is_some_and(|r| r.starts_with('\\') && !game(r))
}

/// Programs that only run something somebody else has written. One of them in the Start menu says nothing about the others.
pub fn runs_others(exe: &str) -> bool {
    const THOSE: [&str; 15] = ["cmd", "conhost", "cscript", "java", "javaw", "msiexec", "mshta", "node", "powershell", "pwsh", "py", "python", "pythonw", "rundll32", "wscript"];
    let name = file(exe).to_lowercase();
    name.strip_suffix(".exe").is_some_and(|n| THOSE.contains(&n))
}

/// Put the processes of each program together.
pub fn group(all: Vec<Proc>) -> Vec<Group> {
    let low: Vec<String> = all.iter().map(|p| p.exe.to_lowercase()).collect();
    let at: HashMap<u32, usize> = all.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
    // The process that stands for the program: the topmost one of the same family.
    let head = |mut i: usize| {
        // More steps than anybody has ancestors, should two of them ever name each other.
        for _ in 0..32 {
            let up = at.get(&all[i].parent).copied().filter(|&u| u != i && all[u].born <= all[i].born && !all[u].needed);
            match up.filter(|&u| low[u] == low[i] || helper(&low[i], &low[u])) {
                Some(u) => i = u,
                None => break,
            }
        }
        i
    };
    let heads: Vec<usize> = (0..all.len()).map(head).collect();
    let mut place: HashMap<&str, usize> = HashMap::new();
    let mut out: Vec<Group> = vec![];
    for (p, h) in all.iter().zip(heads) {
        let n = *place.entry(&low[h]).or_insert_with(|| {
            out.push(Group { exe: all[h].exe.clone(), ..Default::default() });
            out.len() - 1
        });
        let g = &mut out[n];
        g.cpu += p.cpu;
        g.memory += p.memory;
        g.io += p.io;
        g.all.push(p.clone());
    }
    for g in &mut out {
        g.all.sort_by(|a, b| b.memory.cmp(&a.memory).then(a.pid.cmp(&b.pid)));
    }
    out
}

/// The order somebody sees while they point at the list, and the line they point at.
#[derive(Clone, Copy, Debug)]
pub struct Still<'a> {
    pub order: &'a [String],
    pub at: Option<&'a str>,
}
/// Sort the list. While somebody points at it, it stays as it is: a line that jumps away under the pointer would have another program
/// ended. What has just started takes its place among the others all the same, but never above that line, because it would move it.
pub fn arrange(v: &mut Vec<Group>, by: By, turned: bool, still: Option<Still>, name: impl Fn(&str) -> String) {
    let names: HashMap<String, String> = v.iter().map(|g| (g.exe.clone(), name(&g.exe).to_lowercase())).collect();
    let usual = |a: &Group, b: &Group| {
        let o = match by {
            By::Name => Ordering::Equal,
            By::Cpu => b.cpu.total_cmp(&a.cpu),
            By::Memory => b.memory.cmp(&a.memory),
            By::Io => b.io.total_cmp(&a.io),
        };
        let o = o.then_with(|| names[&a.exe].cmp(&names[&b.exe])).then_with(|| a.exe.cmp(&b.exe));
        if turned {
            o.reverse()
        } else {
            o
        }
    };
    v.sort_by(usual);
    let Some(still) = still else { return };
    let places: HashMap<&str, usize> = still.order.iter().enumerate().map(|(i, e)| (e.as_str(), i)).collect();
    let (mut old, new): (Vec<Group>, Vec<Group>) = std::mem::take(v).into_iter().partition(|g| places.contains_key(g.exe.as_str()));
    old.sort_by_key(|g| places[g.exe.as_str()]);
    for g in new {
        let place = old.iter().position(|o| usual(&g, o) == Ordering::Less).unwrap_or(old.len());
        let below = still.at.and_then(|at| old.iter().position(|o| o.exe == at)).map_or(0, |i| i + 1);
        old.insert(place.max(below), g);
    }
    *v = old;
}

/// Whether a program is meant by what was typed: a part of its name, of its file or the number of a process.
pub fn meant(g: &Group, name: &str, typed: &str) -> bool {
    let q = typed.trim().to_lowercase();
    q.is_empty() || name.to_lowercase().contains(&q) || g.all.iter().any(|p| file(&p.exe.to_lowercase()).contains(&q) || p.pid.to_string() == q)
}

/// Whether a program starts with Windows, from what Task Manager has written down about it: the first bit says no.
/// Without a word it does.
pub fn allowed(note: Option<&[u8]>) -> bool {
    note.and_then(|b| b.first()).is_none_or(|b| b & 1 == 0)
}
/// The same the other way round. `now`: since when it does not, in the time of Windows.
pub fn verdict(on: bool, now: u64) -> [u8; 12] {
    let mut b = [0; 12];
    b[0] = if on { 2 } else { 3 };
    if !on {
        b[4..].copy_from_slice(&now.to_le_bytes());
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: u32, exe: &str, memory: u64) -> Proc {
        Proc { pid, parent, born: pid as u64, exe: exe.into(), memory, cpu: memory as f32 / 1000.0, ..Default::default() }
    }
    fn shown(v: &[Group]) -> Vec<String> {
        v.iter().map(|g| format!("{} {}", file(&g.exe), g.all.len())).collect()
    }

    #[test]
    fn helpers_belong_to_their_program() {
        let v = group(vec![
            p(10, 1, r"C:\Windows\explorer.exe", 5),
            p(20, 10, r"C:\Program Files (x86)\Steam\steam.exe", 100),
            p(21, 20, r"C:\Program Files (x86)\Steam\bin\cef\steamwebhelper.exe", 300),
            p(22, 21, r"c:\program files (x86)\steam\bin\cef\steamwebhelper.exe", 200),
            p(30, 10, r"C:\Program Files\Chat\chat.exe", 10),
            p(31, 30, r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe", 90),
            p(40, 10, r"C:\Windows\System32\notepad.exe", 7),
        ]);
        assert_eq!(shown(&v), ["explorer.exe 1", "steam.exe 3", "chat.exe 2", "notepad.exe 1"]);
        assert_eq!((v[1].memory, v[1].all[0].pid), (600, 21));
        assert!((v[1].cpu - 0.6).abs() < 1e-6);
    }
    #[test]
    fn what_a_program_starts_is_not_a_part_of_it() {
        // A game from the launcher and a program from the console stand by themselves.
        let v = group(vec![p(1, 0, r"C:\Launcher\launcher.exe", 1), p(2, 1, r"D:\Games\Game\game.exe", 2), p(3, 2, r"C:\Program Files\a.exe", 1), p(5, 3, r"C:\Program Files\Other\b.exe", 1)]);
        assert_eq!(shown(&v), ["launcher.exe 1", "game.exe 1", "a.exe 1", "b.exe 1"]);
        // Two windows of the same program started on their own are still one line.
        let v = group(vec![p(10, 1, r"C:\Apps\Edit\edit.exe", 1), p(11, 1, r"C:\Apps\Edit\EDIT.exe", 1)]);
        assert_eq!(shown(&v), ["edit.exe 2"]);
    }
    #[test]
    fn a_game_is_not_its_launcher() {
        let v = group(vec![
            p(20, 1, r"C:\Program Files (x86)\Steam\steam.exe", 1),
            p(21, 20, r"C:\Program Files (x86)\Steam\bin\steamwebhelper.exe", 1),
            p(22, 20, r"C:\Program Files (x86)\Steam\steamapps\common\Game\game.exe", 9),
            p(23, 22, r"C:\Program Files (x86)\Steam\steamapps\common\Game\crash.exe", 1),
            p(30, 1, r"D:\Ubisoft\launcher.exe", 1),
            p(31, 30, r"D:\Ubisoft\games\Other\other.exe", 1),
        ]);
        assert_eq!(shown(&v), ["steam.exe 2", "game.exe 2", "launcher.exe 1", "other.exe 1"]);
    }
    #[test]
    fn a_number_used_again_is_no_parent() {
        // Process 9 is younger than its "child": the real parent is gone.
        let mut old = p(5, 9, r"C:\Apps\Mail\helper.exe", 1);
        old.born = 1;
        let v = group(vec![old, p(9, 1, r"C:\Apps\Mail\mail.exe", 1)]);
        assert_eq!(shown(&v), ["helper.exe 1", "mail.exe 1"]);
        // Two that name each other do not go round forever.
        let (mut a, mut b) = (p(7, 8, r"C:\Apps\X\x.exe", 1), p(8, 7, r"C:\Apps\X\x.exe", 1));
        (a.born, b.born) = (1, 1);
        assert_eq!(shown(&group(vec![a, b])), ["x.exe 2"]);
    }
    #[test]
    fn windows_keeps_what_it_needs() {
        let w = r"C:\Windows";
        for n in ["csrss.exe", "winlogon.exe", "svchost.exe", "DWM.exe"] {
            assert!(needed(n, 700, None, w), "{n}");
            assert!(needed(n, 700, Some(&format!(r"C:\Windows\System32\{n}")), w), "{n}");
        }
        assert!(needed("System", 4, None, w) && needed("Registry", 120, None, w) && needed("Memory Compression", 3000, None, w));
        assert!(!needed("notepad.exe", 700, Some(r"C:\Windows\System32\notepad.exe"), w));
        assert!(!needed("anticheat.exe", 700, None, w));
        // Something that only calls itself that.
        assert!(!needed("svchost.exe", 700, Some(r"C:\Users\ada\AppData\Local\Temp\svchost.exe"), w));
        assert!(!needed("svchost.exe", 700, Some(r"C:\WindowsFake\svchost.exe"), w));
        assert!(needed("MsMpEng.exe", 700, Some(r"C:\ProgramData\Microsoft\Windows Defender\Platform\4.18\MsMpEng.exe"), w));
        assert!(!needed("MsMpEng.exe", 700, Some(r"C:\Users\ada\Downloads\MsMpEng.exe"), w));
        let mut part = p(1, 0, r"C:\Windows\System32\svchost.exe", 1);
        part.needed = true;
        assert!(group(vec![part])[0].needed());
    }
    #[test]
    fn the_list_holds_still_under_the_pointer() {
        let mut v = group(vec![p(1, 0, r"C:\a\a.exe", 10), p(2, 0, r"C:\b\b.exe", 30), p(3, 0, r"C:\c\c.exe", 20)]);
        let name = |e: &str| file(e).to_string();
        let order = |v: &[Group]| v.iter().map(|g| file(&g.exe)[..1].to_string()).collect::<String>();
        arrange(&mut v, By::Memory, false, None, name);
        assert_eq!(order(&v), "bca");
        arrange(&mut v, By::Memory, true, None, name);
        assert_eq!(order(&v), "acb");
        arrange(&mut v, By::Name, false, None, name);
        assert_eq!(order(&v), "abc");
        // `b` has just started and is the largest.
        let seen: Vec<String> = [r"C:\c\c.exe", r"C:\gone.exe", r"C:\a\a.exe"].map(String::from).into();
        let mut held = |at| {
            arrange(&mut v, By::Memory, false, Some(Still { order: &seen, at }), name);
            order(&v)
        };
        assert_eq!(held(None), "bca");
        assert_eq!(held(Some(r"C:\c\c.exe")), "cba", "not above the line somebody points at");
        assert_eq!(held(Some(r"C:\a\a.exe")), "cab");
    }
    #[test]
    fn found_by_name_file_and_number() {
        let g = &group(vec![p(4312, 0, r"C:\Apps\Code\code.exe", 1)])[0];
        for q in ["", "studio", "CODE.e", " 4312 "] {
            assert!(meant(g, "Visual Studio Code", q), "{q}");
        }
        for q in ["431", "apps", "mail"] {
            assert!(!meant(g, "Visual Studio Code", q), "{q}");
        }
    }
    #[test]
    fn a_script_is_not_called_like_what_runs_it() {
        assert!(runs_others(r"C:\Python312\pythonw.exe") && runs_others(r"C:\Windows\System32\CMD.EXE"));
        assert!(!runs_others(r"C:\Apps\Python Editor\editor.exe") && !runs_others(r"C:\Apps\pythonic.exe") && !runs_others("System"));
    }
    #[test]
    fn the_notes_of_task_manager() {
        assert!(allowed(None) && allowed(Some(&[])) && allowed(Some(&[2, 0])) && allowed(Some(&[6])));
        assert!(!allowed(Some(&[3, 0])) && !allowed(Some(&[7])));
        assert_eq!(verdict(true, 77), [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(verdict(false, 0x0102), [3, 0, 0, 0, 2, 1, 0, 0, 0, 0, 0, 0]);
        assert!(allowed(Some(&verdict(true, 1))) && !allowed(Some(&verdict(false, 1))));
    }
}
