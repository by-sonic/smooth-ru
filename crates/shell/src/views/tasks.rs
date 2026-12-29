//! Our Task Manager: what runs, how busy the computer is, and what starts with Windows.
use super::bar::*;
use crate::said;
use crate::state::*;
use crate::ui::*;
use smooth_core::i18n::tr;
use smooth_core::procs::{runs_others, By, Group, Proc};
use smooth_core::{rect, Rect};
use smooth_platform::startup::{Entry, Place};

pub const W: f32 = 880.0;
pub const H: f32 = 640.0;
const PAD: f32 = 20.0;
const ROW: f32 = 40.0;
/// One process of an opened program.
const LINE: f32 = 30.0;
const HEAD: f32 = 46.0;
const FOOT: f32 = 34.0;
/// The columns of numbers and the button behind them.
const CELL: f32 = 104.0;
const END: f32 = 44.0;
const CARD: f32 = 158.0;
const GAP: f32 = 12.0;

fn page_name(p: Tasks) -> &'static str {
    match p {
        Tasks::Running => said("Processes", "Процессы"),
        Tasks::Load => said("Graphs", "Графики"),
        Tasks::Startup => said("Startup", "Автозагрузка"),
    }
}

/// The programs of the list, as far as they are meant by what was typed.
pub fn shown(st: &State) -> Vec<&Group> {
    let q = st.draft(Field::Tasks);
    let low = q.trim().to_lowercase();
    let serves = |g: &Group| !low.is_empty() && g.all.iter().any(|p| st.services.get(&p.pid).is_some_and(|s| s.to_lowercase().contains(&low)));
    st.procs.iter().filter(|g| smooth_core::procs::meant(g, &name(st, &g.exe), q) || serves(g)).collect()
}
/// What a program is called: as in the Start menu, or what its file says.
pub fn name(st: &State, exe: &str) -> String {
    let own = st.apps.iter().find(|a| !a.target.is_empty() && a.target.eq_ignore_ascii_case(exe)).filter(|_| !runs_others(exe));
    // Parts of the kernel have no file that could tell.
    let part = match exe {
        "System" => said("System", "Система"),
        "Registry" => said("Registry", "Реестр"),
        "Memory Compression" => said("Memory Compression", "Сжатая память"),
        "Secure System" => said("Secure System", "Безопасная система"),
        _ => "",
    };
    match own {
        Some(a) => a.name.clone(),
        None if !part.is_empty() => part.into(),
        None => st.app_name(exe),
    }
}

pub fn draw(ui: &mut Ui, p: Tasks) {
    let c = ui.c;
    let mut a = ui.p.area().inset(PAD, 16.0);
    let mut top = a.cut_top(40.0);
    a.cut_top(10.0);
    ui.icon_button(top.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::Close);
    top.cut_right(10.0);
    let pages: Vec<_> = Tasks::ALL.iter().map(|x| (page_name(*x).to_string(), *x == p, Act::Open(What::Tasks(*x)))).collect();
    ui.segments(top.cut_left(372.0), &pages);
    top.cut_left(12.0);
    if p == Tasks::Running {
        ui.field(top, Field::Tasks, said("Find a program", "Найти программу"), Some(g::SEARCH), 14.0);
    }
    let foot = a.cut_bottom(FOOT);
    a.cut_bottom(6.0);
    footer(ui, foot, p);
    match p {
        Tasks::Running => {
            columns(ui, a.cut_top(HEAD));
            a.cut_top(4.0);
            let v = shown(ui.st);
            if v.is_empty() {
                let q = ui.st.draft(Field::Tasks).to_string();
                if q.trim().is_empty() {
                    ui.center(said("Looking…", "Смотрю…"), a, 13.0, 400, c.faint);
                } else {
                    ui.empty(a, g::SEARCH, tr("Nothing found"), &q);
                }
                return;
            }
            let h = v.iter().map(|g| ROW + if open(ui.st, g) { g.all.len() as f32 * LINE + 6.0 } else { 0.0 }).sum();
            ui.out.body = Some((a, h));
        }
        Tasks::Load => ui.out.body = Some((a, CARD * 3.0 + GAP * 2.0)),
        Tasks::Startup => match &ui.st.startup {
            None => ui.center(said("Looking…", "Смотрю…"), a, 13.0, 400, c.faint),
            Some(v) if v.is_empty() => ui.empty(a, g::POWER, said("Nothing starts with Windows", "Вместе с Windows ничего не запускается"), ""),
            Some(v) => ui.out.body = Some((a, v.len() as f32 * 56.0)),
        },
    }
}

