//! ZIP. Every file in one is packed on its own, so all cores can work at once.
use crate::out::{Open, Out, Source, CHUNK};
use crate::{damaged, names, workers, Contents, Effort, Entry, Job, Kind, Result, Wrong};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime};
use zlib_rs::crc32::{crc32, crc32_combine};
use zlib_rs::{Deflate, DeflateFlush, Inflate, InflateFlush, Status};

const STORED: u16 = 0;
const DEFLATED: u16 = 8;

struct Item {
    entry: Entry,
    method: u16,
    crc: u32,
    packed: u64,
    /// Where its own header is.
    at: u64,
}

fn n16(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 2).map_or(0, |b| u16::from_le_bytes(b.try_into().unwrap()) as u64)
}
fn n32(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()) as u64)
}
fn n64(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()))
}
fn read_at(f: &File, mut at: u64, mut b: &mut [u8]) -> Result<()> {
    while !b.is_empty() {
        match f.seek_read(b, at)? {
            0 => return damaged("it ends too early"),
            n => (at, b) = (at + n as u64, &mut b[n..]),
        }
    }
    Ok(())
}
fn piece(f: &File, at: u64, n: u64) -> Result<Vec<u8>> {
    let len = f.metadata()?.len();
    if at.checked_add(n).is_none_or(|end| end > len) {
        return damaged("it points behind its end");
    }
    let mut b = vec![0; n as usize];
    read_at(f, at, &mut b)?;
    Ok(b)
}

/// The end of the list of files: how many, how long it is, where it is, and how far everything has moved because something stands in front.
struct End {
    count: u64,
    size: u64,
    at: u64,
    moved: u64,
}
fn end(f: &File) -> Result<End> {
    let len = f.metadata()?.len();
    let n = len.min(65557);
    let tail = piece(f, len - n, n)?;
    let Some(i) = (0..tail.len().saturating_sub(21)).rev().find(|&i| tail[i..].starts_with(b"PK\x05\x06") && i + 22 + n16(&tail, i + 20) as usize <= tail.len()) else {
        return damaged("the list of files is missing");
    };
    let here = len - n + i as u64;
    let b = &tail[i..];
    let (mut count, mut size, mut at, mut stop) = (n16(b, 10), n32(b, 12), n32(b, 16), here);
    if count == 0xffff || size == 0xffff_ffff || at == 0xffff_ffff {
        // Too large for the old form: the real numbers stand before it.
        if let Some(l) = here.checked_sub(20).and_then(|p| piece(f, p, 20).ok()).filter(|l| l.starts_with(b"PK\x06\x07")) {
            let mut p = n64(&l, 8);
            let mut b = piece(f, p, 56).unwrap_or_default();
            if !b.starts_with(b"PK\x06\x06") {
                p = here.saturating_sub(76);
                b = piece(f, p, 56)?;
            }
            if b.starts_with(b"PK\x06\x06") {
                (count, size, at, stop) = (n64(&b, 32), n64(&b, 40), n64(&b, 48), p);
            }
        }
    }
    let moved = stop.checked_sub(size).and_then(|s| s.checked_sub(at)).map_or_else(|| damaged("the list of files is somewhere else"), Ok)?;
    Ok(End { count, size, at, moved })
}
pub fn is_one(f: &File) -> bool {
    end(f).is_ok_and(|e| e.count > 0)
}

