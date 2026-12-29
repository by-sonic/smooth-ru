//! Archives, as those see them who have the work done. Reading and making them is the business of `smooth-archiver`, a program of its own:
//! files come from anywhere, and one that trips somebody up must not take the bar with it.
pub mod names;
mod tool;
pub mod wire;

pub use tool::Tool;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

/// One file or folder in an archive.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// With `/` between the folders, as it is written down there. Only the archiver turns it into a place on this computer.
    pub path: String,
    pub size: u64,
    /// Seconds since 1970, in UTC.
    pub time: Option<i64>,
    pub folder: bool,
    /// Needs a password.
    pub locked: bool,
    /// Points somewhere else instead of having anything in it. Such ones are left out.
    pub link: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Zip,
    Seven,
    Rar,
    /// A disk of a Mac.
    Image,
    /// By its name in the library of Windows.
    Other(String),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Contents {
    pub kind: Kind,
    pub entries: Vec<Entry>,
}

/// What can go wrong. The words for it are up to whoever shows it.
#[derive(Debug, Serialize, Deserialize)]
pub enum Wrong {
    /// It needs a password, or another one than was given.
    Password {
        given: bool,
    },
    /// Not an archive, or none that is known here.
    Unknown,
    /// Locked in a way nothing here can open.
    Locked,
    /// It is in several parts, and this one is not there.
    Missing(usize),
    Damaged(String),
    /// So many bytes are needed, so many are free.
    NoRoom(u64, u64),
    Stopped,
    Io(#[serde(with = "wire::io")] std::io::Error),
    /// More files than anybody could be shown.
    TooMany,
    /// The archiver is not there or does not start.
    NoTool(String),
}
impl From<std::io::Error> for Wrong {
    fn from(e: std::io::Error) -> Self {
        match e.raw_os_error() {
            // ERROR_HANDLE_DISK_FULL, ERROR_DISK_FULL
            Some(39 | 112) => Wrong::NoRoom(0, 0),
            _ => Wrong::Io(e),
        }
    }
}
impl std::fmt::Display for Wrong {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
pub type Result<T> = std::result::Result<T, Wrong>;

/// How far something is, and the wish to stop it. Shared between those who work and whoever watches.
#[derive(Clone, Debug, Default)]
pub struct Job {
    pub done: Arc<AtomicU64>,
    pub total: Arc<AtomicU64>,
    pub stop: Arc<AtomicBool>,
}
impl Job {
    pub fn part(&self) -> f32 {
        let total = self.total.load(Relaxed);
        if total == 0 {
            0.0
        } else {
            (self.done.load(Relaxed) as f64 / total as f64).min(1.0) as f32
        }
    }
    pub fn add(&self, n: u64) -> Result<()> {
        self.done.fetch_add(n, Relaxed);
        self.go()
    }
    /// An error once somebody wants it to stop.
    pub fn go(&self) -> Result<()> {
        if self.stop.load(Relaxed) {
            Err(Wrong::Stopped)
        } else {
            Ok(())
        }
    }
}

/// What came of getting things out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Unpacked {
    /// The folder or the only file.
    #[serde(with = "wire::place")]
    pub at: PathBuf,
    pub files: u64,
    /// Links and the like, which are left out.
    pub skipped: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    /// Opens everywhere.
    Zip,
    /// The smallest.
    Seven,
}
impl Format {
    pub fn ending(self) -> &'static str {
        match self {
            Format::Zip => "zip",
            Format::Seven => "7z",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effort {
    Fast,
    Usual,
    Small,
}

/// A name nothing has yet: `a.txt`, `a (2).txt`.
pub fn unused(folder: &Path, name: &str, file: bool) -> PathBuf {
    let (stem, end) = match name.rfind('.').filter(|i| file && *i > 0) {
        Some(i) => name.split_at(i),
        None => (name, ""),
    };
    (1..).map(|n| folder.join(if n == 1 { name.to_string() } else { format!("{stem} ({n}){end}") })).find(|p| p.symlink_metadata().is_err()).unwrap()
}
/// The hidden folder next to where everything will be in the end. What is not finished is in there, and only there. `process` is the
/// archiver, so that its folders can be found when it is gone.
pub fn room(to: &Path, process: u32, turn: u32) -> PathBuf {
    to.join(format!("{}{turn}", room_of(process)))
}
fn room_of(process: u32) -> String {
    format!("~smooth-{process}-")
}
/// A new archive until it is whole.
pub fn part(to: &Path, format: Format) -> PathBuf {
    to.with_extension(format!("{}.part", format.ending()))
}
