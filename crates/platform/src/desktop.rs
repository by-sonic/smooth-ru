//! The icons of the desktop: where they are, how large, and what picture each of them has. Explorer owns all of it and is only asked, by
//! ways that are open to every user: the icon of a shortcut, `desktop.ini` in a folder, its own view. It may take its time, so call this on
//! a thread of its own.
use crate::image::{self, Pixels};
use crate::util::take;
use smooth_core::art::Art;
use smooth_core::desk::{self, Grid, Kind, Spot};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

impl From<Art> for Pixels {
    fn from(a: Art) -> Pixels {
        Pixels { w: a.w, h: a.h, bgra: a.bgra }
    }
}
impl From<Pixels> for Art {
    fn from(p: Pixels) -> Art {
        Art { w: p.w, h: p.h, bgra: p.bgra }
    }
}

/// The desktop of this user.
pub fn own() -> Option<PathBuf> {
    folder(&FOLDERID_Desktop)
}
/// The one whose icons everybody on this computer sees. Only an administrator may change them.
pub fn shared() -> Option<PathBuf> {
    folder(&FOLDERID_PublicDesktop)
}
fn folder(id: &GUID) -> Option<PathBuf> {
    unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok().map(take).filter(|p| !p.is_empty()).map(PathBuf::from) }
}

// Where the icons are.

fn view() -> Option<IFolderView2> {
    unsafe { crate::selection::desktop()?.QueryActiveShellView().ok()?.cast().ok() }
}
/// The icons, or nothing if Explorer keeps them in order by itself: then there are no places to remember.
pub fn grid() -> Option<Grid> {
    unsafe {
        let v = view()?;
        let flags = v.GetCurrentFolderFlags().ok()?;
        if flags & FWF_AUTOARRANGE.0 as u32 != 0 {
            return None;
        }
        let (mut mode, mut icon) = (FVM_AUTO, 0);
        v.GetViewModeAndIconSize(&mut mode, &mut icon).ok()?;
        let mut step = POINT::default();
        v.GetSpacing(&mut step).ok()?;
        let mut area = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut area as *mut _ as _), Default::default()).ok()?;
        let mut spots = vec![];
        for i in 0..v.ItemCount(SVGIO_ALLVIEW).ok()? {
            let one = || -> Result<Spot> {
                let id = v.Item(i)?;
                let at = v.GetItemPosition(id);
                CoTaskMemFree(Some(id as _));
                let at = at?;
                let item: IShellItem = v.GetItem(i)?;
                Ok(Spot { name: item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING).map(take)?, x: at.x, y: at.y })
            };
            // It may have been deleted just now.
            spots.extend(one());
        }
        Some(Grid { icon, step: (step.x, step.y), area: (area.right - area.left, area.bottom - area.top), spots })
    }
}
/// Move icons. How many of them are where they should be then is for `grid` to say.
pub fn place(spots: &[Spot]) -> bool {
    unsafe {
        let Some(v) = view() else { return false };
        let wanted: std::collections::HashMap<&str, &Spot> = spots.iter().map(|s| (s.name.as_str(), s)).collect();
        let (mut ids, mut at) = (vec![], vec![]);
        for i in 0..v.ItemCount(SVGIO_ALLVIEW).unwrap_or(0) {
            let name = v.GetItem::<IShellItem>(i).and_then(|s| s.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING)).map(take);
            let Some(s) = name.ok().and_then(|n| wanted.get(n.as_str()).copied()) else { continue };
            if let Ok(id) = v.Item(i) {
                ids.push(id as *const _);
                at.push(POINT { x: s.x, y: s.y });
            }
        }
        let r = v.SelectAndPositionItems(ids.len() as u32, ids.as_ptr(), Some(at.as_ptr()), SVSI_POSITIONITEM.0 as u32);
        ids.iter().for_each(|id| CoTaskMemFree(Some(*id as _)));
        r.is_ok()
    }
}
/// How large the pictures are, in pixels.
pub fn resize(px: i32) -> bool {
    unsafe { view().is_some_and(|v| v.SetViewModeAndIconSize(FVM_ICON, px).is_ok()) }
}
/// How long Explorer has been running, in seconds. Shortly after its start it has just put the icons where it remembers them.
pub fn explorer_age() -> Option<i64> {
    use windows::Win32::System::Threading::*;
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetShellWindow(), Some(&mut pid));
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut a, mut b, mut k, mut u) = Default::default();
        let r = GetProcessTimes(p, &mut a, &mut b, &mut k, &mut u);
        let _ = CloseHandle(p);
        r.ok()?;
        Some((crate::util::filetime().saturating_sub(crate::stats::ft(a)) / 10_000_000) as i64)
    }
}

