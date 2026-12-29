//! When a download is complete. Browsers write to a file with an ending of their own and give it its name at the end.
use std::time::{Duration, Instant};

const UNFINISHED: [&str; 7] = [".crdownload", ".part", ".partial", ".opdownload", ".download", ".!ut", ".!qb"];

fn unfinished(name: &str) -> bool {
    let name = name.to_lowercase();
    UNFINISHED.iter().any(|e| name.ends_with(e)) || name.ends_with(".tmp")
}
/// Whether opening the file starts something, which nobody should do by a click on what has just come up in the pill.
pub fn starts_something(name: &str) -> bool {
    // Also what is carried out by another program, and disks, which show up as a drive.
    const PROGRAMS: &str = "exe com scr pif cpl msc msi msp msix msixbundle appx appxbundle appinstaller application appref-ms \
        bat cmd ps1 psm1 vbs vbe js jse wsf wsh ws wsc sct hta chm jar jnlp py pyw ahk xll reg inf diagcab \
        lnk url rdp website library-ms search-ms settingcontent-ms iso img vhd vhdx";
    name.rsplit_once('.').is_some_and(|(_, end)| PROGRAMS.split_whitespace().any(|p| p == end.trim_end().to_lowercase()))
}
/// Whether a file that was called `from` and is now called `to` has just been downloaded. `replaced`: there was one of that
/// name until a moment ago.
pub fn complete(from: &str, to: &str, replaced: bool) -> bool {
    // Many programs save like this too. Then it is no news that there is a file.
    let saved = from.to_lowercase().strip_suffix(".tmp").is_some_and(|n| replaced || a_document(n));
    unfinished(from) && !unfinished(to) && !saved
}
/// How Word, PowerPoint and LibreOffice call a document while they write it: `~WRD0001`, `ppt8a2c`, `lu4312x9k`.
fn a_document(name: &str) -> bool {
    let number = |n: &str| (1..=5).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_hexdigit());
    name.starts_with('~') || name.strip_prefix("ppt").is_some_and(number) || name.strip_prefix("lu").is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()))
}

/// So long a name that is gone counts as the one from before.
const JUST: Duration = Duration::from_secs(10);
/// What happens to the names in the folder, one after the other.
#[derive(Default)]
pub struct Names {
    from: String,
    gone: Vec<(String, Instant)>,
}
impl Names {
    /// This one is not there any more.
    pub fn left(&mut self, name: &str, now: Instant) {
        self.gone.retain(|g| now - g.1 < JUST && g.0 != name);
        self.gone.push((name.into(), now));
    }
    /// It is about to be called otherwise.
    pub fn renamed_from(&mut self, name: String, now: Instant) {
        self.left(&name, now);
        self.from = name;
    }
    /// That is its new name. Whether it was downloaded.
    pub fn renamed_to(&mut self, name: &str, now: Instant) -> bool {
        let replaced = self.gone.iter().any(|g| now - g.1 < JUST && g.0.eq_ignore_ascii_case(name));
        complete(&std::mem::take(&mut self.from), name, replaced)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn programs_are_not_opened_by_a_click() {
        assert!(["setup.exe", "photo.jpg.SCR", "tool.PS1", "game.url", "disk.iso"].iter().all(|n| starts_something(n)));
        assert!(["report.pdf", "exe", "notes.exe.txt", "archive.zip"].iter().all(|n| !starts_something(n)));
    }
    #[test]
    fn complete_when_it_gets_its_name() {
        let new = |from, to| complete(from, to, false);
        assert!(new("Unconfirmed 482913.crdownload", "report.pdf"));
        assert!(new("setup.x7Kd.exe.part", "setup.exe"));
        assert!(new("a8f3.tmp", "photo.jpg"));
        assert!(!new("Unconfirmed 482913.crdownload", "report.pdf.crdownload"), "still on its way");
        assert!(!new("report.pdf", "report (old).pdf"), "somebody tidies up");
        assert!(!new("~WRL0001.tmp", "~WRL0002.tmp"));
    }
    #[test]
    fn a_document_that_is_saved_is_no_download() {
        // Word, PowerPoint and LibreOffice, the first time.
        for (from, to) in [("~WRD0001.tmp", "letter.docx"), ("ppt8A2C.tmp", "talk.pptx"), ("PPT12.TMP", "talk.pptx"), ("lu4312x9k.tmp", "table.ods"), ("~DF9A.tmp", "x.pdf")] {
            assert!(!complete(from, to, false), "{from}");
        }
        // Any program that puts the new version in the place of the old one.
        assert!(!complete("notes.md.tmp", "notes.md", true));
        // A browser that was told to replace the file has downloaded it all the same.
        assert!(complete("Unconfirmed 1.crdownload", "report.pdf", true));
        assert!(complete("lunch.tmp", "lunch.zip", false) && complete("pptx-guide.tmp", "guide.zip", false), "only what those programs call them");
    }
    #[test]
    fn a_file_that_was_there_a_moment_ago_was_saved() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut n = Names::default();
        // The old version is put aside, the new one takes its name.
        n.renamed_from("Plan.md".into(), at(0));
        assert!(!n.renamed_to("plan.bak", at(0)));
        n.renamed_from("x1.tmp".into(), at(1));
        assert!(!n.renamed_to("plan.md", at(1)));
        // Or it is simply gone.
        n.left("list.csv", at(2));
        n.renamed_from("x2.tmp".into(), at(2));
        assert!(!n.renamed_to("list.csv", at(2)));
        // Somebody who deletes a file and later downloads it again has a new one.
        n.renamed_from("x3.tmp".into(), at(60));
        assert!(n.renamed_to("list.csv", at(60)));
        n.renamed_from("list.csv.crdownload".into(), at(61));
        assert!(n.renamed_to("list.csv", at(61)));
        assert!(n.gone.len() < 4, "nobody needs the old ones");
    }
}