fn list(f: &File) -> Result<Vec<Item>> {
    let e = end(f)?;
    let b = piece(f, e.at + e.moved, e.size)?;
    // Those that do not say what alphabet they are in.
    let (mut old, mut p) = (vec![], 0);
    while b.get(p..p + 46).is_some_and(|h| h.starts_with(b"PK\x01\x02")) {
        let (h, name) = (&b[p..], n16(&b, p + 28) as usize);
        old.extend(h.get(46..46 + name).filter(|_| n16(h, 8) & 0x800 == 0));
        p += 46 + name + n16(h, 30) as usize + n16(h, 32) as usize;
    }
    let page = names::page(old.into_iter());
    let (mut out, mut p) = (vec![], 0);
    while b.get(p..p + 46).is_some_and(|h| h.starts_with(b"PK\x01\x02")) {
        let h = &b[p..];
        let (made, flags, method) = (n16(h, 4), n16(h, 8), n16(h, 10) as u16);
        let (name, extra, note) = (n16(h, 28) as usize, n16(h, 30) as usize, n16(h, 32) as usize);
        let (Some(raw), Some(mut x)) = (h.get(46..46 + name), h.get(46 + name..46 + name + extra)) else { return damaged("a name is cut off") };
        let (mut size, mut packed, mut at) = (n32(h, 24), n32(h, 20), n32(h, 42));
        let mut time = dos_time(n16(h, 14) as u16, n16(h, 12) as u16);
        let mut text = if flags & 0x800 != 0 { String::from_utf8_lossy(raw).into_owned() } else { names::read(raw, page) };
        while x.len() >= 4 {
            let (id, n) = (n16(x, 0), n16(x, 2) as usize);
            let Some(d) = x.get(4..4 + n) else { break };
            match id {
                1 => {
                    let mut k = 0;
                    for v in [&mut size, &mut packed, &mut at] {
                        if *v == 0xffff_ffff && d.len() >= k + 8 {
                            (*v, k) = (n64(d, k), k + 8);
                        }
                    }
                }
                0x5455 if d.len() >= 5 && d[0] & 1 != 0 => time = Some(n32(d, 1) as u32 as i32 as i64),
                // The name once more in Unicode, if it belongs to this one.
                0x7075 if d.len() > 5 && n32(d, 1) == crc32(0, raw) as u64 => {
                    if let Ok(s) = std::str::from_utf8(&d[5..]) {
                        text = s.into();
                    }
                }
                _ => {}
            }
            x = &x[4 + n..];
        }
        let mode = n32(h, 38) >> 16;
        let folder = text.ends_with(['/', '\\']);
        // Made on Unix, where a file can be a link.
        let link = made >> 8 == 3 && mode & 0o170000 == 0o120000;
        let entry = Entry { path: names::tidy(&text), size, time, folder, locked: flags & 1 != 0, link };
        out.push(Item { entry, method, crc: n32(h, 16) as u32, packed, at: at + e.moved });
        p += 46 + name + extra + note;
    }
    if out.len() as u64 & 0xffff != e.count & 0xffff {
        return damaged("files are missing from the list");
    }
    Ok(out)
}

pub fn look(at: &Path) -> Result<Contents> {
    Ok(Contents { kind: Kind::Zip, entries: list(&File::open(at)?)?.into_iter().map(|i| i.entry).collect() })
}

