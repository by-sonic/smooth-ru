//! APFS, the file system of Macs since 2017. Only what an image needs: the newest state of its first volume, not locked, without snapshots.
use crate::image::{l16, l32, l64, quiet_size, Bytes, Data, Disk, Node};
use crate::{damaged, Entry, Result, Wrong};
use std::collections::{HashMap, HashSet};

const ROOT: u16 = 1;
const LEAF: u16 = 2;
const FIXED: u16 = 4;

struct Container<'a> {
    d: &'a Disk,
    at: u64,
    block: u64,
}
impl Container<'_> {
    fn get(&self, n: u64) -> Result<Vec<u8>> {
        self.d.get(n.checked_mul(self.block).and_then(|p| p.checked_add(self.at)).map_or_else(|| damaged("the disk cannot be read"), Ok)?, self.block)
    }
    /// All records of a tree. `place` says where a further part of it is.
    fn walk(&self, n: u64, place: &dyn Fn(u64) -> Option<u64>, seen: &mut HashSet<u64>, fixed: (usize, usize), each: &mut dyn FnMut(&[u8], &[u8])) -> Result<()> {
        if !seen.insert(n) {
            return damaged("a list of the disk goes round in a circle");
        }
        let b = self.get(n)?;
        let (flags, count) = (l16(&b, 32), l32(&b, 36) as usize);
        let (toc, len) = (56 + l16(&b, 40) as usize, l16(&b, 42) as usize);
        let (keys, end) = (toc + len, b.len() - if flags & ROOT != 0 { 40 } else { 0 });
        for i in 0..count.min(b.len() / 4) {
            let part = |from: Option<usize>, n: usize| from.and_then(|f| b.get(f..f.checked_add(n)?));
            let leaf = flags & LEAF != 0;
            let (k, v) = if flags & FIXED != 0 {
                let (k, v) = (l16(&b, toc + i * 4) as usize, l16(&b, toc + i * 4 + 2) as usize);
                (part(Some(keys + k), fixed.0), part(end.checked_sub(v), if leaf { fixed.1 } else { 8 }))
            } else {
                let e = toc + i * 8;
                (part(Some(keys + l16(&b, e) as usize), l16(&b, e + 2) as usize), part(end.checked_sub(l16(&b, e + 4) as usize), l16(&b, e + 6) as usize))
            };
            let (Some(k), Some(v)) = (k, v) else {
                // Some have a key and nothing else.
                continue;
            };
            if leaf {
                each(k, v);
            } else {
                let Some(next) = place(l64(v, 0)) else { return damaged("a list of the disk cannot be read") };
                self.walk(next, place, seen, fixed, each)?;
            }
        }
        Ok(())
    }
    /// Where things are that keep their number when they are written anew.
    fn map(&self, n: u64, now: u64) -> Result<HashMap<u64, u64>> {
        let tree = l64(&self.get(n)?, 48);
        let mut all: HashMap<u64, (u64, u64)> = HashMap::new();
        self.walk(tree, &Some, &mut HashSet::new(), (16, 16), &mut |k, v| {
            let (id, when) = (l64(k, 0), l64(k, 8));
            if when <= now && all.get(&id).is_none_or(|o| o.0 <= when) {
                all.insert(id, (when, l64(v, 8)));
            }
        })?;
        Ok(all.into_iter().map(|(k, v)| (k, v.1)).collect())
    }
}

#[derive(Default)]
struct Inode {
    private: u64,
    time: i64,
    mode: u16,
    size: u64,
}

pub fn list(d: &Disk, at: u64) -> Result<Vec<Node>> {
    let first = d.get(at, 4096)?;
    let block = l32(&first, 36) as u64;
    if !block.is_power_of_two() || !(4096..=65536).contains(&block) {
        return damaged("the disk cannot be read");
    }
    let c = Container { d, at, block };
    // The one at the beginning may be old. The newest is among the last that were written.
    let mut top = c.get(0)?;
    let (from, count) = (l64(&top, 112), l32(&top, 104));
    if count < 1 << 16 {
        for i in 0..count as u64 {
            let Ok(b) = c.get(from.saturating_add(i)) else { continue };
            if b[32..].starts_with(b"NXSB") && l64(&b, 16) > l64(&top, 16) && whole(&b) {
                top = b;
            }
        }
    }
    let now = l64(&top, 16);
    let map = c.map(l64(&top, 160), now)?;
    let volumes = (0..l32(&top, 180).min(100) as usize).map(|i| l64(&top, 184 + i * 8)).filter(|v| *v != 0);
    for v in volumes {
        let Some(b) = map.get(&v).and_then(|p| c.get(*p).ok()).filter(|b| b[32..].starts_with(b"APSB")) else { continue };
        if l64(&b, 264) & 1 == 0 {
            return Err(Wrong::Locked);
        }
        return volume(&c, &b);
    }
    Err(Wrong::Unknown)
}
/// Whether a block is as it was written.
fn whole(b: &[u8]) -> bool {
    let (mut a, mut s) = (0u64, 0u64);
    for w in b[8..].as_chunks::<4>().0 {
        a = (a + u32::from_le_bytes(*w) as u64) % 0xffff_ffff;
        s = (s + a) % 0xffff_ffff;
    }
    let low = 0xffff_ffff - (a + s) % 0xffff_ffff;
    let high = 0xffff_ffff - (a + low) % 0xffff_ffff;
    l64(b, 0) == high << 32 | low
}

