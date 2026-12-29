//! Disk images of a Mac. There are three layers: the image, in pieces that are packed one by one; on it the partitions; on one of those a
//! file system, which is either of two (`hfs`, `apfs`). Nothing is mounted and nothing is written.
use crate::out::{Out, CHUNK};
use crate::{damaged, library, workers, Contents, Entry, Job, Kind, Result, Wrong};
use std::fs::File;
use std::io::Write;
use std::os::windows::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use zlib_rs::{Inflate, InflateFlush};

const SECTOR: u64 = 512;
/// No list in a file system gets that long. A broken image may say so.
pub const MOST: u64 = 1 << 30;

/// Numbers with the largest digit first, as `hfs` and the image itself have them. What is not there is 0.
pub fn b16(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2).map_or(0, |b| u16::from_be_bytes(b.try_into().unwrap()))
}
pub fn b32(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |b| u32::from_be_bytes(b.try_into().unwrap()))
}
pub fn b64(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 8).map_or(0, |b| u64::from_be_bytes(b.try_into().unwrap()))
}
/// And with the smallest first, as in `apfs`.
pub fn l16(b: &[u8], at: usize) -> u16 {
    b16(b, at).swap_bytes()
}
pub fn l32(b: &[u8], at: usize) -> u32 {
    b32(b, at).swap_bytes()
}
pub fn l64(b: &[u8], at: usize) -> u64 {
    b64(b, at).swap_bytes()
}

/// A part of the image, as it lies in the file.
struct Piece {
    from: u64,
    len: u64,
    kind: u32,
    at: u64,
    packed: u64,
}
type Fresh = Vec<(usize, Arc<Vec<u8>>)>;
pub struct Disk {
    f: File,
    len: u64,
    /// In the order of the disk. None for an image that is not packed at all.
    pieces: Vec<Piece>,
    size: u64,
    /// The pieces unpacked last, the newest at the end: files lie next to each other.
    fresh: Mutex<Fresh>,
}