pub fn unpack(at: &Path, password: Option<&str>, wanted: &[bool], out: &Arc<Out>, job: &Job) -> Result<()> {
    let f = File::open(at)?;
    let all = list(&f)?;
    let mut mine: Vec<&Item> = all.iter().zip(wanted).filter(|w| *w.1).map(|w| w.0).collect();
    if mine.iter().any(|i| i.entry.locked || !matches!(i.method, STORED | DEFLATED)) {
        // Locked, or packed in one of the rarer ways. The library goes through them as they lie in the file.
        let mut v: Vec<(&Item, bool)> = all.iter().zip(wanted.iter().copied()).collect();
        v.sort_by_key(|i| i.0.at);
        return crate::library::unpack(at, password, &v.iter().map(|i| (&i.0.entry, i.1)).collect::<Vec<_>>(), out, job);
    }
    job.total.store(mine.iter().map(|i| i.entry.size).sum(), Relaxed);
    // The large ones first, so that nobody is left alone with one at the end.
    mine.sort_by_key(|i| std::cmp::Reverse(i.entry.size));
    let (next, wrong, over) = (AtomicUsize::new(0), Mutex::new(None), AtomicBool::new(false));
    std::thread::scope(|s| {
        for _ in 0..workers().min(mine.len()) {
            s.spawn(|| {
                let mut room = Room::new();
                while !over.load(Relaxed) {
                    let Some(i) = mine.get(next.fetch_add(1, Relaxed)) else { return };
                    if let Err(e) = one(&f, i, out, job, &mut room) {
                        wrong.lock().unwrap().get_or_insert(e);
                        over.store(true, Relaxed);
                    }
                }
            });
        }
    });
    wrong.into_inner().unwrap().map_or(Ok(()), Err)
}
/// What each of those who work needs, so that it is not made anew for every file.
struct Room {
    from: Vec<u8>,
    to: Vec<u8>,
    inflate: Inflate,
}
impl Room {
    fn new() -> Room {
        Room { from: vec![0; CHUNK], to: vec![0; CHUNK], inflate: Inflate::new(false, 15) }
    }
}
fn one(f: &File, i: &Item, out: &Out, job: &Job, room: &mut Room) -> Result<()> {
    job.go()?;
    if i.entry.folder {
        return out.folder(&i.entry.path);
    }
    if i.entry.link {
        out.skipped.fetch_add(1, Relaxed);
        return Ok(());
    }
    let mut head = [0; 30];
    read_at(f, i.at, &mut head)?;
    if !head.starts_with(b"PK\x03\x04") {
        return damaged(i.entry.path.clone());
    }
    let mut at = i.at + 30 + n16(&head, 26) + n16(&head, 28);
    let Some(mut o) = out.file(&i.entry.path)? else { return Ok(()) };
    let (mut left, mut crc, mut written) = (i.packed, 0, 0u64);
    let mut put = |o: &mut Open, b: &[u8]| -> Result<()> {
        written += b.len() as u64;
        // More than it said it would be: such a one could fill the whole disk.
        if written > i.entry.size {
            return damaged(i.entry.path.clone());
        }
        crc = crc32(crc, b);
        o.file.write_all(b)?;
        job.add(b.len() as u64)
    };
    room.inflate.reset(false);
    // Some say of an empty file that it is packed, and then there is nothing.
    let mut ended = i.method == STORED || i.packed == 0 && i.entry.size == 0;
    while left > 0 {
        let n = left.min(CHUNK as u64) as usize;
        read_at(f, at, &mut room.from[..n])?;
        (at, left) = (at + n as u64, left - n as u64);
        if i.method == STORED {
            put(&mut o, &room.from[..n])?;
            continue;
        }
        let mut used = 0;
        loop {
            let (a, b) = (room.inflate.total_in(), room.inflate.total_out());
            let Ok(s) = room.inflate.decompress(&room.from[used..n], &mut room.to, InflateFlush::NoFlush) else { return damaged(i.entry.path.clone()) };
            used += (room.inflate.total_in() - a) as usize;
            let made = (room.inflate.total_out() - b) as usize;
            put(&mut o, &room.to[..made])?;
            ended = s == Status::StreamEnd;
            if ended || used == n && made < room.to.len() || made == 0 && s == Status::BufError {
                break;
            }
        }
        if ended {
            break;
        }
    }
    if !ended || written != i.entry.size || crc != i.crc {
        return damaged(i.entry.path.clone());
    }
    out.close(o, i.entry.time)
}