fn footer(ui: &mut Ui, mut r: Rect, p: Tasks) {
    let (st, c) = (ui.st, ui.c);
    let label = said("Task Manager of Windows", "Диспетчер Windows");
    let w = ui.p.measure(label, 13.0, 600) + 32.0;
    ui.button(r.cut_right(w).inset(0.0, 2.0), None, label, Kind::Normal, Act::Url(smooth_platform::util::system("taskmgr.exe")));
    let n = |v: u32| v.to_string();
    let s = match p {
        Tasks::Running | Tasks::Load if st.counts.0 == 0 => String::new(),
        Tasks::Running | Tasks::Load => {
            format!(
                "{}: {}   {}: {}   {}: {}",
                said("Processes", "Процессов"),
                n(st.counts.0),
                said("Threads", "Потоков"),
                n(st.counts.1),
                said("On for", "Работает"),
                smooth_core::i18n::span(st.up_for)
            )
        }
        Tasks::Startup => {
            let v = st.startup.as_deref().unwrap_or_default();
            format!("{}: {} / {}. {}", said("On", "Включено"), v.iter().filter(|e| e.on).count(), v.len(), said("It counts from the next start of Windows", "Сработает при следующем запуске Windows"))
        }
    };
    ui.text(&s, r, 12.0, 400, c.faint);
}

/// The heads of the columns: how much of everything is in use, and what the list is sorted by.
fn columns(ui: &mut Ui, mut r: Rect) {
    let (st, c) = (ui.st, ui.c);
    let s = &st.stats;
    r.cut_right(END);
    let moved: f64 = st.procs.iter().map(|g| g.io).sum();
    let memory = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 } else { 0.0 };
    for (by, label, value) in [
        (By::Io, said("Read, write", "Чтение, запись"), rate(moved)),
        (By::Memory, tr("Memory"), percent(memory)),
        (By::Cpu, tr("Processor"), percent(s.cpu)),
        (By::Name, said("Program", "Программа"), String::new()),
    ] {
        let cell = if by == By::Name { r } else { r.cut_right(CELL) };
        let on = st.by.0 == by;
        let col = if on { c.text } else { c.dim };
        let (w, q) = (ui.p.measure(label, 12.0, if on { 600 } else { 400 }), cell.inset(10.0, 4.0));
        let under = rect(q.x, q.bottom() - 18.0, q.w, 18.0);
        let arrow = if by == By::Name {
            ui.text(label, under, 12.0, if on { 600 } else { 400 }, col);
            under.x + w + 6.0
        } else {
            ui.right(&value, rect(q.x, q.y, q.w, 20.0), 15.0, 600, c.text);
            ui.right(label, under, 12.0, if on { 600 } else { 400 }, col);
            under.right() - w - 14.0
        };
        if on {
            // Names go down from A, numbers from the largest.
            let up = (by == By::Name) != st.by.1;
            ui.p.icon(if up { g::UP } else { g::DOWN }, rect(arrow, under.y + 1.0, 10.0, 16.0), 8.0, c.dim);
        }
        ui.spot(cell.inset(1.0, 1.0), label, 10.0, Act::TaskSort(by)).role = Role::Radio(on);
    }
    ui.p.fill(rect(r.x - 6.0, r.bottom() + 1.0, W - PAD * 2.0 + 12.0, 1.0), 0.0, c.line);
}

