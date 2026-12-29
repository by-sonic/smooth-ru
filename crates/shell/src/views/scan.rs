//! What a QR code in a picture says: first to be seen, and only opened by a click of its own.
use crate::said;
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_compose::{Align, TextStyle};
use smooth_core::i18n::tr;
use smooth_core::qr::{host, says, Says};
use smooth_core::rect;

const W: f32 = 420.0;
const PAD: (f32, f32) = (22.0, 20.0);
const HEAD: f32 = 24.0;
const MARK: f32 = 56.0;
const BUTTON: f32 = 38.0;
/// So much of a long text is shown. All of it is copied.
const LONGEST: f32 = 150.0;

/// How it is put to somebody: a sign, what it is about, and the words as they are.
struct Told {
    sign: char,
    kind: &'static str,
    title: String,
    words: String,
}
fn told(t: &str) -> Told {
    match says(t) {
        Says::Link(l) => {
            let sign = [("mailto:", g::MAIL, said("E-mail address", "Адрес почты")), ("tel:", g::CALL, said("Phone number", "Номер телефона"))];
            match sign.into_iter().find(|s| l.get(..s.0.len()).is_some_and(|b| b.eq_ignore_ascii_case(s.0))) {
                Some((begins, sign, kind)) => Told { sign, kind, title: l[begins.len()..].split('?').next().unwrap_or("").into(), words: String::new() },
                None => Told { sign: g::GLOBE, kind: said("Link", "Ссылка"), title: host(&l).into(), words: l },
            }
        }
        Says::Wifi { name, password } => {
            let words = if password.is_some() {
                said("The password can be copied. It is not shown here.", "Пароль можно скопировать, здесь он не показан.")
            } else {
                said("Open to everybody, without a password", "Открытая сеть, без пароля")
            };
            Told { sign: g::WIFI[4], kind: said("Wi-Fi network", "Сеть Wi-Fi"), title: name, words: words.into() }
        }
        Says::Key { of } => Told {
            sign: g::KEY,
            kind: said("Key for login codes", "Ключ для кодов входа"),
            title: if of.is_empty() { said("Login codes", "Коды входа").into() } else { of },
            words: said("Whoever has it can make your codes. Copy it only into your authenticator.", "С ним кто угодно сможет получать ваши коды. Копируйте его только в приложение для кодов.").into(),
        },
        Says::Text => Told { sign: g::TEXT, kind: said("Text", "Текст"), title: String::new(), words: t.trim().into() },
    }
}
/// What is copied, and whether nobody else should keep it.
pub fn copies(t: &str) -> Option<(String, bool)> {
    match says(t) {
        Says::Wifi { password, .. } => password.map(|p| (p, true)),
        Says::Key { .. } => Some((t.trim().into(), true)),
        Says::Link(l) => Some((["mailto:", "tel:"].iter().find_map(|s| l.strip_prefix(s)).unwrap_or(&l).into(), false)),
        Says::Text => Some((t.trim().into(), false)),
    }
}
/// What Enter does, and the large button.
pub fn first(s: &Scan) -> Act {
    match says(s.now()) {
        Says::Link(l) => Act::Url(l),
        _ if copies(s.now()).is_some() => Act::ScanCopy,
        _ => Act::Close,
    }
}

const SMALL: f32 = 12.5;
const LARGE: f32 = 14.0;
fn words_height(sh: &Shared, t: &Told) -> f32 {
    let (size, w) = if t.title.is_empty() { (LARGE, W - 2.0 * PAD.0) } else { (SMALL, W - 2.0 * PAD.0 - MARK - 16.0) };
    if t.words.is_empty() {
        0.0
    } else {
        sh.measure(&t.words, size, 400, Some(w)).1.ceil().min(LONGEST)
    }
}
fn middle(sh: &Shared, t: &Told) -> f32 {
    let words = words_height(sh, t);
    if t.title.is_empty() {
        words
    } else {
        MARK.max(24.0 + if words > 0.0 { 4.0 + words } else { 0.0 })
    }
}
pub fn size(st: &State, sh: &Shared) -> (f32, f32) {
    let Some(s) = &st.scan else { return (W, 200.0) };
    (W, PAD.1 + HEAD + 16.0 + middle(sh, &told(s.now())) + 18.0 + BUTTON + PAD.1)
}