impl Disk {
    pub fn open(at: &Path) -> Result<Disk> {
        let f = File::open(at)?;
        let len = f.metadata()?.len();
        let mut d = Disk { f, len, pieces: vec![], size: len, fresh: Default::default() };
        if len < 1024 {
            return Err(Wrong::Unknown);
        }
        let end = d.file(len - SECTOR, SECTOR)?;
        if d.file(0, 8)? == *b"encrcdsa" || end.ends_with(b"cdsaencr") {
            return Err(Wrong::Locked);
        }
        if end.starts_with(b"koly") {
            let (base, list, n) = (b64(&end, 24), b64(&end, 216), b64(&end, 224));
            let list = String::from_utf8_lossy(&d.file(list, n)?).into_owned();
            for part in list.split("<data>").skip(1).filter_map(|p| p.split("</data>").next()).map(base64).filter(|p| p.starts_with(b"mish")) {
                let (first, moved) = (b64(&part, 8), b64(&part, 24));
                for c in part.get(204..).unwrap_or_default().as_chunks::<40>().0 {
                    let (kind, sector, count) = (b32(c, 0), b64(c, 8), b64(c, 16));
                    // Notes, and the end of the list.
                    if matches!(kind, 0x7fff_fffe | 0xffff_ffff) || count == 0 {
                        continue;
                    }
                    let place = || Some((first.checked_add(sector)?.checked_mul(SECTOR)?, count.checked_mul(SECTOR)?, base.checked_add(moved)?.checked_add(b64(c, 24))?));
                    let Some((from, len, at)) = place() else { return damaged("a piece is out of reach") };
                    // Pieces are small, except where nothing is packed.
                    if !matches!(kind, 0..=2) && len > 1 << 27 {
                        return damaged("a piece is too large");
                    }
                    d.pieces.push(Piece { from, len, kind, at, packed: b64(c, 32) });
                }
            }
            d.pieces.sort_by_key(|p| p.from);
            d.size = d.pieces.iter().filter_map(|p| p.from.checked_add(p.len)).max().unwrap_or(0);
            if d.pieces.is_empty() {
                return Err(Wrong::Unknown);
            }
        }
        Ok(d)
    }
    /// Straight from the file.
    fn file(&self, at: u64, n: u64) -> Result<Vec<u8>> {
        if n > MOST || at.checked_add(n).is_none_or(|end| end > self.len) {
            return damaged("it ends too early");
        }
        let mut b = vec![0; n as usize];
        let mut k = 0;
        while k < b.len() {
            match self.f.seek_read(&mut b[k..], at + k as u64)? {
                0 => return damaged("it ends too early"),
                n => k += n,
            }
        }
        Ok(b)
    }
    fn unpacked(&self, i: usize) -> Result<Arc<Vec<u8>>> {
        let mut g = self.fresh.lock().unwrap();
        if let Some(k) = g.iter().position(|p| p.0 == i) {
            let p = g.remove(k);
            g.push(p.clone());
            return Ok(p.1);
        }
        drop(g);
        let p = &self.pieces[i];
        let b = self.file(p.at, p.packed)?;
        let n = p.len as usize;
        let mut b = match p.kind {
            0x8000_0004 => adc(&b, n),
            0x8000_0005 => inflate(&b, n)?,
            // bzip2 and xz: the library of Windows has them.
            0x8000_0006 | 0x8000_0008 => library::plain(&b, n)?,
            0x8000_0007 => lzfse(&b)?,
            k => return damaged(format!("a piece of the kind {k:x}")),
        };
        if b.len() > n {
            return damaged("a piece is larger than its place");
        }
        b.resize(n, 0);
        let b = Arc::new(b);
        let mut g = self.fresh.lock().unwrap();
        if g.len() >= workers() * 2 {
            g.remove(0);
        }
        g.push((i, b.clone()));
        Ok(b)
    }
    pub fn read(&self, mut at: u64, mut b: &mut [u8]) -> Result<()> {
        if at.checked_add(b.len() as u64).is_none_or(|end| end > self.size) {
            return damaged("it points behind its end");
        }
        if self.pieces.is_empty() {
            b.copy_from_slice(&self.file(at, b.len() as u64)?);
            return Ok(());
        }
        while !b.is_empty() {
            let i = self.pieces.partition_point(|p| p.from <= at).checked_sub(1);
            let p = i.map(|i| &self.pieces[i]).filter(|p| at - p.from < p.len);
            let Some((i, p)) = i.zip(p) else {
                // Between two pieces there is nothing.
                let next = self.pieces.iter().map(|p| p.from).find(|f| *f > at).unwrap_or(self.size);
                let n = (next - at).min(b.len() as u64) as usize;
                b[..n].fill(0);
                (at, b) = (at + n as u64, &mut b[n..]);
                continue;
            };
            let k = at - p.from;
            let n = (p.len - k).min(b.len() as u64) as usize;
            match p.kind {
                0 | 2 => b[..n].fill(0),
                1 => b[..n].copy_from_slice(&self.file(p.at.saturating_add(k), n as u64)?),
                _ => b[..n].copy_from_slice(&self.unpacked(i)?[k as usize..k as usize + n]),
            }
            (at, b) = (at + n as u64, &mut b[n..]);
        }
        Ok(())
    }
    pub fn get(&self, at: u64, n: u64) -> Result<Vec<u8>> {
        if n > MOST || n > self.size {
            return damaged("a list is too long");
        }
        let mut b = vec![0; n as usize];
        self.read(at, &mut b)?;
        Ok(b)
    }

    /// Where a file system is, and which.
    fn volume(&self) -> Result<(u64, bool)> {
        let mut places = vec![0];
        let head = self.get(0, 1024.min(self.size))?;
        if head[512..].starts_with(b"EFI PART") {
            let (list, count, size) = (l64(&head, 512 + 72), l32(&head, 512 + 80).min(256) as u64, l32(&head, 512 + 84).clamp(128, 4096) as u64);
            let b = self.get(list.saturating_mul(SECTOR), count * size)?;
            places.extend(b.chunks(size as usize).map(|e| l64(e, 32).saturating_mul(SECTOR)).filter(|p| *p > 0));
        } else if head[512..].starts_with(b"PM") {
            // The map of older Macs. Its blocks need not be sectors.
            let block = if head.starts_with(b"ER") { b16(&head, 2).max(512) as u64 } else { SECTOR };
            for i in 1..=b32(&head, 516).min(64) as u64 {
                let e = self.get(i * block, 512)?;
                places.push(b32(&e, 8) as u64 * block);
            }
        }
        for p in places {
            let Ok(b) = self.get(p, 1536) else { continue };
            if b[1024..].starts_with(b"H+") || b[1024..].starts_with(b"HX") {
                return Ok((p, false));
            }
            if b[32..].starts_with(b"NXSB") {
                return Ok((p, true));
            }
        }
        Err(Wrong::Unknown)
    }
}