fn open(st: &State, g: &Group) -> bool {
    g.all.len() > 1 && st.spread.contains(&g.exe)
}
/// A number, on a field that is the stronger the more it is.
fn cell(ui: &mut Ui, r: Rect, s: &str, load: f32, strong: bool) {
    let c = ui.c;
    let v = load.clamp(0.0, 1.0);
    if v > 0.004 {
        ui.p.fill(r.inset(2.0, 3.0), 8.0, c.accent.alpha(0.07 + 0.38 * v.sqrt()));
    }
    ui.right(s, r.inset(10.0, 0.0), 12.5, if strong { 600 } else { 400 }, if strong { c.text } else { c.dim });
}
fn numbers(ui: &mut Ui, r: &mut Rect, cpu: f32, memory: u64, io: f64, strong: bool) {
    let total = ui.st.stats.mem_total.max(1) as f32;
    // Below that it is only the clock of a program ticking.
    let quiet = io < 1024.0;
    cell(ui, r.cut_right(CELL), &if quiet { "–".into() } else { rate(io) }, if quiet { 0.0 } else { (io / 200e6) as f32 }, strong && !quiet);
    cell(ui, r.cut_right(CELL), &bytes(memory), memory as f32 / total * 2.0, strong);
    cell(ui, r.cut_right(CELL), &super::widgets::share(cpu), cpu, strong);
}
fn end_button(ui: &mut Ui, r: Rect, what: &str, col: smooth_core::color::Color, act: Act) {
    let b = r.center(28.0, 28.0);
    ui.p.icon(g::CLOSE, b, 12.0, col);
    let label = format!("{} {what}", said("End", "Завершить"));
    ui.spot(b, &label, 14.0, act).tip = Some(label.clone());
}

pub fn body(ui: &mut Ui, p: Tasks) {
    match p {
        Tasks::Running => running(ui),
        Tasks::Load => load(ui),
        Tasks::Startup => startup(ui),
    }
}

