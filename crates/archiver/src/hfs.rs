//! HFS+, the file system of Macs until 2017 and of many images still. Read whole: an image has some thousand files, not millions.
use crate::image::{b16, b32, b64, quiet_size, Bytes, Data, Disk, Node, MOST};
use crate::{damaged, Entry, Result};
use std::collections::HashMap;

/// 1904, where the time of older Macs begins, before 1970.
const EPOCH: i64 = 2_082_844_800;
const DATA: u8 = 0;
const RESOURCE: u8 = 0xff;

/// Where a piece of a file begins and how many blocks it has.
type Run = (u32, u32);
/// Further pieces, and from which block of the file on.
type More = Vec<(u32, Vec<Run>)>;
struct Volume<'a> {
    d: &'a Disk,
    at: u64,
    block: u64,
    /// Further pieces of files in more than eight, by file and fork: from which block on, and where they are.
    more: HashMap<(u32, u8), More>,
}
fn eight(b: &[u8]) -> Vec<Run> {
    (0..8).map(|i| (b32(b, i * 8), b32(b, i * 8 + 4))).take_while(|e| e.1 > 0).collect()
}
impl Volume<'_> {
    fn bytes(&self, fork: &[u8], file: u32, kind: u8) -> Bytes {
        let size = b64(fork, 0);
        let mut runs = eight(fork.get(16..).unwrap_or_default());
        let mut have: u64 = runs.iter().map(|r| r.1 as u64).sum();
        if let Some(more) = self.more.get(&(file, kind)) {
            for (from, e) in more {
                if *from as u64 == have {
                    have += e.iter().map(|r| r.1 as u64).sum::<u64>();
                    runs.extend(e);
                }
            }
        }
        Bytes { runs: runs.into_iter().map(|(at, n)| (Some(self.at + at as u64 * self.block), n as u64 * self.block)).collect(), size, ..Default::default() }
    }
}

/// All records of a tree, in order: where the key begins and where the record.
fn leaves(tree: &[u8], mut each: impl FnMut(&[u8], &[u8])) -> Result<()> {
    let size = b16(tree, 32) as usize;
    if tree.is_empty() {
        return Ok(());
    }
    if !size.is_power_of_two() || size < 512 {
        return damaged("a list of the disk cannot be read");
    }
    let mut n = b32(tree, 24) as usize;
    // Each once: in a broken one they may go round in a circle.
    for _ in 0..=tree.len() / size {
        if n == 0 {
            return Ok(());
        }
        let Some(b) = n.checked_mul(size).and_then(|p| tree.get(p..p + size)) else { return damaged("a list of the disk cannot be read") };
        for i in 0..(b16(b, 10) as usize).min(size / 2 - 8) {
            let (from, to) = (b16(b, size - 2 * (i + 1)) as usize, b16(b, size - 2 * (i + 2)) as usize);
            let Some(r) = b.get(from..to) else { return damaged("a list of the disk cannot be read") };
            let key = 2 + b16(r, 0) as usize;
            let after = key + (key & 1);
            if let (Some(k), Some(v)) = (r.get(..key), r.get(after..)) {
                each(k, v);
            }
        }
        n = b32(b, 0) as usize;
    }
    damaged("a list of the disk goes round in a circle")
}
fn name(b: &[u8], at: usize) -> String {
    let n = b16(b, at) as usize;
    let u: Vec<u16> = (0..n).map(|i| b16(b, at + 2 + i * 2)).collect();
    // What other systems call a colon is a slash here.
    String::from_utf16_lossy(&u).replace('/', ":")
}

struct Item {
    parent: u32,
    name: String,
    id: u32,
    folder: bool,
    time: Option<i64>,
    /// `hlnk`, `slnk`: what kind of link, if any, and the number it has.
    link: u32,
    number: u32,
    data: Bytes,
    resource: Bytes,
}