// What picture they have.

/// What it is, if it is something that can be given another icon.
pub fn kind(path: &Path) -> Option<Kind> {
    let m = std::fs::symlink_metadata(path).ok()?;
    if m.is_dir() {
        return Some(Kind::Folder);
    }
    match path.extension()?.to_string_lossy().to_lowercase().as_str() {
        "lnk" => Some(Kind::Link),
        "url" => Some(Kind::Url),
        _ => None,
    }
}
fn link(path: &Path) -> Result<IShellLinkW> {
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.cast::<IPersistFile>()?.Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
        Ok(l)
    }
}
fn customs(path: &Path, icon: Option<&str>, index: i32) -> Result<()> {
    let mut icon: Vec<u16> = icon.unwrap_or_default().encode_utf16().chain([0]).collect();
    let mut s = SHFOLDERCUSTOMSETTINGS {
        dwSize: size_of::<SHFOLDERCUSTOMSETTINGS>() as u32,
        dwMask: FCSM_ICONFILE,
        pszIconFile: PWSTR(icon.as_mut_ptr()),
        cchIconFile: 0,
        iIconIndex: index,
        ..Default::default()
    };
    unsafe { SHGetSetFolderCustomSettings(&mut s, &HSTRING::from(path.as_os_str()), FCS_FORCEWRITE) }
}
fn whole(path: &str) -> String {
    let mut b = [0u16; 1024];
    unsafe { windows::Win32::System::Environment::ExpandEnvironmentStringsW(&HSTRING::from(path), Some(&mut b)) };
    crate::util::text(&b)
}
/// The icon it was given, as opposed to the one it has by itself.
pub fn icon(path: &Path, kind: Kind) -> Option<(String, i32)> {
    unsafe {
        let (file, index) = match kind {
            Kind::Link => {
                let (mut b, mut i) = ([0u16; 1024], 0);
                link(path).ok()?.GetIconLocation(&mut b, &mut i).ok()?;
                (crate::util::text(&b), i)
            }
            Kind::Url => desk::url_icon(&std::fs::read(path).ok()?)?,
            Kind::Folder => {
                let mut b = [0u16; 1024];
                let mut s = SHFOLDERCUSTOMSETTINGS {
                    dwSize: size_of::<SHFOLDERCUSTOMSETTINGS>() as u32,
                    dwMask: FCSM_ICONFILE,
                    pszIconFile: PWSTR(b.as_mut_ptr()),
                    cchIconFile: b.len() as u32,
                    ..Default::default()
                };
                SHGetSetFolderCustomSettings(&mut s, &HSTRING::from(path.as_os_str()), FCS_READ).ok()?;
                (crate::util::text(&b), s.iIconIndex)
            }
        };
        (!file.is_empty()).then_some((file, index))
    }
}
/// The file such an icon is written down in.
pub fn holder(path: &Path, kind: Kind) -> PathBuf {
    if kind == Kind::Folder {
        path.join("desktop.ini")
    } else {
        path.to_path_buf()
    }
}
/// Give it an icon, or take it away.
pub fn give(path: &Path, kind: Kind, icon: Option<(&str, i32)>) -> Result<()> {
    let (file, index) = icon.unwrap_or(("", 0));
    match kind {
        Kind::Link => unsafe {
            let l = link(path)?;
            l.SetIconLocation(&HSTRING::from(file), index)?;
            l.cast::<IPersistFile>()?.Save(&HSTRING::from(path.as_os_str()), true)?;
        },
        Kind::Url => {
            let b = std::fs::read(path)?;
            std::fs::write(path, desk::url_with(&b, icon))?;
        }
        Kind::Folder => customs(path, icon.map(|i| i.0), index)?,
    }
    tell(path);
    Ok(())
}
/// Put the file back that held its icon, byte for byte.
pub fn restore(path: &Path, kind: Kind, before: Option<&[u8]>, attributes: u32) -> Result<()> {
    let file = holder(path, kind);
    if kind == Kind::Folder {
        // Hidden and part of the system, so it cannot simply be written over.
        set_attributes(&file, FILE_ATTRIBUTE_NORMAL.0);
        match before {
            Some(b) => {
                std::fs::write(&file, b)?;
                set_attributes(&file, FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0 | FILE_ATTRIBUTE_ARCHIVE.0);
            }
            None => {
                let _ = std::fs::remove_file(&file);
            }
        }
        set_attributes(path, attributes);
    } else if let Some(b) = before {
        std::fs::write(&file, b)?;
    }
    tell(path);
    Ok(())
}
pub fn attributes(path: &Path) -> u32 {
    match unsafe { GetFileAttributesW(&HSTRING::from(path.as_os_str())) } {
        INVALID_FILE_ATTRIBUTES => 0,
        // The others are not ours to set.
        a => a & (FILE_ATTRIBUTE_READONLY.0 | FILE_ATTRIBUTE_SYSTEM.0 | FILE_ATTRIBUTE_HIDDEN.0),
    }
}
fn set_attributes(path: &Path, a: u32) {
    let _ = unsafe { SetFileAttributesW(&HSTRING::from(path.as_os_str()), FILE_FLAGS_AND_ATTRIBUTES(if a == 0 { FILE_ATTRIBUTE_NORMAL.0 } else { a })) };
}
/// Let Explorer look at it again. That something has changed in a folder does not make it ask for its icon. That it was renamed does, even
/// if the name is the same.
fn tell(path: &Path) {
    let p = HSTRING::from(path.as_os_str());
    let (what, to) = if path.is_dir() { (SHCNE_RENAMEFOLDER, Some(p.as_ptr() as *const _)) } else { (SHCNE_UPDATEITEM, None) };
    unsafe { SHChangeNotify(what, SHCNF_PATHW | SHCNF_FLUSHNOWAIT, Some(p.as_ptr() as _), to) };
}
/// Let it look at every icon again. Shortcuts to addresses keep their old one otherwise.
pub fn tell_all() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// The picture of a shortcut, as large and as clean as there is one.
pub fn picture(path: &Path, kind: Kind) -> Option<Pixels> {
    let from = |file: &str, index: i32| -> Option<Pixels> {
        if file.to_lowercase().ends_with(".ico") {
            return image::load(file, 0).ok();
        }
        extract(file, index)
    };
    let own = icon(path, kind).and_then(|(f, i)| from(&whole(&f), i));
    let own = own.or_else(|| crate::apps::icon(&path.to_string_lossy(), 256, false));
    // Better the icon of the program itself than a tiny one that was chosen for it.
    if kind == Kind::Link && own.as_ref().is_none_or(|p| p.w < 64) {
        let better = crate::apps::link_target(&path.to_string_lossy()).filter(|t| t.to_lowercase().ends_with(".exe") && crate::apps::has_icon(t) && !generic(t)).and_then(|t| extract(&t, 0));
        if better.as_ref().is_some_and(|p| p.w >= 64) {
            return better;
        }
    }
    own
}
/// Programs that only run something else. Their own icon says nothing.
fn generic(exe: &str) -> bool {
    let n = crate::util::file_stem(exe).to_lowercase();
    ["cmd", "powershell", "pwsh", "wscript", "cscript", "rundll32", "explorer", "conhost", "mshta", "python", "pythonw", "java", "javaw", "node"].contains(&n.as_str())
}
/// An icon out of a program. One that is only there in a small size comes in that size, and not blown up.
fn extract(file: &str, index: i32) -> Option<Pixels> {
    let one = |px: u32| unsafe {
        let mut h = HICON::default();
        SHDefExtractIconW(&HSTRING::from(file), index, 0, Some(&mut h), None, px).ok().ok()?;
        let p = image::from_hicon(h);
        let _ = DestroyIcon(h);
        p
    };
    let large = one(256)?;
    match grown_from(&large) {
        Some(px) => one(px).or(Some(large)),
        None => Some(large),
    }
}
/// The size a picture had before Windows enlarged it: then its columns come in groups of the same.
fn grown_from(p: &Pixels) -> Option<u32> {
    let (w, h) = (p.w as usize, p.h as usize);
    let changes: Vec<usize> = (1..w).filter(|x| (0..h).any(|y| p.bgra[(y * w + x) * 4..][..4] != p.bgra[(y * w + x - 1) * 4..][..4])).collect();
    let narrowest = changes.windows(2).map(|c| c[1] - c[0]).min()?;
    (narrowest >= 4).then(|| [16, 24, 32, 48, 64].into_iter().min_by_key(|s| (w / narrowest).abs_diff(*s as usize))).flatten()
}