fn running(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    for g in shown(st) {
        let row = a.cut_top(ROW);
        let (many, open) = (g.all.len() > 1, open(st, g));
        let n = name(st, &g.exe);
        // The places have to be there out of sight too, but nobody sees them painted.
        let s = ui.spot(row.inset(0.0, 1.0), &n, 10.0, if many { Act::TaskOpen(g.exe.clone()) } else { Act::None });
        s.alt = Act::Open(What::Menu(Menu::Task(g.exe.clone())));
        s.detail = format!("{} {}, {} {}", tr("Processor"), super::widgets::share(g.cpu), tr("Memory"), bytes(g.memory));
        let mut r = row;
        let end = r.cut_right(END);
        match keeper(g) {
            None => end_button(ui, end, &n, c.bad, Act::TaskEnd(g.exe.clone(), g.all.iter().map(|p| (p.pid, p.born)).collect())),
            Some(Keeper::Desktop) => {
                let b = end.center(28.0, 28.0);
                ui.p.icon(g::RESTART, b, 12.0, c.dim);
                ui.spot(b, tr("Restart Explorer"), 14.0, Act::RestartExplorer).tip = Some(tr("Restart Explorer").into());
            }
            Some(_) => {}
        }
        if ui.p.sees(row) {
            numbers(ui, &mut r, g.cpu, g.memory, g.io, true);
            let turn = r.cut_left(22.0);
            if many {
                ui.p.icon(if open { g::DOWN } else { g::RIGHT }, turn, 9.0, c.faint);
            }
            ui.picture(&IconRef::App(g.exe.clone()), r.cut_left(24.0).center(22.0, 22.0));
            r.cut_left(10.0);
            r.cut_right(8.0);
            let count = if many { g.all.len().to_string() } else { String::new() };
            let w = ui.p.measure(&n, 13.0, 400).min(r.w - 40.0) + 2.0;
            ui.text(&n, r.cut_left(w), 13.0, 400, if keeper(g) == Some(Keeper::Windows) { c.dim } else { c.text });
            r.cut_left(8.0);
            if g.all.iter().any(|p| st.hung.contains(&p.pid)) {
                ui.text(said("Not responding", "Не отвечает"), r, 12.0, 600, c.bad);
            } else if many {
                ui.text(&count, r, 12.0, 400, c.faint);
            }
        }
        if open {
            for p in &g.all {
                line(ui, a.cut_top(LINE), p);
            }
            a.cut_top(6.0);
        }
    }
}
fn line(ui: &mut Ui, mut r: Rect, p: &Proc) {
    let c = ui.c;
    let file = p.exe.rsplit('\\').next().unwrap_or(&p.exe);
    let label = format!("{file} {}", p.pid);
    let end = r.cut_right(END);
    if !p.needed && !own(&p.exe) && !desktop(&p.exe) {
        end_button(ui, end, &label, c.faint, Act::TaskEnd(p.exe.clone(), vec![(p.pid, p.born)]));
    }
    if ui.p.sees(r) {
        numbers(ui, &mut r, p.cpu, p.memory, p.io, false);
        r.cut_left(56.0);
        // Sixty lines that all say `svchost.exe` say nothing.
        let what = ui.st.services.get(&p.pid).map_or(file, |s| s.as_str());
        let w = ui.p.measure(what, 12.0, 400) + 10.0;
        ui.text(what, r.cut_left(w.min(r.w - 50.0)), 12.0, 400, c.dim);
        ui.text(&p.pid.to_string(), r, 12.0, 400, c.faint);
    }
}

/// Why a program has no button to end it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keeper {
    /// Without it the session or the computer ends.
    Windows,
    /// Explorer is also the desktop: it can only start again.
    Desktop,
    /// This program. It has *Quit* in its own menu.
    Us,
}
pub fn keeper(g: &Group) -> Option<Keeper> {
    match () {
        _ if own(&g.exe) => Some(Keeper::Us),
        _ if desktop(&g.exe) => Some(Keeper::Desktop),
        _ if g.needed() => Some(Keeper::Windows),
        _ => None,
    }
}
fn own(exe: &str) -> bool {
    std::env::current_exe().is_ok_and(|e| e.to_string_lossy().eq_ignore_ascii_case(exe))
}
fn desktop(exe: &str) -> bool {
    let windows = std::env::var("SystemRoot").unwrap_or_default();
    exe.eq_ignore_ascii_case(&format!("{windows}\\explorer.exe"))
}