pub fn draw(ui: &mut Ui) {
    let Some(s) = &ui.st.scan else { return };
    let (c, t) = (ui.c, told(s.now()));
    let mut a = ui.p.area().inset(PAD.0, PAD.1);
    let mut head = a.cut_top(HEAD);
    ui.icon_button(head.cut_right(24.0), g::CLOSE, tr("Close"), Act::Close);
    if s.all.len() > 1 {
        head.cut_right(8.0);
        ui.icon_button(head.cut_right(24.0), g::RIGHT, tr("Next"), Act::ScanNext(1));
        let of = format!("{} / {}", s.at + 1, s.all.len());
        ui.center(&of, head.cut_right(ui.p.measure(&of, 12.0, 600) + 10.0), 12.0, 600, c.dim);
        ui.icon_button(head.cut_right(24.0), g::LEFT, tr("Previous"), Act::ScanNext(-1));
    }
    ui.p.icon(g::QR, head.cut_left(18.0), 14.0, c.dim);
    head.cut_left(8.0);
    ui.text(t.kind, head, 13.0, 400, c.dim);
    a.cut_top(16.0);

    let mut m = a.cut_top(middle(ui.p.shared(), &t));
    let high = words_height(ui.p.shared(), &t);
    let link = matches!(says(s.now()), Says::Link(_));
    if t.title.is_empty() {
        ui.p.clip(m);
        ui.p.verbatim(|| ui.p.text(&t.words, m, TextStyle { size: LARGE, weight: 400, align: Align::Left, color: c.text, wrap: true }));
        ui.p.unclip();
    } else {
        let mark = m.cut_left(MARK).center(MARK, MARK);
        ui.plate(mark, 16.0, c.track);
        ui.p.icon(t.sign, mark, 22.0, c.accent);
        m.cut_left(16.0);
        let whole = 24.0 + if high > 0.0 { 4.0 + high } else { 0.0 };
        let mut m = rect(m.x, m.cy() - whole / 2.0, m.w, whole);
        let title = m.cut_top(24.0);
        ui.p.verbatim(|| ui.text(&t.title, title, 17.0, 600, c.text));
        if high > 0.0 {
            m.cut_top(4.0);
            ui.p.clip(m);
            ui.p.verbatim(|| ui.p.text(&t.words, m, TextStyle { size: SMALL, weight: 400, align: Align::Left, color: if link { c.accent } else { c.dim }, wrap: true }));
            ui.p.unclip();
        }
    }

    let mut row = a.cut_bottom(BUTTON);
    let copy = match says(s.now()) {
        _ if s.copied => tr("Copied"),
        Says::Wifi { .. } => said("Copy the password", "Копировать пароль"),
        _ => tr("Copy"),
    };
    let glyph = if s.copied { g::CHECK } else { g::COPY };
    let copies = copies(s.now()).is_some();
    if link {
        let open = row.cut_left((row.w - 10.0) * 0.6);
        ui.button(open, Some(t.sign), tr("Open"), Kind::Primary, first(s));
        row.cut_left(10.0);
        ui.button(row, Some(glyph), copy, Kind::Normal, Act::ScanCopy);
    } else if copies {
        ui.button(row, Some(glyph), copy, if s.copied { Kind::Normal } else { Kind::Primary }, Act::ScanCopy);
    } else {
        ui.button(row, None, tr("Close"), Kind::Normal, Act::Close);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn secrets_are_neither_shown_nor_kept() {
        let (key, net) = ("otpauth://totp/Shop:ann?secret=JBSWY3DP", "WIFI:T:WPA;S:Home;P:hunter2;;");
        for (t, secret) in [(key, "JBSWY3DP"), (net, "hunter2")] {
            let shown = told(t);
            assert!(!format!("{}{}{}", shown.kind, shown.title, shown.words).contains(secret));
            assert!(copies(t).is_some_and(|c| c.0.contains(secret) && c.1), "{t}");
        }
        assert_eq!(copies("WIFI:T:nopass;S:Free;;"), None);
        assert_eq!(copies("https://a.example"), Some(("https://a.example".into(), false)));
        assert_eq!(copies("tel:+1555010000"), Some(("+1555010000".into(), false)));
    }
    #[test]
    fn enter_opens_only_what_can_be_opened() {
        let act = |t: &str| first(&Scan { all: vec![t.into()], at: 0, copied: false });
        assert!(matches!(act("https://a.example"), Act::Url(u) if u == "https://a.example"));
        assert!(matches!(act("file:///C:/x.exe"), Act::ScanCopy));
        assert!(matches!(act("WIFI:T:nopass;S:Free;;"), Act::Close));
    }
}