/// One sign of the font Windows has for its own, white on nothing.
pub fn sign(c: char, px: i32) -> Option<Pixels> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: px, biHeight: -px, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        let mut out = None;
        if let Some(bmp) = bmp {
            let old = SelectObject(dc, bmp.into());
            // Windows 10 has the older one.
            for name in [w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets")] {
                let f = CreateFontW(-px * 3 / 4, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, name);
                let was = SelectObject(dc, f.into());
                let mut real = [0u16; 64];
                GetTextFaceW(dc, Some(&mut real));
                if crate::util::text(&real).eq_ignore_ascii_case(&name.to_string().unwrap_or_default()) {
                    SetBkMode(dc, TRANSPARENT);
                    SetTextColor(dc, COLORREF(0xffffff));
                    SetTextAlign(dc, TA_CENTER);
                    let mut b = [0u16; 2];
                    let _ = TextOutW(dc, px / 2, px / 8, c.encode_utf16(&mut b));
                    let _ = GdiFlush();
                    let px4 = std::slice::from_raw_parts(bits as *const u8, (px * px * 4) as usize);
                    // Grey on black: how white it is says how much of it is there.
                    let bgra: Vec<u8> = px4.as_chunks::<4>().0.iter().flat_map(|p| [p[1]; 4]).collect();
                    out = bgra.iter().any(|v| *v > 0).then_some(Pixels { w: px as u32, h: px as u32, bgra });
                }
                SelectObject(dc, was);
                let _ = DeleteObject(f.into());
                if out.is_some() {
                    break;
                }
            }
            SelectObject(dc, old);
            let _ = DeleteObject(bmp.into());
        }
        let _ = DeleteDC(dc);
        out
    }
}

