use super::*;

use std::collections::BTreeMap;
use std::io::Write;
use zlib_rs::crc32::crc32;

/// A folder of its own for a test, gone when it is over.
struct Room(PathBuf);
impl Room {
    fn new(name: &str) -> Room {
        let p = std::env::temp_dir().join(format!("smooth-pack-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Room(p)
    }
    fn path(&self, p: &str) -> PathBuf {
        self.0.join(p)
    }
    fn write(&self, p: &str, b: &[u8]) -> PathBuf {
        let at = self.path(p);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, b).unwrap();
        at
    }
}
impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
/// Everything below a folder: files with what is in them, folders with nothing.
fn tree(at: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut todo = vec![at.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let (p, dir) = (e.path(), e.path().is_dir());
            let name = p.strip_prefix(at).unwrap().to_string_lossy().replace('\\', "/");
            out.insert(name, (!dir).then(|| std::fs::read(&p).unwrap()));
            if dir {
                todo.push(p);
            }
        }
    }
    out
}
fn noise(n: usize) -> Vec<u8> {
    let mut x = 1u32;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}
fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("samples").join(name)
}
fn out(r: &Room, name: &str, at: &Path, password: Option<&str>) -> Result<Unpacked> {
    unpack(at, password, None, &r.path(name), &Job::default())
}

#[test]
fn there_and_back() {
    let r = Room::new("back");
    r.write("in/Проект/отчёт за май.txt", "Привет\n".as_bytes());
    r.write("in/Проект/длинный.txt", "строка, которая повторяется\n".repeat(150_000).as_bytes());
    r.write("in/Проект/глубже/шум.bin", &noise(2_500_000));
    r.write("in/Проект/глубже/картинка.JPG", &noise(3000));
    r.write("in/Проект/пусто.dat", b"");
    std::fs::create_dir_all(r.path("in/Проект/пустая папка")).unwrap();
    let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
    std::fs::File::options().write(true).open(r.path("in/Проект/отчёт за май.txt")).unwrap().set_modified(old).unwrap();
    let was = tree(&r.path("in"));
    for (n, (format, effort, password)) in [
        (Format::Zip, Effort::Fast, None),
        (Format::Zip, Effort::Usual, None),
        (Format::Zip, Effort::Small, Some("тайна")),
        (Format::Seven, Effort::Fast, None),
        (Format::Seven, Effort::Usual, Some("тайна")),
    ]
    .into_iter()
    .enumerate()
    {
        let (at, job) = (r.path(&format!("{n}.{}", format.ending())), Job::default());
        pack(&[r.path("in/Проект")], &at, format, effort, password, &job).unwrap();
        assert_eq!(job.part(), 1.0, "{format:?}");
        let c = look(&at, password).unwrap();
        assert_eq!((c.entries.len(), c.entries.iter().filter(|e| e.folder).count()), (8, 3), "{format:?}");
        let to = format!("out{n}");
        let u = out(&r, &to, &at, password).unwrap();
        assert_eq!((u.at.file_name().unwrap().to_str(), u.files, u.skipped), (Some("Проект"), 5, 0));
        assert!(tree(&r.path(&to)) == was, "{format:?} {effort:?} gives back something else");
        let time = r.path(&to).join("Проект/отчёт за май.txt").metadata().unwrap().modified().unwrap();
        assert_eq!(time.duration_since(old).unwrap().as_secs(), 0, "{format:?}");
        if password.is_some() {
            assert!(matches!(out(&r, "no", &at, None), Err(Wrong::Password { given: false })));
            assert!(matches!(out(&r, "no", &at, Some("не она")), Err(Wrong::Password { given: true })));
            assert!(!r.path("no").exists() || tree(&r.path("no")).is_empty(), "nothing is left of it");
        }
    }
}
#[test]
fn a_single_file_out_of_many() {
    let r = Room::new("single");
    for n in 0..5 {
        r.write(&format!("in/{n}.txt"), format!("number {n}").as_bytes());
    }
    for format in [Format::Zip, Format::Seven] {
        let at = r.path(&format!("a.{}", format.ending()));
        pack(&[r.path("in")], &at, format, Effort::Usual, None, &Job::default()).unwrap();
        let c = look(&at, None).unwrap();
        let i = c.entries.iter().position(|e| e.path == "in/3.txt").unwrap();
        let u = unpack(&at, None, Some(&[i]), &r.path("one"), &Job::default()).unwrap();
        assert_eq!((u.files, std::fs::read(u.at.join("3.txt")).unwrap()), (1, b"number 3".to_vec()));
    }
    // The second one did not write over the first.
    assert_eq!(tree(&r.path("one")).keys().map(|k| k.as_str()).collect::<Vec<_>>(), ["in", "in (2)", "in (2)/3.txt", "in/3.txt"]);
}

