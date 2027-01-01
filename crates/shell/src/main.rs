#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod acts;
mod app;
mod archives;
mod ask;
mod associations;
mod clips;
mod demo;
mod desk;
mod drop;
mod glance;
mod guard;
mod icons;
mod input;
mod install;
mod jobs;
mod layout;
mod mac;
mod meanwhile;
mod overlay;
mod papers;
mod pick;
mod render;
mod search;
mod start;
mod state;
mod surface;
mod take;
mod tool;
mod ui;
mod uia;
mod update;
mod views;
mod win;

use smooth_platform::{taskbar, util};
use std::time::{Duration, Instant};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::UI::HiDpi::*;

const HELP: &str = "smooth [option]
  (nothing)     start, or open the settings of the running copy
  --try         start beside the Windows taskbar: nothing is hidden, no keys are taken
  --quit        end the running copy
  --restore     bring the Windows taskbar back
  --install     copy to your programs, with a shortcut
  --uninstall   remove that copy
  FILE          open an archive
  --unpack FILE extract it where it is
  --pack FILE   make an archive of it
  --version";
const HELP_RU: &str = "smooth [параметр]
  (без параметра)  запустить или открыть настройки уже запущенной копии
  --try            запустить рядом с панелью задач Windows: ничего не скрывать, клавиши не перехватывать
  --quit           завершить запущенную копию
  --restore        вернуть панель задач Windows
  --install        скопировать в ваши программы и создать ярлык
  --uninstall      удалить эту копию
  ФАЙЛ             открыть архив
  --unpack ФАЙЛ    распаковать туда же, где он лежит
  --pack ФАЙЛ      сжать его в архив
  --version        показать версию";

/// The few texts of the command line and of what only this fork has. They are not in `lang/`, where every language would need them.
pub fn said(en: &'static str, ru: &'static str) -> &'static str {
    if smooth_core::i18n::language_code() == "ru" {
        ru
    } else {
        en
    }
}

/// How long to wait for Explorer where there is nothing else to do.
const PATIENCE: Duration = Duration::from_secs(2);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map_or("", |s| s.as_str());
    let first = arg(0);
    if matches!(first, "--render" | "--help" | "-h" | "/?" | "--version") {
        // A program without a console can still write to the one it was started from.
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
    let end = |r: windows::core::Result<()>| {
        if let Err(e) = r {
            install::failed(&e);
            std::process::exit(1);
        }
    };
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    smooth_core::i18n::set_language(util::system_look().language);
    match first {
        "" | "--try" => run(first == "--try", false),
        // By the task or by Explorer, whichever comes first. The other one finds nothing to do.
        install::STARTUP => {
            if install::wanted() && !guard::running() {
                run(false, true)
            }
        }
        "--render" => {
            if let Err(e) = render::run(&args[1..]) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        "--guard" => guard::detach(arg(1).parse().unwrap_or(0)),
        "--watch" => guard::watch(arg(1).parse().unwrap_or(0)),
        "--handover" => update::hand_over(arg(1).parse().unwrap_or(0), arg(2), &args[3.min(args.len())..]),
        "--restore" => guard::give_back(),
        // Another copy of us may not end them, and the user has said that this one may.
        smooth_platform::procs::ARGUMENT => std::process::exit(smooth_platform::procs::serve(&args[1..])),
        // The same for icons that everybody on this computer sees.
        smooth_platform::desktop::ARGUMENT => std::process::exit(smooth_platform::desktop::serve(arg(1))),
        // Another copy of us wants the pages of a PDF.
        smooth_platform::pdf::ARGUMENT => drop(smooth_platform::pdf::serve(arg(1))),
        "--quit" => {
            // Come back only when it is gone, so that whatever follows can start a new one.
            if let Some(pid) = win::call(win::Call::Quit) {
                guard::ended(pid, Duration::from_secs(10));
            }
        }
        "--install" => end(install::install()),
        "--uninstall" => end(install::uninstall()),
        "--claude-statusline" => install::claude_line(),
        "--unpack" => hand(win::Verb::Unpack, &args[1..]),
        "--pack" => hand(win::Verb::Pack, &args[1..]),
        "--version" => println!("{} {}", smooth_core::APP, env!("CARGO_PKG_VERSION")),
        "--help" | "-h" | "/?" => println!("{}", said(HELP, HELP_RU)),
        file if std::path::Path::new(file).is_file() => hand(win::Verb::Open, &args),
        other => {
            eprintln!("{}: {other}\n{}", said("unknown option", "неизвестный параметр"), said(HELP, HELP_RU));
            std::process::exit(2);
        }
    }
}

/// Give files to the copy that is running. If there is none, one is started first.
fn hand(verb: win::Verb, paths: &[String]) {
    let paths: Vec<String> = paths.iter().filter_map(|p| std::path::absolute(p).ok()).map(|p| p.to_string_lossy().into_owned()).collect();
    if paths.is_empty() || win::hand(verb, &paths) {
        return;
    }
    if std::env::current_exe().and_then(|e| std::process::Command::new(e).spawn()).is_err() {
        return;
    }
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(150));
        if win::hand(verb, &paths) {
            return;
        }
    }
}

/// `by_itself`: nobody has asked for it just now, so there is nothing to show if a copy runs already.
fn run(trial: bool, by_itself: bool) {
    let since = Instant::now();
    while !guard::alone() {
        if by_itself {
            return;
        }
        // One that is about to end no longer answers. Then this one takes its place.
        if win::call(win::Call::Show).is_some() || since.elapsed() > Duration::from_secs(5) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let var = |k: &str| std::env::var(k).ok();
    let screens = var("SMOOTH_SCREEN").map_or(0, |s| s.split(',').filter_map(|n| n.trim().parse::<u32>().ok()).filter(|n| *n < 32).fold(0, |bits, n| bits | 1 << n));
    let how = app::Run { trial, hands_off: var("SMOOTH_TEST").is_some(), screens };
    if !trial {
        // A copy that did not end properly may have left the taskbar hidden.
        taskbar::give_back(PATIENCE);
        guard::start();
        if !how.hands_off {
            install::mend_autostart();
        }
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let text = format!("{} {}\n{p}\n{}\n", smooth_core::APP, env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
        let _ = std::fs::write(util::data_dir().join("crash.txt"), text);
        before(p);
        panicked()
    }));
    if let Err(e) = app::start(how) {
        taskbar::give_back(PATIENCE);
        install::failed(&e);
        std::process::exit(1);
    }
}

/// Without the interface there is nothing to go on with, so the taskbar comes back and all of this ends.
fn panicked() {
    // Other threads do one thing each. That one goes back up its stack and cleans up behind it, the rest goes on. Those of a library have
    // no name, and what they were working for hears of it.
    if std::thread::current().name() != Some("main") {
        return;
    }
    smooth_core::store::finish_writing();
    taskbar::give_back(PATIENCE);
    util::end_process(guard::PANIC)
}