fn load(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let s = &st.stats;
    let mut a = ui.p.area();
    let mut rows = (0..3).flat_map(|_| {
        let v = a.cut_top(CARD).columns(2, GAP);
        a.cut_top(GAP);
        v
    });
    let one = |ui: &mut Ui, r: Rect, title: &str, value: &str, sub: &str, h: &std::collections::VecDeque<f32>| {
        let plot = head(ui, r, title, value, sub);
        ui.p.chart(so_far(plot, h.len()), &h.iter().copied().collect::<Vec<_>>(), 2.0, c.accent, true);
    };
    let memory = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 } else { 0.0 };
    one(ui, rows.next().unwrap(), tr("Processor"), &percent(s.cpu), &st.processor, &st.cpu);
    one(ui, rows.next().unwrap(), tr("Memory"), &percent(memory), &format!("{} / {}", bytes(s.mem_used), bytes(s.mem_total)), &st.memory);
    // Of several cards the one that stands for all, the same as on the bar.
    let card = s.gpus.first();
    let (load, name) = card.map_or(("–".into(), ""), |g| (percent(g.load), g.name.as_str()));
    one(ui, rows.next().unwrap(), tr("Graphics card"), &load, name, st.gpu.of(card.map_or(0, |g| g.id)));
    let busiest = s.disks.iter().max_by(|a, b| a.busy.total_cmp(&b.busy));
    let sub = busiest.map_or(String::new(), |d| format!("{} {}: · {}", tr("Disk"), d.letter, tr("{} free").replace("{}", &bytes(d.free))));
    one(ui, rows.next().unwrap(), tr("Disks"), &percent(busiest.map_or(0.0, |d| d.busy)), &sub, &st.disk);

    // Both directions on one scale, which is written down because it changes.
    let r = rows.next().unwrap();
    let peak = st.traffic.iter().flat_map(|t| [t.0, t.1]).fold(64.0 * 1024.0, f32::max);
    let plot = head(ui, r, tr("Network"), "", if st.net.name.is_empty() { tr("Not connected") } else { &st.net.name });
    for (k, col) in [(0, c.accent), (1, c.good)] {
        let v: Vec<f32> = st.traffic.iter().map(|t| if k == 0 { t.0 } else { t.1 } / peak).collect();
        ui.p.chart(so_far(plot, v.len()), &v, 2.0, col, k == 0);
    }
    let mut key = rect(r.x + 14.0, r.y + 11.0, r.w - 28.0, 20.0);
    for (l, v, col) in [(tr("Upload"), s.up, c.good), (tr("Download"), s.down, c.accent)] {
        let v = speed(&st.cfg.bar, v);
        let w = ui.p.measure(&v, 13.0, 600) + 2.0;
        ui.right(&v, key.cut_right(w), 13.0, 600, c.text);
        key.cut_right(6.0);
        let w = ui.p.measure(l, 12.0, 400) + 2.0;
        ui.right(l, key.cut_right(w), 12.0, 400, c.dim);
        let dot = key.cut_right(14.0);
        ui.p.circle(dot.cx(), dot.cy() + 0.5, 3.5, col);
        key.cut_right(12.0);
    }
    ui.right(&speed(&st.cfg.bar, peak as f64), rect(r.x, r.y + 32.0, r.w - 14.0, 16.0), 10.5, 400, c.faint);

    let r = rows.next().unwrap();
    ui.card(r);
    let mut q = r.inset(16.0, 13.0);
    ui.text(said("This computer", "Этот компьютер"), q.cut_top(20.0), 13.0, 600, c.text);
    q.cut_top(8.0);
    let h = q.h / 4.0;
    for (l, v) in [
        (said("On for", "Работает без выключения"), smooth_core::i18n::span(st.up_for)),
        (said("Processes", "Процессов"), st.counts.0.to_string()),
        (said("Threads", "Потоков"), st.counts.1.to_string()),
        (said("Handles", "Дескрипторов"), st.counts.2.to_string()),
    ] {
        let mut t = q.cut_top(h);
        ui.right(&v, t.cut_right(110.0), 12.5, 600, c.text);
        ui.text(l, t, 12.5, 400, c.dim);
    }
}
/// The part of a chart there are readings for. Sixty fill it; before the first one there was not nothing, nobody looked.
fn so_far(r: Rect, n: usize) -> Rect {
    let w = r.w * (n.clamp(1, 60) - 1) as f32 / 59.0;
    rect(r.right() - w, r.y, w, r.h)
}
/// A card with its title and value; returns where its chart goes.
fn head(ui: &mut Ui, r: Rect, title: &str, value: &str, sub: &str) -> Rect {
    let c = ui.c;
    ui.card(r);
    let mut t = rect(r.x + 16.0, r.y + 11.0, r.w - 32.0, 20.0);
    if !value.is_empty() {
        ui.right(value, rect(t.x, t.y - 1.0, t.w, 24.0), 19.0, 600, c.text);
        t.cut_right(76.0);
    }
    ui.text(title, t, 13.0, 600, c.text);
    ui.text(sub, rect(t.x, t.y + 20.0, t.w, 17.0), 11.5, 400, c.faint);
    let plot = rect(r.x + 14.0, r.y + 56.0, r.w - 28.0, r.h - 70.0);
    // Half and all of it.
    for y in [plot.y, plot.cy(), plot.bottom()] {
        ui.p.fill(rect(plot.x, y, plot.w, 1.0), 0.0, c.line);
    }
    plot
}