/// A ZIP that says of itself whatever one likes: name, content, the size it claims, flags.
fn forged(all: &[(&[u8], &[u8], u32, u16)]) -> Vec<u8> {
    let (mut b, mut list) = (vec![], vec![]);
    for (name, data, size, flags) in all {
        let at = b.len() as u32;
        let mut d = zlib_rs::Deflate::new(6, false, 15);
        let mut z = vec![0; data.len() + 200];
        d.compress(data, &mut z, zlib_rs::DeflateFlush::Finish).unwrap();
        z.truncate(d.total_out() as usize);
        let mut h = vec![];
        for v in [20, *flags, 8, 0, 0x21] {
            h.extend(u16::to_le_bytes(v));
        }
        for v in [crc32(0, data), z.len() as u32, *size] {
            h.extend(v.to_le_bytes());
        }
        h.extend((name.len() as u16).to_le_bytes());
        h.extend([0, 0]);
        b.extend(b"PK\x03\x04");
        b.extend(&h);
        b.extend(*name);
        b.extend(&z);
        list.extend(b"PK\x01\x02\x14\0");
        list.extend(&h);
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(*name);
    }
    let (at, n) = (b.len() as u32, all.len() as u16);
    let size = list.len() as u32;
    b.extend(list);
    b.extend(b"PK\x05\x06\0\0\0\0");
    for v in [n, n] {
        b.extend(v.to_le_bytes());
    }
    b.extend(size.to_le_bytes());
    b.extend(at.to_le_bytes());
    b.extend([0, 0]);
    b
}
#[test]
fn nothing_gets_out() {
    let r = Room::new("slip");
    let bad: [&[u8]; 6] = [b"../../evil1.txt", b"..\\..\\evil2.txt", b"/evil3.txt", b"C:\\evil4.txt", b"ok/../../../evil5.txt", b"ok/evil6.txt:hidden"];
    let at = r.write("deep/er/slip.zip", &forged(&bad.map(|n| (n, b"!".as_slice(), 1, 0))));
    let u = unpack(&at, None, None, &r.path("deep/er/out"), &Job::default()).unwrap();
    assert_eq!(u.files, 6);
    let all = tree(&r.0);
    let evil: Vec<_> = all.keys().filter(|k| k.contains("evil")).collect();
    assert_eq!(evil.len(), 6);
    assert!(evil.iter().all(|k| k.starts_with("deep/er/out/slip/")), "{evil:?}");
    assert!(all.contains_key("deep/er/out/slip/ok/evil6.txt_hidden"));
}
#[test]
fn more_than_it_says() {
    let r = Room::new("bomb");
    // Ten bytes, it says, and it is a megabyte.
    let at = r.write("bomb.zip", &forged(&[(b"a.txt", &vec![0; 1 << 20], 10, 0)]));
    assert!(matches!(out(&r, "o", &at, None), Err(Wrong::Damaged(_))));
    // Four gigabytes in each of so many files that no disk has room for them.
    let names: Vec<Vec<u8>> = (0..60_000).map(|i| format!("{i}").into_bytes()).collect();
    let at = r.write("huge.zip", &forged(&names.iter().map(|n| (n.as_slice(), b"".as_slice(), 0xffff_fff0, 0)).collect::<Vec<_>>()));
    assert!(matches!(out(&r, "o", &at, None), Err(Wrong::NoRoom(need, free)) if need > free && free > 0));
    assert!(tree(&r.path("o")).is_empty(), "nothing is left of it");
}
#[test]
fn stopped_in_the_middle() {
    let r = Room::new("stop");
    r.write("in/a.bin", &noise(3_000_000));
    for format in [Format::Zip, Format::Seven] {
        let (at, job) = (r.path(&format!("a.{}", format.ending())), Job::default());
        job.stop.store(true, Relaxed);
        assert!(matches!(pack(&[r.path("in")], &at, format, Effort::Fast, None, &job), Err(Wrong::Stopped)), "{format:?}");
        assert_eq!(tree(&r.0).len(), 2, "no half of an archive is left");
        pack(&[r.path("in")], &at, format, Effort::Fast, None, &Job::default()).unwrap();
        assert!(matches!(unpack(&at, None, None, &r.path("o"), &job), Err(Wrong::Stopped)), "{format:?}");
        assert!(tree(&r.path("o")).is_empty());
        std::fs::remove_file(at).unwrap();
        std::fs::remove_dir_all(r.path("o")).unwrap();
    }
}
#[test]
fn from_the_internet() {
    let r = Room::new("zone");
    r.write("in/setup.exe", b"MZ");
    let at = r.path("a.zip");
    pack(&[r.path("in")], &at, Format::Zip, Effort::Usual, None, &Job::default()).unwrap();
    let note = b"[ZoneTransfer]\r\nZoneId=3\r\n";
    let stream = |p: &Path| PathBuf::from(format!("{}:Zone.Identifier", p.display()));
    if std::fs::write(stream(&at), note).is_err() {
        // A disk that has no room for such notes.
        return;
    }
    let u = out(&r, "o", &at, None).unwrap();
    assert_eq!(std::fs::read(stream(&u.at.join("setup.exe"))).unwrap(), note, "Windows has to know that it is not from here");
}
#[test]
fn old_names_from_russia() {
    let r = Room::new("dos");
    // «Папка/отчёт.txt» as Explorer in Russia writes it.
    let name = [0x8f, 0xa0, 0xaf, 0xaa, 0xa0, 0x2f, 0xae, 0xe2, 0xe7, 0xf1, 0xe2, 0x2e, 0x74, 0x78, 0x74];
    let at = r.write("dos.zip", &forged(&[(&name, b"!", 1, 0), (&name[..6], b"", 0, 0)]));
    out(&r, "o", &at, None).unwrap();
    assert!(r.path("o/Папка/отчёт.txt").is_file());
}
#[test]
fn every_kind_of_rar() {
    let r = Room::new("rar");
    let plain = out(&r, "plain", &sample("plain.rar"), None).unwrap();
    let was = tree(&plain.at);
    assert_eq!(was["отчёт.txt"].as_deref(), Some("Привет, архив\n".as_bytes()));
    assert_eq!((was.len(), was["внутри/повтор.txt"].as_ref().unwrap().len(), was["внутри/шум.bin"].as_ref().unwrap().len()), (5, 16_400, 5120));
    for (name, password) in [("solid.rar", None), ("locked.rar", Some("taina")), ("hidden.rar", Some("taina")), ("parts.part1.rar", None), ("parts.part2.rar", None), ("plain.tar.gz", None)] {
        let u = out(&r, &format!("out-{name}"), &sample(name), password).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(tree(&u.at) == was, "{name}");
    }
    assert!(matches!(look(&sample("hidden.rar"), None), Err(Wrong::Password { given: false })));
    assert!(matches!(look(&sample("hidden.rar"), Some("x")), Err(Wrong::Password { given: true })));
    assert!(matches!(out(&r, "no", &sample("locked.rar"), Some("x")), Err(Wrong::Password { given: true })));
    // Without its beginning, and without its end.
    std::fs::copy(sample("parts.part2.rar"), r.path("parts.part2.rar")).unwrap();
    assert!(matches!(look(&r.path("parts.part2.rar"), None), Err(Wrong::Missing(1))));
    std::fs::rename(r.path("parts.part2.rar"), r.path("unused")).unwrap();
    std::fs::copy(sample("parts.part1.rar"), r.path("parts.part1.rar")).unwrap();
    assert!(matches!(look(&r.path("parts.part1.rar"), None), Err(Wrong::Missing(2))));
}
/// Whatever is in a file, it must end in an answer: never in a crash, and never in a file outside.
#[test]
fn broken_archives_only_fail() {
    let r = Room::new("broken");
    r.write("in/a.txt", "abc ".repeat(3000).as_bytes());
    r.write("in/b.bin", &noise(9000));
    let mut all: Vec<(String, Vec<u8>)> = vec![];
    for format in [Format::Zip, Format::Seven] {
        let at = r.path(&format!("a.{}", format.ending()));
        pack(&[r.path("in")], &at, format, Effort::Usual, None, &Job::default()).unwrap();
        all.push((format.ending().into(), std::fs::read(at).unwrap()));
    }
    for e in std::fs::read_dir(sample("")).unwrap().flatten().filter(|e| e.metadata().unwrap().len() < 400_000) {
        let name = e.file_name().to_string_lossy().into_owned();
        all.push((name.rsplit_once('.').unwrap().1.into(), std::fs::read(e.path()).unwrap()));
    }
    let mut x = 7usize;
    let mut next = |n: usize| {
        x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (x >> 20) % n
    };
    for (n, (end, good)) in all.iter().enumerate() {
        for turn in 0..24 {
            let mut b = good.clone();
            match turn {
                0..8 => b.truncate(next(good.len())),
                _ => {
                    // Mostly at the ends, where the lists are.
                    for _ in 0..1 + next(6) {
                        let i = if next(2) == 0 { next(good.len()) } else { good.len() - 1 - next(good.len().min(600)) };
                        b[i] = next(256) as u8;
                    }
                }
            }
            let at = r.write(&format!("bad{n}-{turn}.{end}"), &b);
            let _ = out(&r, "o", &at, None);
            let _ = std::fs::remove_file(at);
        }
    }
    assert!(tree(&r.0).keys().all(|k| !k.contains("~smooth")), "nothing half done is left");
    assert!(tree(&r.0).keys().filter(|k| !k.contains('/')).count() <= 4);
}
#[test]
fn not_an_archive() {
    let r = Room::new("none");
    for (name, b) in [("empty.zip", vec![]), ("text.rar", b"just some words, and a few more of them".to_vec()), ("noise.7z", noise(5000)), ("noise.dmg", noise(5000)), ("PK.zip", b"PK".to_vec())] {
        let at = r.write(name, &b);
        assert!(look(&at, None).is_err(), "{name}");
    }
    assert!(matches!(look(&r.path("text.rar"), None), Err(Wrong::Unknown)));
    assert!(matches!(look(&r.path("not there.zip"), None), Err(Wrong::Io(_))));
    let mut f = std::fs::File::create(r.path("x")).unwrap();
    f.write_all(b"x").unwrap();
    assert!(matches!(pack(&[r.path("x")], &r.path("x.zip"), Format::Zip, Effort::Usual, None, &Job::default()), Ok(())));
    // It never writes over what is there.
    assert!(pack(&[r.path("x")], &r.path("x.zip"), Format::Zip, Effort::Usual, None, &Job::default()).is_err());
}

/// Whoever reads a broken file may panic, also on a thread of its own. It is still only a broken file.
#[test]
fn a_panic_is_a_damaged_archive() {
    let quiet = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let here: Result<()> = safely(|| panic!("index {} out of range", 7));
    let there: Result<()> = safely(|| {
        std::thread::scope(|s| {
            s.spawn(|| panic!("in the back"));
        });
        Ok(())
    });
    std::panic::set_hook(quiet);
    assert!(matches!(here, Err(Wrong::Damaged(why)) if why == "index 7 out of range"));
    assert!(matches!(there, Err(Wrong::Damaged(_))));
    assert!(safely(|| Ok(5)).is_ok_and(|n| n == 5));
}
