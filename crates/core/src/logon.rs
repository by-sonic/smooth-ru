//! What the Task Scheduler of Windows is told, so that something starts the moment somebody signs in.
//!
//! Explorer starts the programs under `Run` one after the other, and only once it has nothing else to do: that is four to ten
//! seconds after signing in, and has been half a minute. A task starts before Explorer itself.

/// Text as it may stand in XML.
fn plain(s: &str) -> String {
    s.chars().filter(|c| *c >= ' ').fold(String::new(), |mut out, c| {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            c => out.push(c),
        }
        out
    })
}

/// The task: this program, whenever this user signs in, with no more rights than they have. `sid` is what Windows calls the user.
pub fn task(sid: &str, about: &str, exe: &str, args: &str) -> String {
    let [sid, about, exe, args] = [sid, about, exe, args].map(plain);
    // Left alone, a task runs below normal: with less of the processor, and slower from the disk. 4 is what a program usually has.
    // It also ends after three days, and on a laptop as soon as the plug is pulled.
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>{about}</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="User"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>Parallel</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>false</AllowHardTerminate>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="User"><Exec><Command>{exe}</Command><Arguments>{args}</Arguments></Exec></Actions>
</Task>
"#
    )
}

/// Whether a task that is there already does the same, whatever Windows has added to it since.
pub fn does(xml: &str, exe: &str, args: &str) -> bool {
    [format!("<Command>{}</Command>", plain(exe)), format!("<Arguments>{}</Arguments>", plain(args)), "<Priority>4</Priority>".into()].iter().all(|x| xml.contains(x))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_path_cannot_become_part_of_the_task() {
        let exe = r#"C:\Users\Tom & "Jerry"\<b>\smooth.exe"#;
        let t = task("S-1-5-21-1", "Smooth", exe, "--startup");
        assert!(t.contains(r"<Command>C:\Users\Tom &amp; &quot;Jerry&quot;\&lt;b&gt;\smooth.exe</Command>"), "{t}");
        assert_eq!(t.matches("S-1-5-21-1").count(), 2, "only for this user, and as this user");
        assert!(!task("S-1", "a\u{0}b\nc", "", "").contains('\u{0}'));
    }
    #[test]
    fn it_runs_like_any_other_program() {
        let t = task("S-1-5-21-1", "", "a.exe", "");
        for says in ["<Priority>4</Priority>", "PT0S", "LeastPrivilege", "<StopIfGoingOnBatteries>false", "<DisallowStartIfOnBatteries>false"] {
            assert!(t.contains(says), "{says}");
        }
    }
    #[test]
    fn the_same_task_is_left_alone() {
        let t = task("S-1", "", r"C:\a & b\smooth.exe", "--startup");
        assert!(does(&t, r"C:\a & b\smooth.exe", "--startup"));
        assert!(!does(&t, r"C:\c\smooth.exe", "--startup") && !does(&t, r"C:\a & b\smooth.exe", ""));
        assert!(!does(&t.replace("<Priority>4", "<Priority>7"), r"C:\a & b\smooth.exe", "--startup"), "it would be slow");
    }
}