pub fn inflate(b: &[u8], most: usize) -> Result<Vec<u8>> {
    let mut out = vec![0; most];
    let mut i = Inflate::new(true, 15);
    match i.decompress(b, &mut out, InflateFlush::Finish) {
        Ok(_) => {
            out.truncate(i.total_out() as usize);
            Ok(out)
        }
        Err(_) => damaged("a piece cannot be unpacked"),
    }
}
pub fn lzfse(b: &[u8]) -> Result<Vec<u8>> {
    let mut out = vec![];
    lzfse_rust::decode_bytes(b, &mut out).map_err(|_| Wrong::Damaged("a piece cannot be unpacked".into()))?;
    Ok(out)
}
/// The oldest way: bytes as they are, or a look back.
fn adc(b: &[u8], most: usize) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(most);
    let mut i = 0;
    while let Some(&c) = b.get(i).filter(|_| out.len() < most) {
        let at = |k: usize| b.get(i + k).copied().unwrap_or(0) as usize;
        let (n, back) = match c {
            0x80.. => {
                let n = (c & 0x7f) as usize + 1;
                out.extend(b.get(i + 1..(i + 1 + n).min(b.len())).unwrap_or_default());
                i += n + 1;
                continue;
            }
            0x40.. => ((c & 0x3f) as usize + 4, at(1) << 8 | at(2)),
            _ => ((c >> 2) as usize + 3, (c as usize & 3) << 8 | at(1)),
        };
        i += if c >= 0x40 { 3 } else { 2 };
        for _ in 0..n {
            let Some(x) = out.len().checked_sub(back + 1).map(|p| out[p]) else { return out };
            out.push(x);
        }
    }
    out
}
fn base64(s: &str) -> Vec<u8> {
    let (mut out, mut all, mut bits) = (vec![], 0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        (all, bits) = (all << 6 | v as u32, bits + 6);
        if bits >= 8 {
            bits -= 8;
            out.push((all >> bits) as u8);
            all &= (1 << bits) - 1;
        }
    }
    out
}

/// Where the bytes of a file are.
#[derive(Clone, Debug, Default)]
pub struct Bytes {
    /// Place on the disk and length, in order. Without a place there is nothing but zeros.
    pub runs: Vec<(Option<u64>, u64)>,
    pub size: u64,
    /// Or so few that they stand in the list itself.
    pub here: Vec<u8>,
}
impl Bytes {
    pub fn each(&self, d: &Disk, mut f: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
        if !self.here.is_empty() {
            return f(&self.here);
        }
        let (mut left, mut b) = (self.size, vec![0; CHUNK]);
        for &(at, len) in &self.runs {
            let (mut k, len) = (0, len.min(left));
            while k < len {
                let n = (len - k).min(CHUNK as u64) as usize;
                match at {
                    Some(at) => d.read(at.saturating_add(k), &mut b[..n])?,
                    None => b[..n].fill(0),
                }
                f(&b[..n])?;
                k += n as u64;
            }
            left -= len;
        }
        if left > 0 {
            return damaged("a part of a file is missing");
        }
        Ok(())
    }
    pub fn all(&self, d: &Disk) -> Result<Vec<u8>> {
        if self.size > MOST {
            return damaged("a list is too long");
        }
        let mut v = vec![];
        self.each(d, |b| {
            v.extend(b);
            Ok(())
        })?;
        Ok(v)
    }
}
#[derive(Clone, Debug)]
pub enum Data {
    Plain(Bytes),
    /// Packed by macOS itself, without anybody noticing: what the note says and, for larger ones, the fork everything else is in.
    Quiet(Vec<u8>, Bytes),
}
#[derive(Clone, Debug)]
pub struct Node {
    pub entry: Entry,
    pub data: Data,
}

/// The size a quietly packed file really has.
pub fn quiet_size(note: &[u8]) -> Option<u64> {
    note.starts_with(b"fpmc").then(|| l64(note, 8))
}
fn quiet(d: &Disk, note: &[u8], fork: &Bytes, mut put: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    const BLOCK: usize = 65536;
    let (kind, size, here) = (l32(note, 4), l64(note, 8), note.get(16..).unwrap_or_default());
    let one = |b: &[u8], most: usize| -> Result<Vec<u8>> {
        // A first byte none of them could begin with says that it is not packed.
        let raw = match kind {
            3 | 4 => b.first().is_some_and(|c| c & 15 == 15),
            7 | 8 => b.first() == Some(&6),
            _ => b.first() == Some(&0xff),
        };
        match kind {
            _ if raw => Ok(b[1..].to_vec()),
            3 | 4 => inflate(b, most),
            7 | 8 => {
                let mut w = b"bvxn".to_vec();
                w.extend((most as u32).to_le_bytes());
                w.extend((b.len() as u32).to_le_bytes());
                w.extend(b);
                w.extend(b"bvx$");
                lzfse(&w)
            }
            _ => lzfse(b),
        }
    };
    match kind {
        1 | 9 => put(here.get(..size as usize).unwrap_or(here)),
        3 | 7 | 11 => put(&one(here, size.min(MOST) as usize)?),
        4 | 8 | 12 => {
            let f = fork.all(d)?;
            let blocks: Vec<(usize, usize)> = if kind == 4 {
                // A resource: how long it is, how many blocks, then where each of them is.
                let at = b32(&f, 0) as usize + 4;
                (0..l32(&f, at) as usize).take(f.len() / 8).map(|i| (at + l32(&f, at + 4 + i * 8) as usize, l32(&f, at + 8 + i * 8) as usize)).collect()
            } else {
                let n = (l32(&f, 0) as usize / 4).min(f.len() / 4);
                (1..n).map(|i| (l32(&f, i * 4 - 4) as usize, (l32(&f, i * 4) as usize).saturating_sub(l32(&f, i * 4 - 4) as usize))).collect()
            };
            let mut left = size;
            for (at, n) in blocks {
                let Some(b) = f.get(at..at.saturating_add(n)) else { return damaged("a part of a file is missing") };
                let u = one(b, left.min(BLOCK as u64) as usize)?;
                left = left.saturating_sub(u.len() as u64);
                put(&u)?;
            }
            Ok(())
        }
        k => damaged(format!("a file packed in the way {k}")),
    }
}