/// Write an icon with all its sizes.
pub fn save_ico(path: &Path, a: &Art) -> Result<()> {
    let mut parts: Vec<(u32, Vec<u8>)> = vec![];
    for s in smooth_core::art::SIZES {
        let p: Pixels = a.scaled(s, s).into();
        // The large ones would take a quarter of a megabyte.
        parts.push((s, if s >= 96 { image::png(&p)? } else { dib(&p) }));
    }
    let mut out = vec![0, 0, 1, 0, parts.len() as u8, 0];
    let mut at = 6 + parts.len() * 16;
    for (s, b) in &parts {
        let side = if *s >= 256 { 0 } else { *s as u8 };
        out.extend([side, side, 0, 0, 1, 0, 32, 0]);
        out.extend((b.len() as u32).to_le_bytes());
        out.extend((at as u32).to_le_bytes());
        at += b.len();
    }
    parts.into_iter().for_each(|p| out.extend(p.1));
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    Ok(std::fs::write(path, out)?)
}
/// The older way to keep a picture in an icon: from the bottom up, and a mask that says nothing new.
fn dib(p: &Pixels) -> Vec<u8> {
    let (w, h) = (p.w as usize, p.h as usize);
    let mask = w.div_ceil(32) * 4 * h;
    let mut out = Vec::with_capacity(40 + w * h * 4 + mask);
    out.extend(40u32.to_le_bytes());
    out.extend((p.w as i32).to_le_bytes());
    out.extend((p.h as i32 * 2).to_le_bytes());
    out.extend([1, 0, 32, 0]);
    out.extend([0u8; 4]);
    out.extend(((w * h * 4 + mask) as u32).to_le_bytes());
    out.extend([0u8; 16]);
    for y in (0..h).rev() {
        for q in p.bgra[y * w * 4..(y + 1) * w * 4].as_chunks::<4>().0 {
            let a = q[3] as u32;
            let c = |v: u8| (v as u32 * 255).checked_div(a).unwrap_or(0).min(255) as u8;
            out.extend([c(q[0]), c(q[1]), c(q[2]), q[3]]);
        }
    }
    out.resize(out.len() + mask, 0);
    out
}

