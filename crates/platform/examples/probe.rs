//! Print what the modules see. `cargo run -p smooth-platform --example probe -- wins apps`
use smooth_platform::*;
use std::time::Instant;
fn show<T: std::fmt::Debug>(what: &'static str) -> Post<T> {
    std::sync::Arc::new(move |v| println!("{what}: {v:?}"))
}
fn wait(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}
fn main() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    if std::env::args().nth(1).as_deref() == Some(pdf::ARGUMENT) {
        let _ = pdf::serve(&std::env::args().nth(2).unwrap_or_default());
        return;
    }
    for a in std::env::args().skip(1) {
        let t = Instant::now();
        println!("== {a}");
        match a.as_str() {
            "sys" => {
                println!("{:?}", util::system_look());
                for m in util::monitors() {
                    println!("{m:?}");
                }
                println!("local-utc {} idle {} name set: {}", util::local_now() - util::now(), util::idle_seconds(), !util::user_name().is_empty());
            }
            "wins" => {
                let l = wins::Lister::default();
                for (w, aside) in l.list(false) {
                    println!("{} [{}] {} min={} full={:?} left out={aside:?}", w.title.chars().take(24).collect::<String>(), w.aumid, w.exe, w.minimized, wins::fullscreen(w.hwnd));
                }
                let t = Instant::now();
                l.list(false);
                println!("second listing {:?}", t.elapsed());
            }
            "apps" => {
                let v = apps::installed();
                println!("{} apps, {:?}", v.len(), t.elapsed());
                for a in v.iter().step_by((v.len() / 12).max(1)) {
                    println!("{a:?}");
                }
                for a in v.iter().filter(|a| std::env::args().skip(2).any(|n| a.name.to_lowercase().contains(&n.to_lowercase()) || a.target.to_lowercase().contains(&n.to_lowercase()))) {
                    println!("asked for {a:?}");
                }
                println!("games: {:?}", apps::steam().iter().map(|a| &a.name).collect::<Vec<_>>());
                println!("pins: {:#?}", apps::taskbar_pins());
                println!("recent: {}", apps::recent(8).len());
            }
            "icons" => {
                for id in
                    apps::taskbar_pins().into_iter().map(|p| p.id).chain(apps::installed().into_iter().rev().take(std::env::var("ICONS").ok().and_then(|n| n.parse().ok()).unwrap_or(24)).map(|a| a.id))
                {
                    let t = Instant::now();
                    println!("{id}: {:?} {:?}", apps::icon(&id, 64, false), t.elapsed());
                }
            }
            "audio" => {
                let tx = audio::start(show("sound"));
                let _ = tx.send(audio::Cmd::Watch(true));
                audio::listen(String::new(), show("levels"));
                wait(700);
                audio::stop_listening();
            }
            "media" => {
                let _tx = media::start(show("track"), show("players"));
                wait(900);
            }
            "net" => {
                let tx = net::start(show("net"), show("device"));
                let _ = tx.send(net::Cmd::Scan);
                let _ = tx.send(net::Cmd::Devices);
                wait(4000);
            }
            // Without their names, so that the answer can be shown to somebody else.
            "devices" => {
                let one = |d: &net::Bluetooth| println!("  {:?}, connected: {}, battery: {:?}", d.kind, d.connected, d.battery);
                let t = Instant::now();
                let list = std::sync::Arc::new(move |n: net::Net| {
                    println!("{} devices after {:?}", n.devices.len(), t.elapsed());
                    n.devices.iter().for_each(one);
                });
                let tx = net::start(list, show("one came or left"));
                let _ = tx.send(net::Cmd::Devices);
                wait(3000);
                let _ = tx.send(net::Cmd::WatchDevices(true));
                wait(3000);
            }
            "power" => {
                println!("{:?} {:?}", power::battery(), power::mode());
                println!("{:?}", power::plans());
                let tx = power::brightness(show("screens"));
                let _ = tx.send(power::Cmd::Refresh);
                wait(2500);
            }
            "stats" => {
                let mut s = stats::Sampler::default();
                let ask = stats::Ask { disks: true, disk_activity: true, gpu: true, celsius: true, ..Default::default() };
                s.sample(&ask);
                s.top(5, stats::By::Cpu, &Default::default());
                wait(500);
                let t = Instant::now();
                println!("{:?} in {:?}", s.sample(&ask), t.elapsed());
                let t = Instant::now();
                println!("{:#?} in {:?}", s.top(4, stats::By::Cpu, &Default::default()), t.elapsed());
            }
            "procs" => {
                let mut w = procs::Watch::default();
                println!("{:?}", procs::processor());
                let t = Instant::now();
                w.look();
                println!("the first look took {:?}", t.elapsed());
                wait(1000);
                let t = Instant::now();
                let l = w.look();
                println!("{} processes, {} threads, {} handles in {:?}", l.procs.len(), l.threads, l.handles, t.elapsed());
                let mut v = smooth_core::procs::group(l.procs);
                smooth_core::procs::arrange(&mut v, smooth_core::procs::By::Memory, false, None, util::file_stem);
                for g in &v {
                    println!("{:>5.1}% {:>6} MB {:>8.0} KB/s {} {} x{}", g.cpu * 100.0, g.memory >> 20, g.io / 1024.0, if g.needed() { "keep" } else { "    " }, util::file_stem(&g.exe), g.all.len());
                }
            }
            "groups" => {
                // Every process: which line it is in, and whether it could be ended from here.
                let l = procs::Watch::default().look();
                for g in smooth_core::procs::group(l.procs) {
                    for p in &g.all {
                        println!("{}\t{}\t{}\t{}", p.pid, util::file_stem(&g.exe), p.exe, p.needed);
                    }
                }
            }
            "vpn" => println!("{:?} in {:?}", vpn::list(), t.elapsed()),
            "selected" => {
                let l = wins::Lister::default();
                println!("in a list: {}", selection::in_a_list());
                for w in l.list(false).iter().map(|w| &w.0).filter(|w| w.exe.to_lowercase().ends_with("explorer.exe")) {
                    let t = Instant::now();
                    println!("{}: {:?} in {:?}", w.title, selection::selected(w.hwnd), t.elapsed());
                }
                let desktop = unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(windows::core::w!("Progman"), None) }.map_or(0, util::id);
                println!("desktop: {:?}", selection::selected(desktop));
            }
            "pdf" => {
                let path = std::env::var("SMOOTH_PDF").unwrap_or_default();
                let mb = || {
                    use windows::Win32::System::ProcessStatus::*;
                    let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
                    let _ = unsafe { GetProcessMemoryInfo(windows::Win32::System::Threading::GetCurrentProcess(), &mut c as *mut _ as _, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32) };
                    c.PrivateUsage >> 20
                };
                println!("before {} MB", mb());
                for turn in 0..3 {
                    let n = pdf::pages(&path).map(|p| p.1.len()).unwrap_or(0);
                    let all: Vec<_> = (0..n as u32).map(|i| pdf::page(&path, i, 1440).unwrap()).collect();
                    println!("{turn}: {n} pages, {} MB of pictures, {} MB", all.iter().map(|p| p.bgra.len()).sum::<usize>() >> 20, mb());
                    drop(all);
                    println!("   without them {} MB", mb());
                    pdf::forget();
                    wait(300);
                    println!("   forgotten {} MB", mb());
                }
                wait(4000);
                println!("a while later {} MB", mb());
            }
            "startup" => {
                for e in startup::list() {
                    println!("{} {} [{:?}] {}", if e.on { "on " } else { "off" }, e.name, e.place, e.exe);
                }
            }
            "clip" => println!(
                "{}",
                match clipboard::read_changed(0, &mut 0) {
                    Some(clipboard::Clip::Text(t)) => format!("text, {} characters", t.chars().count()),
                    Some(clipboard::Clip::Files(f)) => format!("{} files", f.len()),
                    Some(clipboard::Clip::Image(p)) => format!("{p:?}"),
                    Some(clipboard::Clip::Png(b)) => format!("PNG, {} bytes", b.len()),
                    None => "nothing".into(),
                }
            ),
            "notes" => {
                let _tx = notify::start(std::sync::Arc::new(|e| match e {
                    notify::Event::Denied => println!("denied"),
                    notify::Event::All(v, new) => println!("{} notes from {:?}, new {new:?}", v.len(), v.iter().map(|n| &n.app).collect::<Vec<_>>()),
                }));
                wait(2500);
            }
            "files" => {
                for q in ["smooth", "zdj", "pdf"] {
                    let t = Instant::now();
                    let r = files::search(q, 8);
                    println!("{q}: {:?} in {:?}", r.map(|v| v.len()), t.elapsed());
                    let t = Instant::now();
                    println!("  elsewhere: {} in {:?}", files::elsewhere(q, 8).len(), t.elapsed());
                }
            }
            // Time to switch to Xbox mode and back.
            "xbox" => {
                wins::watch_xbox(show("xbox mode"));
                wait(60000);
            }
            "tidy" => util::give_back(),
            // Time to look at the process from outside.
            "pause" => wait(4000),
            // Without asking any program, and without standing in front of Explorer.
            "tray-found" => {
                let t = Instant::now();
                let all = tray::found_anyway();
                println!("{} in {:?}", all.len(), t.elapsed());
                for i in all {
                    println!("{} uid={} {} | {} | picture={} clicks={}", tray::owner_exe(&i), i.uid, i.pin_key, i.tip.replace('\n', " "), i.image.is_some(), i.hears());
                }
            }
            // Starts `deaf`, whose icon goes past us, and tells when we have it all the same.
            "tray-late" => {
                let t = Instant::now();
                tray::start(std::sync::Arc::new(move |e| {
                    if let tray::Event::Icons(v) = e {
                        println!(
                            "{:5.1} s: {}",
                            t.elapsed().as_secs_f32(),
                            v.iter().map(|i| format!("{} uid={} \"{}\"", tray::owner_exe(i), i.uid, i.tip.lines().next().unwrap_or(""))).collect::<Vec<_>>().join(", ")
                        );
                    }
                }));
                wait(9000);
                let deaf = std::env::current_exe().unwrap().with_file_name("deaf.exe");
                println!("{:5.1} s: deaf begins", t.elapsed().as_secs_f32());
                let mut p = std::process::Command::new(deaf).args(std::env::args().skip(2).chain(["25".into()]).rev()).spawn().unwrap();
                let _ = p.wait();
                wait(3000);
                tray::stop();
            }
            // What the QR codes in the pictures after it say.
            "qr" => {
                for p in std::env::args().skip(2) {
                    let t = Instant::now();
                    println!("{:?} in {:?}", qr::read(&p), t.elapsed());
                }
                return;
            }
            "tray" => {
                let (tx, rx) = std::sync::mpsc::channel();
                tray::start(std::sync::Arc::new(move |e| {
                    let _ = tx.send(e);
                }));
                wait(3000);
                tray::stop();
                let last = rx.try_iter().filter_map(|e| if let tray::Event::Icons(v) = e { Some(v) } else { None }).last().unwrap_or_default();
                for i in last {
                    let exe = util::process_path(tray::owner_pid(&i)).unwrap_or_default();
                    println!("{} uid={} hidden={} of windows={} picture={}", exe.rsplit('\\').next().unwrap_or(""), i.uid, i.hidden, i.of_windows(), i.image.is_some());
                }
            }
            "wall" => {
                let p = wallpaper::current(100, 100);
                if let wallpaper::Picture::File(f) = &p {
                    println!("{f}");
                }
                let mut x = wallpaper::pixels(&p, 320, 180);
                println!("accent {:?}", smooth_core::color::accent(&x.rgba()).map(|c| c.hex()));
                x.blur(8);
                println!("{} choices", wallpaper::choices(60).len());
            }
            "web" => println!("{:?}", web::get("https://api.open-meteo.com/v1/forecast?latitude=52&longitude=21&current=temperature_2m").map(|t| t.len())),
            "privacy" => {
                privacy::watch(show("in use"));
                wait(200);
            }
            _ => println!("unknown"),
        }
        println!("   {:?}", t.elapsed());
    }
}