fn nodes(d: &Disk) -> Result<Vec<Node>> {
    let (at, newer) = d.volume()?;
    let mut v = if newer { crate::apfs::list(d, at)? } else { crate::hfs::list(d, at)? };
    v.retain(|n| !own(&n.entry.path));
    for n in &mut v {
        n.entry.path = crate::names::tidy(&n.entry.path);
    }
    Ok(v)
}
/// What macOS keeps on a disk for itself, and the picture behind the icons.
fn own(path: &str) -> bool {
    let first = path.split('/').next().unwrap_or_default();
    first.starts_with('\0')
        || matches!(first, ".fseventsd" | ".Trashes" | ".Spotlight-V100" | ".DocumentRevisions-V100" | ".TemporaryItems" | ".HFS+ Private Directory Data\r" | ".journal" | ".journal_info_block")
}
pub fn is_one(at: &Path) -> bool {
    match Disk::open(at) {
        Ok(d) => !d.pieces.is_empty() || d.volume().is_ok(),
        Err(e) => matches!(e, Wrong::Locked),
    }
}
pub fn look(at: &Path) -> Result<Contents> {
    let d = Disk::open(at)?;
    Ok(Contents { kind: Kind::Image, entries: nodes(&d)?.into_iter().map(|n| n.entry).collect() })
}
pub fn unpack(at: &Path, wanted: &[bool], out: &Arc<Out>, job: &Job) -> Result<()> {
    let d = Disk::open(at)?;
    let all = nodes(&d)?;
    // In the order of the disk, so that no piece has to be unpacked twice.
    let mut mine: Vec<&Node> = all.iter().zip(wanted).filter(|w| *w.1).map(|w| w.0).collect();
    mine.sort_by_key(|n| match &n.data {
        Data::Plain(b) | Data::Quiet(_, b) => b.runs.first().and_then(|r| r.0),
    });
    job.total.store(mine.iter().map(|n| n.entry.size).sum(), Relaxed);
    let (next, wrong, over) = (AtomicUsize::new(0), Mutex::new(None), AtomicBool::new(false));
    std::thread::scope(|s| {
        for _ in 0..workers().min(mine.len()) {
            s.spawn(|| {
                while !over.load(Relaxed) {
                    let Some(n) = mine.get(next.fetch_add(1, Relaxed)) else { return };
                    if let Err(e) = one(&d, n, out, job) {
                        wrong.lock().unwrap().get_or_insert(e);
                        over.store(true, Relaxed);
                    }
                }
            });
        }
    });
    wrong.into_inner().unwrap().map_or(Ok(()), Err)
}
fn one(d: &Disk, n: &Node, out: &Out, job: &Job) -> Result<()> {
    job.go()?;
    if n.entry.folder {
        return out.folder(&n.entry.path);
    }
    if n.entry.link {
        out.skipped.fetch_add(1, Relaxed);
        return Ok(());
    }
    let Some(mut o) = out.file(&n.entry.path)? else { return Ok(()) };
    let mut written = 0;
    let put = |b: &[u8]| {
        written += b.len() as u64;
        o.file.write_all(b)?;
        job.add(b.len() as u64)
    };
    match &n.data {
        Data::Plain(b) => b.each(d, put)?,
        Data::Quiet(note, fork) => quiet(d, note, fork, put)?,
    }
    if written != n.entry.size {
        return damaged(n.entry.path.clone());
    }
    out.close(o, n.entry.time)
}