// Icons everybody sees.

/// What a copy of us is started with to change those, followed by a list that says how.
pub const ARGUMENT: &str = "--shared-icons";
/// Where their pictures are: another user could not read them in our own folder.
fn pictures() -> Option<PathBuf> {
    Some(folder(&FOLDERID_ProgramData)?.join(smooth_core::APP))
}
/// Give shortcuts of the shared desktop another icon. Each line of the list: its name, a tab, our picture for it or what it had, a tab, the
/// index. Windows asks the user first.
pub fn ask_admin(jobs: &[(PathBuf, String, i32)], list: &Path) -> bool {
    let lines: String = jobs.iter().filter_map(|(p, i, n)| Some(format!("{}\t{i}\t{n}\n", p.file_name()?.to_string_lossy()))).collect();
    let Ok(me) = std::env::current_exe() else { return false };
    if std::fs::write(list, lines).is_err() {
        return false;
    }
    let r = crate::util::run_as_admin(&me.to_string_lossy(), &format!("{ARGUMENT} \"{}\"", list.display()), std::time::Duration::from_secs(60));
    let _ = std::fs::remove_file(list);
    matches!(r, Ok(Some(0)))
}
/// The other copy, with the rights of an administrator. The list comes from somebody who has fewer, so nothing in it is taken on trust: only
/// shortcuts on the shared desktop are touched, and only their icon.
pub fn serve(list: &str) -> i32 {
    crate::util::keep_objects();
    let (Some(desk), Some(to), Ok(text)) = (shared(), pictures(), std::fs::read_to_string(list)) else { return 1 };
    let mut failed = 0;
    for l in text.lines() {
        let mut p = l.split('\t');
        let (Some(name), Some(icon), Some(index)) = (p.next(), p.next(), p.next().and_then(|i| i.parse().ok())) else { continue };
        let path = desk.join(name);
        if name.contains(['\\', '/', ':']) || !kind(&path).is_some_and(|k| k.is_shortcut()) {
            continue;
        }
        let kind = kind(&path).unwrap_or(Kind::Link);
        let ours = Path::new(icon).file_name().filter(|n| Path::new(icon).is_absolute() && n.to_string_lossy().starts_with(OURS) && icon.ends_with(".ico"));
        let icon = match ours {
            Some(n) => match keep(icon, &to, &to.join(n)) {
                Some(p) => p,
                None => {
                    failed = 1;
                    continue;
                }
            },
            None => icon.to_string(),
        };
        if give(&path, kind, (!icon.is_empty()).then_some((&icon, index))).is_err() {
            failed = 1;
        }
    }
    failed
}
/// How the names of our pictures begin.
pub const OURS: &str = "smooth-";
fn keep(from: &str, dir: &Path, to: &Path) -> Option<String> {
    use std::os::windows::fs::MetadataExt;
    let _ = std::fs::create_dir_all(dir);
    // A folder that leads somewhere else would have us write there.
    let odd = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0);
    let b = std::fs::read(from).ok().filter(|b| b.starts_with(&[0, 0, 1, 0]) && b.len() < 4 << 20)?;
    if odd(dir) || odd(to) {
        return None;
    }
    std::fs::write(to, b).ok()?;
    Some(to.to_string_lossy().into_owned())
}