/// Local time with two seconds between ticks, as DOS had it.
fn dos_time(date: u16, time: u16) -> Option<i64> {
    let (d, t) = (date as u32, time as u32);
    let l = SYSTEMTIME {
        wYear: (1980 + (d >> 9)) as u16,
        wMonth: (d >> 5 & 15) as u16,
        wDay: (d & 31) as u16,
        wHour: (t >> 11) as u16,
        wMinute: (t >> 5 & 63) as u16,
        wSecond: ((t & 31) * 2) as u16,
        ..Default::default()
    };
    let (mut u, mut f) = (SYSTEMTIME::default(), FILETIME::default());
    unsafe {
        TzSpecificLocalTimeToSystemTime(None, &l, &mut u).ok()?;
        SystemTimeToFileTime(&u, &mut f).ok()?;
    }
    Some(((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as i64 / 10_000_000 - 11_644_473_600)
}
fn to_dos(t: i64) -> (u16, u16) {
    let n = ((t + 11_644_473_600).max(0) as u64).saturating_mul(10_000_000);
    let f = FILETIME { dwLowDateTime: n as u32, dwHighDateTime: (n >> 32) as u32 };
    let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let known = unsafe { FileTimeToSystemTime(&f, &mut u).is_ok() && SystemTimeToTzSpecificLocalTime(None, &u, &mut l).is_ok() };
    if !known || !(1980..2108).contains(&l.wYear) {
        return (0x21, 0);
    }
    ((l.wYear - 1980) << 9 | l.wMonth << 5 | l.wDay, l.wHour << 11 | l.wMinute << 5 | (l.wSecond / 2))
}

// Packing. Large files are cut into pieces, each of which knows the end of the one before, so nothing is lost by it.

const PIECE: u64 = 1 << 20;
const WINDOW: u64 = 32768;

/// Packed already; doing it again only takes time.
fn dense(name: &str) -> bool {
    const THOSE: [&str; 40] = [
        "7z", "aac", "apk", "avi", "avif", "br", "bz2", "cab", "dmg", "docx", "epub", "flac", "gif", "gz", "heic", "jar", "jpeg", "jpg", "jxl", "m4a", "m4v", "mkv", "mov", "mp3", "mp4", "mpg",
        "msix", "odt", "ogg", "opus", "png", "pptx", "rar", "webm", "webp", "wmv", "woff2", "xlsx", "zip", "zst",
    ];
    name.rsplit_once('.').is_some_and(|(_, e)| THOSE.contains(&e.to_lowercase().as_str()))
}
struct Part {
    file: usize,
    at: u64,
    len: u64,
    last: bool,
}
struct Made {
    data: Vec<u8>,
    crc: u32,
    len: u64,
    method: u16,
}
struct Written {
    name: String,
    folder: bool,
    time: Option<i64>,
    method: u16,
    crc: u32,
    packed: u64,
    size: u64,
    at: u64,
}

pub fn pack(list: &[Source], to: &Path, effort: Effort, job: &Job) -> Result<()> {
    let mut parts = vec![];
    for (file, s) in list.iter().enumerate() {
        let n = s.size.div_ceil(PIECE).max(1);
        parts.extend((0..n).map(|k| Part { file, at: k * PIECE, len: (s.size - k * PIECE).min(PIECE), last: k + 1 == n }));
    }
    let mut w = BufWriter::with_capacity(1 << 20, File::create_new(to)?);
    // Those who pack may be ahead of whoever writes, but not by much: it all lies in memory.
    let ahead = workers() * 4;
    let (state, bell) = (Mutex::new((BTreeMap::<usize, Result<Made>>::new(), 0usize, 0usize, false)), Condvar::new());
    std::thread::scope(|s| {
        for _ in 0..workers().min(parts.len()) {
            s.spawn(|| {
                let mut d = Deflate::new(
                    if effort == Effort::Fast {
                        1
                    } else if effort == Effort::Small {
                        9
                    } else {
                        6
                    },
                    false,
                    15,
                );
                loop {
                    let mut g = state.lock().unwrap();
                    while !g.3 && g.1 < parts.len() && g.1 >= g.2 + ahead {
                        g = bell.wait(g).unwrap();
                    }
                    if g.3 || g.1 >= parts.len() {
                        return;
                    }
                    let n = g.1;
                    g.1 += 1;
                    drop(g);
                    let p = &parts[n];
                    let r = job.go().and_then(|_| make(&list[p.file], p, &mut d)).and_then(|m| job.add(m.len).map(|_| m));
                    state.lock().unwrap().0.insert(n, r);
                    bell.notify_all();
                }
            });
        }
        let done = write(list, &parts, &mut w, |n| {
            let mut g = state.lock().unwrap();
            loop {
                if let Some(m) = g.0.remove(&n) {
                    g.2 = n + 1;
                    bell.notify_all();
                    return m;
                }
                g = bell.wait(g).unwrap();
            }
        });
        state.lock().unwrap().3 = true;
        bell.notify_all();
        done
    })?;
    w.flush()?;
    Ok(())
}
fn make(s: &Source, p: &Part, d: &mut Deflate) -> Result<Made> {
    if s.folder {
        return Ok(Made { data: vec![], crc: 0, len: 0, method: STORED });
    }
    let named = |e: std::io::Error| Wrong::Io(std::io::Error::new(e.kind(), format!("{}: {e}", s.from.display())));
    let mut f = File::open(&s.from).map_err(named)?;
    let before = p.at.min(WINDOW);
    f.seek(SeekFrom::Start(p.at - before)).map_err(named)?;
    let mut raw = Vec::with_capacity((before + p.len) as usize);
    // The last piece takes whatever has been added since we looked.
    (&mut f).take(before + p.len).read_to_end(&mut raw).map_err(named)?;
    let (old, new) = raw.split_at((before as usize).min(raw.len()));
    let (crc, len) = (crc32(0, new), new.len() as u64);
    if dense(&s.name) || new.is_empty() && p.at == 0 {
        return Ok(Made { data: new.to_vec(), crc, len, method: STORED });
    }
    let mut data = vec![0; new.len() + new.len() / 1000 + 64];
    d.reset();
    if !old.is_empty() {
        d.set_dictionary(old).map_err(|_| Wrong::Damaged(s.name.clone()))?;
    }
    let flush = if p.last { DeflateFlush::Finish } else { DeflateFlush::SyncFlush };
    let (mut used, mut n) = (0, 0);
    loop {
        let r = d.compress(&new[used..], &mut data[n..], flush).map_err(|_| Wrong::Damaged(s.name.clone()))?;
        (used, n) = (d.total_in() as usize, d.total_out() as usize);
        if r == Status::StreamEnd || !p.last && used == new.len() && n < data.len() {
            break;
        }
        data.resize(data.len() + CHUNK, 0);
    }
    data.truncate(n);
    if p.at == 0 && p.last && data.len() >= new.len() {
        return Ok(Made { data: new.to_vec(), crc, len, method: STORED });
    }
    Ok(Made { data, crc, len, method: DEFLATED })
}
/// All pieces in their order, with the header of each file before them and the list of files behind.
fn write(list: &[Source], parts: &[Part], w: &mut (impl Write + Seek), mut next: impl FnMut(usize) -> Result<Made>) -> Result<()> {
    let mut all: Vec<Written> = vec![];
    let mut pos = 0u64;
    for (n, p) in parts.iter().enumerate() {
        let m = next(n)?;
        let s = &list[p.file];
        if p.at == 0 {
            all.push(Written { name: s.name.clone(), folder: s.folder, time: s.time, method: m.method, crc: m.crc, packed: m.data.len() as u64, size: m.len, at: pos });
            // Sizes that are not known yet are written over it later; so there has to be room for large ones.
            pos += head(w, all.last().unwrap(), !p.last)?;
        } else {
            let f = all.last_mut().unwrap();
            (f.crc, f.packed, f.size) = (crc32_combine(f.crc, m.crc, m.len), f.packed + m.data.len() as u64, f.size + m.len);
        }
        w.write_all(&m.data)?;
        pos += m.data.len() as u64;
        if p.last && p.at > 0 {
            let f = all.last().unwrap();
            w.seek(SeekFrom::Start(f.at))?;
            head(w, f, true)?;
            w.seek(SeekFrom::Start(pos))?;
        }
    }
    let from = pos;
    for f in &all {
        let name = f.name.clone() + if f.folder { "/" } else { "" };
        let mut x = stamp(f.time);
        let big = [f.size, f.packed, f.at].map(|v| v >= 0xffff_ffff);
        if big.contains(&true) {
            let v: Vec<u8> = [f.size, f.packed, f.at].iter().zip(big).filter(|v| v.1).flat_map(|v| v.0.to_le_bytes()).collect();
            x.extend([1, 0, v.len() as u8, 0]);
            x.extend(v);
        }
        let (date, time) = f.time.map_or((0x21, 0), to_dos);
        let mut b = b"PK\x01\x02".to_vec();
        for v in [45u16, 45, 0x800, f.method, time, date] {
            b.extend(v.to_le_bytes());
        }
        for v in [f.crc, least(f.packed), least(f.size)] {
            b.extend(v.to_le_bytes());
        }
        for v in [name.len() as u16, x.len() as u16, 0, 0, 0] {
            b.extend(v.to_le_bytes());
        }
        for v in [if f.folder { 0x10u32 } else { 0x20 }, least(f.at)] {
            b.extend(v.to_le_bytes());
        }
        b.extend(name.as_bytes());
        b.extend(x);
        w.write_all(&b)?;
        pos += b.len() as u64;
    }
    let (size, count) = (pos - from, all.len() as u64);
    let mut b = vec![];
    if count >= 0xffff || from >= 0xffff_ffff || size >= 0xffff_ffff {
        b.extend(b"PK\x06\x06");
        b.extend(44u64.to_le_bytes());
        b.extend([45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        for v in [count, count, size, from] {
            b.extend(v.to_le_bytes());
        }
        b.extend(b"PK\x06\x07\0\0\0\0");
        b.extend(pos.to_le_bytes());
        b.extend(1u32.to_le_bytes());
    }
    b.extend(b"PK\x05\x06\0\0\0\0");
    for _ in 0..2 {
        b.extend((count.min(0xffff) as u16).to_le_bytes());
    }
    b.extend(least(size).to_le_bytes());
    b.extend(least(from).to_le_bytes());
    b.extend([0, 0]);
    w.write_all(&b)?;
    Ok(())
}
fn least(v: u64) -> u32 {
    v.min(0xffff_ffff) as u32
}
fn stamp(time: Option<i64>) -> Vec<u8> {
    let Some(t) = time.and_then(|t| i32::try_from(t).ok()) else { return vec![] };
    let mut x = vec![0x55, 0x54, 5, 0, 1];
    x.extend(t.to_le_bytes());
    x
}
/// The header in front of a file; how long it is.
fn head(w: &mut impl Write, f: &Written, wide: bool) -> Result<u64> {
    let name = f.name.clone() + if f.folder { "/" } else { "" };
    if name.len() > 0xffff {
        return damaged(name);
    }
    let mut x = stamp(f.time);
    if wide {
        x.extend([1, 0, 16, 0]);
        x.extend(f.size.to_le_bytes());
        x.extend(f.packed.to_le_bytes());
    }
    let (date, time) = f.time.map_or((0x21, 0), to_dos);
    let mut b = b"PK\x03\x04".to_vec();
    for v in [if wide { 45u16 } else { 20 }, 0x800, f.method, time, date] {
        b.extend(v.to_le_bytes());
    }
    b.extend(f.crc.to_le_bytes());
    for v in [f.packed, f.size] {
        b.extend(if wide { u32::MAX } else { least(v) }.to_le_bytes());
    }
    b.extend((name.len() as u16).to_le_bytes());
    b.extend((x.len() as u16).to_le_bytes());
    b.extend(name.as_bytes());
    b.extend(x);
    w.write_all(&b)?;
    Ok(b.len() as u64)
}
