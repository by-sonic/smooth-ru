//! Archives from the command line, through the archiver `SMOOTH_ARCHIVER` leads to. `cargo run -p smooth-pack --example arc -- l a.zip`,
//! `x a.zip folder [password]`, `c a.7z file… [-pPASSWORD] [-fast|-small]`
use smooth_pack::*;
use std::path::{Path, PathBuf};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let t = std::time::Instant::now();
    let job = Job::default();
    let tool = Tool(std::env::var_os("SMOOTH_ARCHIVER").map_or(r"target\release\smooth-archiver.exe".into(), PathBuf::from));
    let said = match a[0].as_str() {
        "l" => tool.look(Path::new(&a[1]), a.get(2).map(|s| s.as_str()), &job).map(|c| {
            for e in &c.entries {
                println!("{:>12} {}{}{} {}", e.size, if e.folder { "d" } else { "-" }, if e.locked { "*" } else { "-" }, if e.link { "l" } else { "-" }, e.path);
            }
            format!("{:?}, {}", c.kind, c.entries.len())
        }),
        "x" => tool.unpack(Path::new(&a[1]), a.get(3).map(|s| s.as_str()), None, Path::new(&a[2]), &job).map(|u| format!("{u:?}")),
        _ => {
            let effort = if a.iter().any(|s| s == "-fast") {
                Effort::Fast
            } else if a.iter().any(|s| s == "-small") {
                Effort::Small
            } else {
                Effort::Usual
            };
            let what: Vec<PathBuf> = a[2..].iter().filter(|s| !s.starts_with('-')).map(PathBuf::from).collect();
            let to = Path::new(&a[1]);
            tool.pack(&what, to, if a[1].ends_with(".7z") { Format::Seven } else { Format::Zip }, effort, a.iter().find_map(|s| s.strip_prefix("-p")), &job)
                .map(|_| to.metadata().unwrap().len().to_string())
        }
    };
    println!("{} ({:.0?}, {:.0}%)", said.unwrap_or_else(|e| format!("!! {e}")), t.elapsed(), job.part() * 100.0);
}