fn volume(c: &Container, b: &[u8]) -> Result<Vec<Node>> {
    let map = c.map(l64(b, 128), l64(b, 16))?;
    // Names have a number in front of them where it does not matter how they are written.
    let hashed = l64(b, 56) & 9 != 0;
    let place = |id: u64| map.get(&id).copied();
    let Some(root) = place(l64(b, 136)) else { return damaged("a list of the disk cannot be read") };
    let mut inodes: HashMap<u64, Inode> = HashMap::new();
    let mut names: HashMap<u64, Vec<(String, u64)>> = HashMap::new();
    let mut runs: HashMap<u64, Vec<(u64, u64, u64)>> = HashMap::new();
    let mut notes: HashMap<u64, Vec<u8>> = HashMap::new();
    // What does not fit next to the name is kept like a file: its number and its size.
    let mut long: HashMap<u64, (u64, u64)> = HashMap::new();
    let mut forks: HashMap<u64, (u64, u64)> = HashMap::new();
    let mut short: HashMap<u64, Vec<u8>> = HashMap::new();
    let text = |b: &[u8]| String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap_or_default()).replace('/', ":");
    c.walk(root, &place, &mut HashSet::new(), (0, 0), &mut |k, v| {
        let head = l64(k, 0);
        let (id, kind) = (head & ((1 << 60) - 1), head >> 60);
        match kind {
            3 => {
                let mut n = Inode { private: l64(v, 8), time: l64(v, 24) as i64 / 1_000_000_000, mode: l16(v, 80), size: 0 };
                // Fields somebody may have added: their list, then what is in them, each on a multiple of eight.
                let count = l16(v, 92) as usize;
                let mut p = 96 + count * 4;
                for i in 0..count {
                    let e = 96 + i * 4;
                    if v.get(e) == Some(&8) {
                        n.size = l64(v, p);
                    }
                    p += (l16(v, e + 2) as usize).next_multiple_of(8);
                }
                inodes.insert(id, n);
            }
            4 => {
                let (name, flags, len) = (text(k.get(10..).unwrap_or_default()), l16(v, 0), l16(v, 2) as usize);
                let Some(b) = v.get(4..4 + len) else { return };
                match name.as_str() {
                    "com.apple.decmpfs" if flags & 2 != 0 => {
                        notes.insert(id, b.to_vec());
                    }
                    "com.apple.decmpfs" => {
                        long.insert(id, (l64(b, 0), l64(b, 8)));
                    }
                    "com.apple.ResourceFork" if flags & 2 != 0 => {
                        short.insert(id, b.to_vec());
                    }
                    "com.apple.ResourceFork" => {
                        forks.insert(id, (l64(b, 0), l64(b, 8)));
                    }
                    _ => {}
                }
            }
            8 => runs.entry(id).or_default().push((l64(k, 8), l64(v, 0) & ((1 << 56) - 1), l64(v, 8))),
            9 => {
                let name = if hashed { k.get(12..) } else { k.get(10..) };
                names.entry(id).or_default().push((text(name.unwrap_or_default()), l64(v, 0)));
            }
            _ => {}
        }
    })?;
    let bytes = |id: u64, size: u64| {
        let mut list = runs.get(&id).cloned().unwrap_or_default();
        list.sort_unstable();
        let (mut out, mut at) = (vec![], 0);
        for (from, len, block) in list {
            if from > at {
                out.push((None, from - at));
            }
            // Block 0 is the disk itself, so it stands for nothing at all.
            out.push(((block != 0).then(|| c.at.saturating_add(block.saturating_mul(c.block))), len));
            at = from.saturating_add(len);
        }
        if at < size {
            out.push((None, size - at));
        }
        Bytes { runs: out, size, ..Default::default() }
    };
    for (id, (stream, size)) in long {
        notes.insert(id, bytes(stream, size).all(c.d)?);
    }
    let (mut out, mut todo, mut seen) = (vec![], vec![(2u64, String::new())], HashSet::new());
    while let Some((folder, path)) = todo.pop() {
        if !seen.insert(folder) {
            return damaged("a folder is in itself");
        }
        for (name, id) in names.get(&folder).into_iter().flatten() {
            let Some(n) = inodes.get(id) else { continue };
            let path = if path.is_empty() { name.clone() } else { format!("{path}/{name}") };
            let kind = n.mode & 0o170000;
            let (is_folder, link) = (kind == 0o040000, kind != 0o040000 && kind != 0o100000);
            if is_folder {
                todo.push((*id, path.clone()));
            }
            let note = notes.get(id).filter(|_| n.size == 0).and_then(|b| Some((b, quiet_size(b)?)));
            let (data, size) = match note {
                _ if is_folder || link => (Data::Plain(Bytes::default()), 0),
                Some((note, size)) => {
                    let fork = match forks.get(id) {
                        Some((stream, size)) => bytes(*stream, *size),
                        None => Bytes { here: short.get(id).cloned().unwrap_or_default(), ..Default::default() },
                    };
                    (Data::Quiet(note.clone(), fork), size)
                }
                None => (Data::Plain(bytes(n.private, n.size)), n.size),
            };
            out.push(Node { entry: Entry { path, size, time: Some(n.time).filter(|t| *t > 0), folder: is_folder, locked: false, link }, data });
        }
    }
    Ok(out)
}