pub fn list(d: &Disk, at: u64) -> Result<Vec<Node>> {
    let h = d.get(at + 1024, 512)?;
    let block = b32(&h, 40) as u64;
    if !block.is_power_of_two() || !(512..=1 << 20).contains(&block) {
        return damaged("the disk cannot be read");
    }
    let mut v = Volume { d, at, block, more: HashMap::new() };
    let tree = |v: &Volume, from: usize, file: u32| -> Result<Vec<u8>> {
        let b = v.bytes(&h[from..from + 80], file, DATA);
        if b.size > MOST {
            return damaged("a list of the disk is too long");
        }
        b.all(v.d)
    };
    let mut more: HashMap<(u32, u8), More> = HashMap::new();
    leaves(&tree(&v, 192, 3)?, |k, r| more.entry((b32(k, 4), k.get(2).copied().unwrap_or(0))).or_default().push((b32(k, 8), eight(r))))?;
    v.more = more;
    // What macOS has packed without telling has a note about it.
    let mut notes: HashMap<u32, Vec<u8>> = HashMap::new();
    leaves(&tree(&v, 352, 8)?, |k, r| {
        if b32(r, 0) == 0x10 && name(k, 12) == "com.apple.decmpfs" {
            if let Some(b) = r.get(16..16usize.saturating_add(b32(r, 12) as usize)) {
                notes.insert(b32(k, 4), b.to_vec());
            }
        }
    })?;
    let mut items = vec![];
    leaves(&tree(&v, 272, 4)?, |k, r| {
        let kind = b16(r, 0);
        if !matches!(kind, 1 | 2) {
            return;
        }
        let (id, folder) = (b32(r, 8), kind == 1);
        let (what, by) = (b32(r, 48), b32(r, 52));
        let sym = b16(r, 42) & 0o170000 == 0o120000;
        items.push(Item {
            parent: b32(k, 2),
            name: name(k, 6),
            id,
            folder,
            time: Some(b32(r, 16) as i64 - EPOCH).filter(|t| *t > 0),
            link: match () {
                _ if folder => 0,
                _ if sym => 1,
                _ if what == u32::from_be_bytes(*b"hlnk") && by == u32::from_be_bytes(*b"hfs+") => 2,
                // A folder that is in two places: only Time Machine makes them.
                _ if what == u32::from_be_bytes(*b"fdrp") => 1,
                _ => 0,
            },
            number: b32(r, 44),
            data: if folder { Bytes::default() } else { v.bytes(r.get(88..168).unwrap_or_default(), id, DATA) },
            resource: if folder { Bytes::default() } else { v.bytes(r.get(168..248).unwrap_or_default(), id, RESOURCE) },
        });
    })?;
    // The file behind a link with a second name is in a hidden folder.
    let inodes: HashMap<String, usize> = items.iter().enumerate().filter(|(_, i)| i.name.starts_with("iNode")).map(|(n, i)| (i.name.clone(), n)).collect();
    let folders: HashMap<u32, (u32, &str)> = items.iter().filter(|i| i.folder).map(|i| (i.id, (i.parent, i.name.as_str()))).collect();
    let path = |i: &Item| {
        let (mut v, mut up) = (vec![i.name.as_str()], i.parent);
        // 2 is the topmost folder.
        while up != 2 {
            let (next, name) = folders.get(&up)?;
            v.push(name);
            up = *next;
            if v.len() > 200 {
                return None;
            }
        }
        v.reverse();
        Some(v.join("/"))
    };
    let mut out = vec![];
    for i in items.iter().filter(|i| i.id != 2) {
        let Some(path) = path(i) else { continue };
        let real = if i.link == 2 { inodes.get(&format!("iNode{}", i.number)).map(|n| &items[*n]) } else { Some(i) };
        let (data, size) = match real {
            Some(r) => match notes.get(&r.id).and_then(|n| Some((n, quiet_size(n)?))).filter(|_| r.data.size == 0) {
                Some((n, size)) => (Data::Quiet(n.clone(), r.resource.clone()), size),
                None => (Data::Plain(r.data.clone()), r.data.size),
            },
            None => (Data::Plain(Bytes::default()), 0),
        };
        let link = i.link == 1 || real.is_none();
        out.push(Node { entry: Entry { path, size: if link { 0 } else { size }, time: real.unwrap_or(i).time, folder: i.folder, locked: false, link }, data });
    }
    Ok(out)
}