/// What an entry is called, and where its picture comes from.
fn entry(st: &State, e: &Entry) -> (String, String) {
    if let Place::Package(family, _) = &e.place {
        let app = st.apps.iter().find(|a| a.id.split('!').next() == Some(family));
        return app.map_or((e.name.clone(), String::new()), |a| (a.name.clone(), a.id.clone()));
    }
    // What the program is called, not the name it has in the registry, unless something else starts it.
    let own = st.apps.iter().find(|a| a.target.eq_ignore_ascii_case(&e.exe)).filter(|_| !runs_others(&e.exe)).map(|a| a.name.clone());
    (own.unwrap_or_else(|| e.name.clone()), e.exe.clone())
}
fn startup(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    for e in st.startup.iter().flatten() {
        let r = a.cut_top(56.0).inset(0.0, 3.0);
        let (n, picture) = entry(st, e);
        ui.toggle(r, 16.0, 14.0, e.on, &n, Act::Startup(e.place.clone(), !e.on));
        if !matches!(e.place, Place::Package(..)) {
            ui.out.spots.last_mut().unwrap().alt = Act::Open(What::Menu(Menu::File(e.exe.clone())));
        }
        if !ui.p.sees(r) {
            continue;
        }
        let mut q = r.inset(12.0, 0.0);
        q.cut_right(66.0);
        ui.picture(&if picture.is_empty() { IconRef::Glyph(g::APPS) } else { IconRef::App(picture) }, q.cut_left(28.0).center(26.0, 26.0));
        q.cut_left(12.0);
        ui.text(&n, rect(q.x, q.y + 6.0, q.w, 20.0), 13.0, 600, if e.on { c.text } else { c.dim });
        let from = match &e.place {
            Place::Package(..) => "Microsoft Store".to_string(),
            _ if e.for_all() => format!("{} · {}", said("For everybody, asks for an administrator", "Для всех пользователей, спросит права администратора"), e.exe),
            _ => e.exe.clone(),
        };
        ui.text(&from, rect(q.x, q.y + 26.0, q.w, 17.0), 11.5, 400, c.faint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn g(exe: &str, needed: bool) -> Group {
        Group { exe: exe.into(), all: vec![Proc { exe: exe.into(), needed, ..Default::default() }], ..Default::default() }
    }
    #[test]
    fn some_programs_cannot_be_ended_from_here() {
        let windows = std::env::var("SystemRoot").unwrap();
        let me = std::env::current_exe().unwrap();
        assert_eq!(keeper(&g(&me.to_string_lossy(), false)), Some(Keeper::Us));
        assert_eq!(keeper(&g(&format!("{windows}\\explorer.exe"), false)), Some(Keeper::Desktop));
        assert_eq!(keeper(&g(&format!("{windows}\\System32\\svchost.exe"), true)), Some(Keeper::Windows));
        assert_eq!(keeper(&g(r"C:\Apps\mail.exe", false)), None);
        // Another program of that name is not the desktop.
        assert_eq!(keeper(&g(r"C:\Apps\explorer.exe", false)), None);
    }
    #[test]
    fn a_chart_grows_from_the_right() {
        let all = rect(10.0, 0.0, 118.0, 50.0);
        assert_eq!(so_far(all, 60), all);
        assert_eq!(so_far(all, 11), rect(108.0, 0.0, 20.0, 50.0));
        assert_eq!((so_far(all, 0).w, so_far(all, 1).w), (0.0, 0.0));
    }
}
