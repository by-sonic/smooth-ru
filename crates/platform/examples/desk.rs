//! Pictures of the desktop, to look at. `cargo run --release -p smooth-platform --example desk -- papers C:\out 1280 720`
use smooth_core::art::{self, Art, Paper};
use smooth_core::color::Color;
use smooth_platform::image::{save_png, Pixels};
use smooth_platform::*;
use std::path::Path;
fn save(dir: &Path, name: &str, a: Art) {
    save_png(&dir.join(name), &Pixels { w: a.w, h: a.h, bgra: a.bgra }).unwrap();
}
fn main() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = Path::new(&a[1]);
    std::fs::create_dir_all(dir).unwrap();
    match a[0].as_str() {
        "papers" => {
            let (w, h) = (a[2].parse().unwrap(), a[3].parse().unwrap());
            for p in Paper::ALL.into_iter().filter(|p| a.len() < 5 || a[4..].iter().any(|x| x == p.id())) {
                for dark in [false, true] {
                    let t = std::time::Instant::now();
                    let art = art::paper(p, dark, w, h);
                    println!("{} {dark} {:?}", p.id(), t.elapsed());
                    save(dir, &format!("{}-{}.png", p.id(), if dark { "dark" } else { "light" }), art);
                }
            }
        }
        // Every file in a folder.
        "tiles" => {
            for (n, f) in std::fs::read_dir(&a[2]).unwrap().flatten().enumerate() {
                let Some(p) = desktop::kind(&f.path()).filter(|k| k.is_shortcut()).and_then(|k| desktop::picture(&f.path(), k)) else { continue };
                println!("{n} {}x{} {}", p.w, p.h, f.file_name().to_string_lossy());
                if let Some(t) = art::tile(&Art { w: p.w, h: p.h, bgra: p.bgra }) {
                    save(dir, &format!("tile-{n}.png"), t);
                }
            }
        }
        "grid" => {
            let t = std::time::Instant::now();
            let g = desktop::grid();
            println!("{:?}, Explorer runs for {:?} s\n{g:#?}", t.elapsed(), desktop::explorer_age());
        }
        _ => {
            for (n, s) in smooth_core::desk::signs().enumerate() {
                let sign = desktop::sign(s, 200).map(Art::from);
                save(dir, &format!("sign-{n:02}.png"), art::folder(smooth_core::color::rgb(smooth_core::desk::COLOURS[n % 10]), sign.as_ref()));
            }
            for c in ["3478f6", "22b8cf", "2fb673", "f4b63f", "f0813c", "e5484d", "e0509a", "8f5cf0", "7d8794", "b98a5e"] {
                save(dir, &format!("folder-{c}.png"), art::folder(Color::parse(&format!("#{c}")).unwrap(), None));
            }
        }
    }
}