/// Reports whenever something comes to the desktop, leaves it, or is renamed.
pub fn watch(post: crate::Post<()>) {
    crate::apps::watch_dirs("desk-watch", own().into_iter().chain(shared()).collect(), post);
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::art;
    use smooth_core::color::Color;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            crate::util::keep_objects();
            let d = std::env::temp_dir().join(format!("smooth-desk-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn blue() -> Art {
        art::folder(Color::parse("#3478f6").unwrap(), sign('\u{E8D6}', 200).map(Art::from).as_ref())
    }

    #[test]
    fn an_icon_windows_can_read() {
        let d = Dir::new("ico");
        let f = d.0.join("a.ico");
        save_ico(&f, &blue()).unwrap();
        let all = image::load(&f.to_string_lossy(), 0).unwrap();
        assert_eq!((all.w, all.h), (256, 256));
        for px in [16u32, 32, 48, 96, 256] {
            let mut h = HICON::default();
            unsafe { SHDefExtractIconW(&HSTRING::from(f.as_os_str()), 0, 0, Some(&mut h), None, px) }.unwrap();
            let p = image::from_hicon(h).unwrap();
            let _ = unsafe { DestroyIcon(h) };
            assert_eq!(p.w, px);
            let (x, y) = (px as usize / 2, px as usize * 7 / 8 - 1);
            let q = &p.bgra[(y * px as usize + x) * 4..][..4];
            assert!(q[0] > q[2] && q[3] > 200, "{px}: {q:?}");
        }
        assert_eq!(grown_from(&all), None);
    }
    #[test]
    fn small_icons_are_known() {
        let small: Pixels = blue().scaled(32, 32).into();
        let mut large = Pixels { w: 256, h: 256, bgra: vec![] };
        for y in 0..256usize {
            for x in 0..256usize {
                large.bgra.extend(&small.bgra[(y / 8 * 32 + x / 8) * 4..][..4]);
            }
        }
        assert_eq!(grown_from(&large), Some(32));
    }
    #[test]
    fn a_shortcut_keeps_everything_else() {
        let d = Dir::new("link");
        let (f, ico) = (d.0.join("Командная строка.lnk"), d.0.join("smooth-1.ico"));
        save_ico(&ico, &blue()).unwrap();
        let cmd = format!(r"{}\System32\cmd.exe", std::env::var("SystemRoot").unwrap());
        crate::apps::write_link(&f, &cmd, "/k echo hi", "about").unwrap();
        // «Run as administrator» is a bit in the file.
        unsafe {
            let l = link(&f).unwrap();
            let flags: IShellLinkDataList = l.cast().unwrap();
            flags.SetFlags(flags.GetFlags().unwrap() | SLDF_RUNAS_USER.0 as u32).unwrap();
            l.cast::<IPersistFile>().unwrap().Save(&HSTRING::from(f.as_os_str()), true).unwrap();
        }
        let before = std::fs::read(&f).unwrap();
        assert_eq!(kind(&f), Some(Kind::Link));
        assert_eq!(icon(&f, Kind::Link), None);
        give(&f, Kind::Link, Some((&ico.to_string_lossy(), 0))).unwrap();
        assert_eq!(icon(&f, Kind::Link), Some((ico.to_string_lossy().into_owned(), 0)));
        unsafe {
            let l = link(&f).unwrap();
            let mut b = [0u16; 1024];
            l.GetArguments(&mut b).unwrap();
            assert_eq!(crate::util::text(&b), "/k echo hi");
            l.GetDescription(&mut b).unwrap();
            assert_eq!(crate::util::text(&b), "about");
            assert_eq!(crate::apps::link_target(&f.to_string_lossy()).unwrap().to_lowercase(), cmd.to_lowercase());
            assert!(l.cast::<IShellLinkDataList>().unwrap().GetFlags().unwrap() & SLDF_RUNAS_USER.0 as u32 != 0);
        }
        restore(&f, Kind::Link, Some(&before), 0).unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), before);
    }
    #[test]
    fn a_folder_comes_back_as_it_was() {
        let d = Dir::new("folder");
        let ico = d.0.join("smooth-2.ico");
        save_ico(&ico, &blue()).unwrap();
        // One without anything, and one with a name in another language and an icon of its own.
        let (bare, named) = (d.0.join("Музыка"), d.0.join("own"));
        std::fs::create_dir(&bare).unwrap();
        std::fs::create_dir(&named).unwrap();
        let text = "[.ShellClassInfo]\r\nLocalizedResourceName=Hello\r\nIconResource=C:\\x\\y.ico,3\r\n";
        std::fs::write(named.join("desktop.ini"), text).unwrap();
        set_attributes(&named.join("desktop.ini"), 6);
        set_attributes(&named, 1);
        assert_eq!(icon(&bare, Kind::Folder), None);
        assert_eq!(icon(&named, Kind::Folder), Some((r"C:\x\y.ico".into(), 3)));
        for f in [&bare, &named] {
            let (was, a) = (std::fs::read(holder(f, Kind::Folder)).ok(), attributes(f));
            give(f, Kind::Folder, Some((&ico.to_string_lossy(), 0))).unwrap();
            assert_eq!(icon(f, Kind::Folder), Some((ico.to_string_lossy().into_owned(), 0)));
            restore(f, Kind::Folder, was.as_deref(), a).unwrap();
            assert_eq!((std::fs::read(holder(f, Kind::Folder)).ok(), attributes(f)), (was, a));
        }
        // Without the bytes the icon alone goes, too.
        give(&bare, Kind::Folder, Some((&ico.to_string_lossy(), 0))).unwrap();
        give(&bare, Kind::Folder, None).unwrap();
        assert_eq!(icon(&bare, Kind::Folder), None);
        set_attributes(&named, 0);
    }
    #[test]
    fn signs_are_there() {
        for c in desk::signs() {
            let p = sign(c, 128).unwrap_or_else(|| panic!("{:x}", c as u32));
            let on = p.bgra.as_chunks::<4>().0.iter().filter(|q| q[3] > 128).count();
            assert!(on > 300, "{:x}: {on}", c as u32);
            // Nothing is cut off at the edge.
            assert!((0..128).all(|i| p.bgra[i * 4 + 3] == 0 && p.bgra[(127 * 128 + i) * 4 + 3] == 0 && p.bgra[i * 128 * 4 + 3] == 0), "{:x}", c as u32);
        }
    }
    #[test]
    fn what_has_no_icon_of_its_own() {
        let d = Dir::new("kinds");
        for (n, k) in [("a.txt", None), ("b.URL", Some(Kind::Url)), ("c.mp4", None), ("d", None)] {
            std::fs::write(d.0.join(n), b"").unwrap();
            assert_eq!(kind(&d.0.join(n)), k, "{n}");
        }
        assert_eq!(kind(&d.0), Some(Kind::Folder));
        assert_eq!(kind(&d.0.join("nobody")), None);
    }
    #[test]
    fn the_administrator_trusts_nobody() {
        let d = Dir::new("serve");
        let victim = d.0.join("x.lnk");
        let cmd = format!(r"{}\System32\cmd.exe", std::env::var("SystemRoot").unwrap());
        crate::apps::write_link(&victim, &cmd, "", "").unwrap();
        let before = std::fs::read(&victim).unwrap();
        let list = d.0.join("list.txt");
        // Not on the shared desktop, by a full path or by going up; and nothing at all.
        std::fs::write(&list, format!("{0}\tC:\\a.ico\t0\n..\\..\\{0}\tC:\\a.ico\t0\nnobody.lnk\tC:\\a.ico\t0\nx\n", victim.display())).unwrap();
        assert_eq!(serve(&list.to_string_lossy()), 0);
        assert_eq!(std::fs::read(&victim).unwrap(), before);
        assert_eq!(serve(r"C:\there\is\no\list"), 1);
    }
}
