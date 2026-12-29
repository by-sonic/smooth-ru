//! What the shell and the archiver say to each other: one line of JSON for each thing. The shell asks one thing and then only listens;
//! when it closes its end, the archiver is to stop. A password goes this way too, because everybody can read the command line of others.
use crate::{Effort, Entry, Format, Kind, Unpacked, Wrong};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;

/// Names of files are not always text, hence `OsString`.
#[derive(Debug, Serialize, Deserialize)]
pub enum Ask {
    Look { at: OsString, password: Option<String> },
    Unpack { at: OsString, password: Option<String>, wanted: Option<Vec<usize>>, to: OsString },
    Pack { what: Vec<OsString>, to: OsString, format: Format, effort: Effort, password: Option<String> },
}
#[derive(Debug, Serialize, Deserialize)]
pub enum Tell {
    /// So much is done, out of so much.
    Step(u64, u64),
    /// Some of what is in it. There can be a million of them, too many for one line.
    Entries(Vec<Entry>),
    // One of these comes last.
    Looked(Kind),
    Unpacked(Unpacked),
    Packed,
    Wrong(Wrong),
}
/// How many entries there are in one line.
pub const SOME: usize = 1000;
/// What the archiver ends with when it did not understand.
pub const WHAT: i32 = 2;

pub mod place {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};
    pub fn serialize<S: Serializer>(p: &Path, s: S) -> Result<S::Ok, S::Error> {
        p.as_os_str().serialize(s)
    }
    pub fn deserialize<'a, D: Deserializer<'a>>(d: D) -> Result<PathBuf, D::Error> {
        OsString::deserialize(d).map(PathBuf::from)
    }
}
/// An error of Windows is its number, which has words in the language of whoever reads it.
pub mod io {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::io::Error;
    pub fn serialize<S: Serializer>(e: &Error, s: S) -> Result<S::Ok, S::Error> {
        (e.raw_os_error(), e.to_string()).serialize(s)
    }
    pub fn deserialize<'a, D: Deserializer<'a>>(d: D) -> Result<Error, D::Error> {
        let (code, text) = <(Option<i32>, String)>::deserialize(d)?;
        Ok(code.map_or_else(|| Error::other(text), Error::from_raw_os_error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::ffi::OsStringExt;
    fn there_and_back(t: Tell) -> Tell {
        let s = serde_json::to_string(&t).unwrap();
        assert!(!s.contains('\n'), "one line: {s}");
        serde_json::from_str(&s).unwrap()
    }
    #[test]
    fn everything_arrives_as_it_was() {
        // Half of a letter: Windows takes it as a name, and it is no text.
        let odd = OsString::from_wide(&[0x43, 0x3a, 0x5c, 0xd83d, 0x2e, 0x7a]);
        let ask = serde_json::to_string(&Ask::Look { at: odd.clone(), password: Some("та\nйна".into()) }).unwrap();
        assert!(!ask.contains('\n'));
        assert!(matches!(serde_json::from_str(&ask).unwrap(), Ask::Look { at, password } if at == odd && password.as_deref() == Some("та\nйна")));
        let u = Unpacked { at: odd.into(), files: 3, skipped: 1 };
        assert!(matches!(there_and_back(Tell::Unpacked(u.clone())), Tell::Unpacked(v) if v == u));
        assert!(matches!(there_and_back(Tell::Looked(Kind::Other("TAR".into()))), Tell::Looked(Kind::Other(k)) if k == "TAR"));
        assert!(matches!(there_and_back(Tell::Wrong(Wrong::NoRoom(7, 5))), Tell::Wrong(Wrong::NoRoom(7, 5))));
    }
    #[test]
    fn an_error_of_windows_keeps_its_number() {
        let e = |e: std::io::Error| match there_and_back(Tell::Wrong(Wrong::Io(e))) {
            Tell::Wrong(Wrong::Io(e)) => e,
            t => panic!("{t:?}"),
        };
        assert_eq!(e(std::io::Error::from_raw_os_error(5)).kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(e(std::io::Error::other("the lid is on")).to_string(), "the lid is on");
    }
}
