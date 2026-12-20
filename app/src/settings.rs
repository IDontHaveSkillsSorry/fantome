//! Fenêtre de réglages : une vraie fenêtre, avec un aperçu de la barre qui suit chaque choix.
use super::*;
use crate::config::{Config, Look, KINDS, SLOTS};
use crate::files;
use std::path::Path;
use windows::Win32::UI::HiDpi::GetDpiForWindow;

const W: f32 = 800.0;
const H: f32 = 660.0;
/// Colonne de gauche, début et largeur du contenu.
const NAV: f32 = 188.0;
const X: f32 = NAV + 24.0;
const CW: f32 = W - X - 24.0;
const BG: Rgba = [0.059, 0.059, 0.063, 1.0];
const SIDE: Rgba = [0.078, 0.078, 0.082, 1.0];
const SOFT: Rgba = [0.616, 0.616, 0.639, 1.0];
const ACCENTS: [&str; 8] = ["#ffffff", "#e8ff59", "#f59a23", "#ff7d9c", "#ff6b5e", "#7cc7ff", "#7ee0a1", "#c3a6ff"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Tab { Look, Icons, Widgets, Menu, Bar, Lock, General }
const TABS: [(Tab, &str, char); 7] = [
    (Tab::Look, "Apparence", '\u{e6c8}'), (Tab::Icons, "Icônes", '\u{ec5e}'), (Tab::Widgets, "Widgets", '\u{e464}'),
    (Tab::Menu, "Menus", '\u{e5da}'), (Tab::Bar, "Barre Windows", '\u{e692}'),
    (Tab::Lock, "Verrouillage", '\u{e2fa}'), (Tab::General, "Général", '\u{e434}'),
];

#[derive(Clone, PartialEq, Debug)]
enum Set { Tab(Tab), Close, Style(u8), Back(u8), Size(u8), Accent(usize), Hue, Pack(u8), Tint(u8), Glyph(usize, u8), On(usize), Side(usize, bool), Up(usize), Down(usize), City, Viz, Second, Dock, Effect(u8), Force(u8), Auto, Reset, Quit,
    Slot(usize), Image, NoImage, Restart, BarBack(u8), Shade, Hide, Unit(bool), LockOn, LockOwn(bool), LockPick, LockKind(usize), LockNow, LockWindows, LockGrab(usize), LockForm(u8), LockSize(u8), LockBack(u8), Click(bool), MBack(u8), Corner(u8), MSize(u8), Slide, Export, Import }
struct Spot { x: f32, y: f32, w: f32, h: f32, act: Set }
pub(super) struct Win { hwnd: HWND, scale: f32, dib: Option<Dib>, spots: Vec<Spot>, hover: Option<Set>, /** Début et largeur de la glissière tenue. */ held: Option<(f32, f32)>, icon: HICON,
    /** Widget du verrouillage tenu à la souris, et où on l'a pris (en part de l'aperçu). */ grab: Option<(usize, f32, f32)> }

/// Aperçu de l'écran de verrouillage : x, y, largeur, hauteur.
fn lock_view() -> (f32, f32, f32, f32) { (X, 94.0, CW, (CW / Ui::lock_ratio()).min(340.0)) }

/// Le petit fantôme de la barre des tâches.
fn badge(p: &Painter) -> HICON {
    unsafe {
        let Ok(d) = Dib::new(48, 48) else { return HICON::default() };
        if p.begin(&d, 1.0).is_err() { return HICON::default(); }
        p.pack.set(1);
        p.icon('\u{e62a}', 0.0, 0.0, 48.0, 48.0, 44.0, TEXT);
        p.pack.set(0);
        p.end();
        let color = CreateBitmap(48, 48, 1, 32, Some(d.bits as _));
        let mask = CreateBitmap(48, 48, 1, 1, Some([0u8; 48 * 6].as_ptr() as _));
        let h = CreateIconIndirect(&ICONINFO { fIcon: true.into(), hbmMask: mask, hbmColor: color, ..Default::default() }).unwrap_or_default();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        h
    }
}

impl Ui {
    /// Ouvre la fenêtre au milieu de l'écran de `bar`, ou la ramène devant.
    pub(super) fn open_settings(&mut self, bar: Bar) {
        self.city_bad = false;
        self.auto = autostart(None);
        unsafe {
            if self.win.is_none() {
                let scale = bar.dpi as f32 / 96.0;
                let mut m = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(MonitorFromRect(&bar.rect, MONITOR_DEFAULTTONEAREST), &mut m);
                let a = m.rcWork;
                // Petit écran : la fenêtre rétrécit plutôt que de déborder.
                let scale = scale.min((a.right - a.left - 20) as f32 / W).min((a.bottom - a.top - 20) as f32 / H);
                let (w, h) = ((W * scale).round() as i32, (H * scale).round() as i32);
                let Ok(hwnd) = CreateWindowExW(WS_EX_APPWINDOW, w!("FantomeReglages"), w!("Réglages de Fantôme"), WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX, (a.left + a.right - w) / 2, (a.top + a.bottom - h) / 2, w, h, None, None, None, None) else { return };
                let set = |a: DWMWINDOWATTRIBUTE, v: i32| { let _ = DwmSetWindowAttribute(hwnd, a, &v as *const _ as _, 4); };
                set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
                set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0);
                set(DWMWA_BORDER_COLOR, 0x2c2a2a);
                let icon = badge(&self.p);
                for k in [ICON_SMALL, ICON_BIG] { SendMessageW(hwnd, WM_SETICON, Some(WPARAM(k as usize)), Some(LPARAM(icon.0 as isize))); }
                self.win = Some(Win { hwnd, scale, dib: None, spots: vec![], hover: None, held: None, icon, grab: None });
            }
            self.draw_win();
            if let Some(w) = &self.win {
                let _ = ShowWindow(w.hwnd, if IsIconic(w.hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
                let _ = SetForegroundWindow(w.hwnd);
            }
        }
    }

    pub(super) fn close_settings(&mut self) {
        self.edit = None;
        if let Some(w) = self.win.take() { unsafe { let _ = DestroyWindow(w.hwnd); let _ = DestroyIcon(w.icon); } }
    }

    pub(super) fn draw_win(&mut self) {
        let Some(mut win) = self.win.take() else { return };
        let px = |v: f32| (v * win.scale).round() as i32;
        // Le panneau entier se mesure par un dessin à blanc : avant de commencer celui de la fenêtre.
        if self.tab == Tab::Lock { let s = self.s.clone(); let d = s.lock(); self.lock_dims = self.lock_measure(&d); }
        if let Ok(dib) = Dib::new(px(W), px(H)) {
            if self.p.begin(&dib, win.scale).is_ok() {
                self.sheet(&mut win);
                self.plain();
                self.p.end();
            }
            win.dib = Some(dib);
            unsafe { let _ = InvalidateRect(Some(win.hwnd), None, false); }
        }
        self.win = Some(win);
    }

    /// Aperçu : les widgets tels qu'ils sont sur la barre, avec les vraies mesures.
    fn sample(&self, d: &Data, x: f32, y: f32, w: f32) {
        let p = &self.p;
        p.fade(x, y, w, 72.0, 8.0, [0.20, 0.215, 0.235, 1.0], [0.11, 0.115, 0.125, 1.0]);
        p.outline(x + 0.5, y + 0.5, w - 1.0, 71.0, 7.5, 1.0, white(0.07));
        let (z, gap) = (self.grow(), if self.cfg.look.back > 0 { 8.0 } else { 4.0 });
        let mut list: Vec<Kind> = self.cfg.widgets.iter().filter(|w| w.on && w.kind != Kind::Musique && self.alive(w.kind, d)).map(|w| w.kind).collect();
        let total = |l: &[Kind]| l.iter().map(|k| self.width(*k, false, 60.0, d) * z + gap).sum::<f32>() - gap;
        while list.len() > 1 && total(&list) > w - 24.0 { list.pop(); }
        if list.is_empty() { p.text("Aucun widget allumé", x, y, w, 72.0, 13.0, 400, SOFT, Align::Center); return; }
        self.dress();
        let mut at = x + (w - total(&list)) / 2.0;
        for k in list {
            let base = self.width(k, false, 60.0, d);
            let cx = at + base * z / 2.0;
            p.zoom(cx, 24.0, z, 0.0, y + 12.0);
            self.draw_widget(k, cx - base / 2.0, base, false, d, None, None, 0.0, &mut vec![]);
            p.unzoom();
            at += base * z + gap;
        }
        self.plain();
    }

    fn sheet(&self, win: &mut Win) {
        let shared = self.s.clone();
        let d = shared.lock();
        let p = &self.p;
        let hover = win.hover.clone();
        win.spots.clear();
        let spots = RefCell::new(&mut win.spots);
        let spot = |x: f32, y: f32, w: f32, h: f32, act: Set| spots.borrow_mut().push(Spot { x, y, w, h, act });
        let over = |a: &Set| hover.as_ref() == Some(a);
        let look = self.cfg.look;
        let accent = self.accent();

        p.rect(0.0, 0.0, W, H, 0.0, BG);
        p.rect(0.0, 0.0, NAV, H, 0.0, SIDE);
        p.rect(NAV - 1.0, 0.0, 1.0, H, 0.0, white(0.07));
        p.pack.set(1);
        p.icon('\u{e62a}', 14.0, 18.0, 24.0, 24.0, 19.0, TEXT);
        p.pack.set(0);
        p.text("Fantôme", 44.0, 18.0, 120.0, 24.0, 15.0, 600, TEXT, Align::Left);
        for (i, (t, name, g)) in TABS.into_iter().enumerate() {
            let (y, on, a) = (62.0 + i as f32 * 36.0, self.tab == t, Set::Tab(t));
            if on || over(&a) { p.rect(10.0, y, NAV - 21.0, 32.0, 6.0, white(if on { 0.1 } else { 0.05 })); }
            p.icon(g, 16.0, y, 22.0, 32.0, 17.0, if on { TEXT } else { SOFT });
            p.text(name, 46.0, y, 130.0, 32.0, 13.0, if on { 500 } else { 400 }, if on { TEXT } else { SOFT }, Align::Left);
            spot(10.0, y, NAV - 21.0, 34.0, a);
        }
        let name = TABS.iter().find(|t| t.0 == self.tab).map(|t| t.1).unwrap_or("");
        p.text(name, X, 18.0, 300.0, 26.0, 18.0, 600, TEXT, Align::Left);
        if over(&Set::Close) { p.rect(W - 44.0, 14.0, 30.0, 30.0, 6.0, white(0.12)); }
        p.icon('\u{e4f6}', W - 44.0, 14.0, 30.0, 30.0, 15.0, if over(&Set::Close) { TEXT } else { SOFT });
        spot(W - 48.0, 10.0, 38.0, 38.0, Set::Close);

        let label = |t: &str, y: f32| p.text(t, X, y, 240.0, 34.0, 13.0, 400, TEXT, Align::Left);
        let head = |t: &str, y: f32| p.text(t, X, y, CW, 18.0, 12.0, 500, SOFT, Align::Left);
        let line = |y: f32| p.rect(X, y, CW, 1.0, 0.0, white(0.07));
        let switch = |y: f32, on: bool, act: Set| {
            let x = W - 24.0 - 36.0;
            p.rect(x, y + 7.0, 36.0, 20.0, 10.0, if on { accent } else { white(if over(&act) { 0.24 } else { 0.16 }) });
            p.rect(if on { x + 18.0 } else { x + 2.0 }, y + 9.0, 16.0, 16.0, 8.0, if on { INK } else { TEXT });
            spot(x - 8.0, y, 52.0, 34.0, act);
        };
        // Choix exclusif en plusieurs segments, calé à droite.
        let segments = |right: f32, y: f32, each: f32, names: &[&str], sel: usize, act: &dyn Fn(usize) -> Set| {
            let x = right - each * names.len() as f32 - 4.0;
            p.rect(x, y, each * names.len() as f32 + 4.0, 32.0, 7.0, white(0.06));
            for (i, n) in names.iter().enumerate() {
                let (sx, a) = (x + 2.0 + each * i as f32, act(i));
                if i == sel { p.rect(sx, y + 2.0, each, 28.0, 5.0, white(0.15)); } else if over(&a) { p.rect(sx, y + 2.0, each, 28.0, 5.0, white(0.06)); }
                p.text(n, sx, y + 2.0, each, 28.0, 12.0, 500, if i == sel { TEXT } else { SOFT }, Align::Center);
                spot(sx, y, each, 32.0, a);
            }
        };
        // Carte illustrée : rend le coin où dessiner.
        let card = |i: usize, n: usize, y: f32, h: f32, name: &str, on: bool, act: Set| {
            let w = (CW - 8.0 * (n - 1) as f32) / n as f32;
            let x = X + i as f32 * (w + 8.0);
            p.rect(x, y, w, h, 8.0, white(if on { 0.09 } else if over(&act) { 0.07 } else { 0.04 }));
            if on { p.outline(x + 0.75, y + 0.75, w - 1.5, h - 1.5, 7.5, 1.5, accent); }
            p.text(name, x, y + h - 28.0, w, 20.0, 12.0, 500, if on { TEXT } else { SOFT }, Align::Center);
            spot(x, y, w, h, act);
            (x, w)
        };
        let button = |x: f32, y: f32, w: f32, t: &str, act: Set| {
            p.rect(x, y, w, 34.0, 6.0, white(if over(&act) { 0.14 } else { 0.08 }));
            p.text(t, x, y, w, 34.0, 13.0, 500, TEXT, Align::Center);
            spot(x, y, w, 34.0, act);
        };
        let right = W - 24.0;

        if matches!(self.tab, Tab::Look | Tab::Icons | Tab::Widgets) { self.sample(&d, X, 60.0, CW); }
        match self.tab {
            Tab::Look => {
                head("Style des widgets", 148.0);
                let v = d.ram.0 as f32 / d.ram.1.max(1) as f32;
                let past = super::past(Kind::Ram, &d).unwrap_or_default();
                for (i, n) in ["Anneau", "Barre", "Courbe", "Pastille", "Texte"].into_iter().enumerate() {
                    let (x, w) = card(i, 5, 172.0, 88.0, n, look.style as usize == i, Set::Style(i as u8));
                    let base = if i == 4 { 74.0 } else { 108.0 };
                    let cx = x + w / 2.0;
                    self.dress();
                    p.zoom(cx, 24.0, 0.9, 0.0, 180.0);
                    self.gauge(i as u8, Kind::Ram, cx - base / 2.0, base, false, self.choice(Kind::Ram), v, &format!("{} Go", comma(gb(d.ram.0), 1)), "RAM", &past);
                    p.unzoom();
                    self.plain();
                }
                label("Fond", 278.0);
                segments(right, 279.0, 92.0, &["Aucun", "Verre", "Contour"], look.back as usize, &|i| Set::Back(i as u8));
                label("Taille", 322.0);
                segments(right, 323.0, 92.0, &["Petite", "Normale", "Grande"], look.size as usize, &|i| Set::Size(i as u8));
                line(368.0);
                label("Couleur", 380.0);
                for (i, c) in ACCENTS.iter().enumerate() {
                    let x = right - 24.0 - (ACCENTS.len() - 1 - i) as f32 * 34.0;
                    p.rect(x + 1.0, 386.0, 22.0, 22.0, 11.0, hex(c));
                    if *c == self.cfg.accent { p.outline(x - 2.25, 382.75, 28.5, 28.5, 14.25, 1.5, TEXT); } else if over(&Set::Accent(i)) { p.outline(x - 2.25, 382.75, 28.5, 28.5, 14.25, 1.5, white(0.3)); }
                    spot(x - 5.0, 380.0, 34.0, 34.0, Set::Accent(i));
                }
                label("Ta propre couleur", 424.0);
                let (hx, hw) = (right - 276.0, 276.0);
                for k in 0..92 { p.rect(hx + k as f32 * 3.0, 437.0, 3.4, 8.0, if k == 0 || k == 91 { 1.7 } else { 0.0 }, hex(&from_hue(k as f32 / 92.0))); }
                let own = !ACCENTS.contains(&self.cfg.accent.as_str());
                let at = hx + hw * hue(accent);
                if own || win_held(&hover) { p.rect(at - 9.0, 432.0, 18.0, 18.0, 9.0, TEXT); p.rect(at - 6.5, 434.5, 13.0, 13.0, 6.5, accent); }
                spot(hx, 424.0, hw, 34.0, Set::Hue);
                line(470.0);
                button(X, 486.0, 230.0, "Remettre l'allure d'origine", Set::Reset);
            }
            Tab::Icons => {
                head("Famille", 148.0);
                for (i, n) in ["Ligne", "Pleine", "Deux tons", "Windows 11"].into_iter().enumerate() {
                    let (x, w) = card(i, 4, 172.0, 88.0, n, look.pack as usize == i, Set::Pack(i as u8));
                    self.dress();
                    p.pack.set(i as u8);
                    for (j, g) in [IC_RAM, IC_WIFI, IC_GAME, '\u{e472}'].into_iter().enumerate() {
                        let k = [Kind::Ram, Kind::Reseau, Kind::Jeu, Kind::Meteo][j];
                        p.icon(g, x + w / 2.0 - 56.0 + 28.0 * j as f32, 184.0, 28.0, 36.0, 21.0, self.tint(k).0);
                    }
                    self.plain();
                }
                label("Couleur des icônes", 276.0);
                segments(right, 277.0, 92.0, &["Blanches", "Ma couleur", "Multicolores"], look.tint as usize, &|i| Set::Tint(i as u8));
                line(322.0);
                head("Dessin de chaque widget", 338.0);
                // Les widgets, chacun avec son dessin actuel : on en choisit un, puis son dessin en dessous.
                let n = SLOTS.len();
                let cw = (CW - 6.0 * (n - 1) as f32) / n as f32;
                let tile = |x: f32, y: f32, w: f32, h: f32, k: Kind, g: char, own: bool, on: bool, a: Set| {
                    p.rect(x, y, w, h, 7.0, white(if on { 0.1 } else if over(&a) { 0.08 } else { 0.04 }));
                    if on { p.outline(x + 0.75, y + 0.75, w - 1.5, h - 1.5, 6.5, 1.5, accent); }
                    match self.custom(k).filter(|_| own) {
                        Some(px) => p.image(px, files::SIDE, x + w / 2.0 - 12.0, y + h / 2.0 - 12.0, 24.0, 24.0, 6.0, 1.0),
                        None => { self.dress(); p.icon(g, x, y, w, h, 20.0, self.tint(k).0); self.plain(); }
                    }
                    spot(x, y, w, h, a);
                };
                for (i, k) in SLOTS.into_iter().enumerate() {
                    tile(X + i as f32 * (cw + 6.0), 362.0, cw, 46.0, k, self.choice(k), true, self.slot == i, Set::Slot(i));
                }
                let k = SLOTS[self.slot.min(n - 1)];
                p.text(k.label(), X, 424.0, 240.0, 34.0, 15.0, 600, TEXT, Align::Left);
                let own = self.custom(k).is_some();
                if own { button(right - 100.0, 424.0, 100.0, "Retirer", Set::NoImage); }
                button(right - if own { 260.0 } else { 150.0 }, 424.0, 150.0, if own { "Autre image…" } else { "Mon image…" }, Set::Image);
                let gw = (CW - 6.0 * 7.0) / 8.0;
                for (j, g) in GLYPHS[self.slot.min(n - 1)].into_iter().enumerate() {
                    let on = !own && look.glyphs[self.slot.min(n - 1)] as usize == j;
                    tile(X + j as f32 * (gw + 6.0), 470.0, gw, 46.0, k, g, false, on, Set::Glyph(self.slot.min(n - 1), j as u8));
                }
                let hint = if own { "Ton image remplace le dessin. Clique sur un dessin pour la garder de côté, ou retire-la." }
                    else if matches!(k, Kind::Batterie | Kind::Son) { "Le premier dessin change avec le niveau. Ton image : PNG, JPG ou ICO, de préférence carrée." }
                    else { "Ton image : PNG, JPG ou ICO, de préférence carrée. Elle est recadrée au centre." };
                p.text(hint, X, 530.0, CW, 18.0, 12.0, 400, SOFT, Align::Left);
                p.text("Le dessin de la météo suit le temps qu'il fait. Celui de la musique est la pochette du morceau.", X, 550.0, CW, 18.0, 12.0, 400, SOFT, Align::Left);
                if let Some(t) = &self.note { p.text(t, X, 580.0, CW, 18.0, 12.0, 500, TEXT, Align::Left); }
            }
            Tab::Widgets => {
                for (i, wd) in self.cfg.widgets.iter().enumerate() {
                    let y = 144.0 + i as f32 * 34.0;
                    p.text(wd.kind.label(), X, y, 180.0, 34.0, 13.0, 400, if wd.on { TEXT } else { SOFT }, Align::Left);
                    if !self.alive(wd.kind, &d) && matches!(wd.kind, Kind::Batterie | Kind::Son | Kind::Disque) {
                        p.text(if wd.kind == Kind::Batterie { "aucune sur ce PC" } else { "rien à lire" }, X + 96.0, y, 140.0, 34.0, 12.0, 400, SOFT, Align::Left);
                    }
                    if wd.on {
                        for (j, (a, ok, turn)) in [(Set::Up(i), self.before(i).is_some(), false), (Set::Down(i), self.after(i).is_some(), true)].into_iter().enumerate() {
                            if !ok { continue; }
                            let x = right - 306.0 + j as f32 * 32.0;
                            if over(&a) { p.rect(x, y + 2.0, 30.0, 30.0, 6.0, white(0.1)); }
                            p.icon(if turn { '\u{e136}' } else { IC_UP }, x, y + 2.0, 30.0, 30.0, 14.0, if over(&a) { TEXT } else { SOFT });
                            spot(x, y, 32.0, 34.0, a);
                        }
                        segments(right - 60.0, y + 1.0, 80.0, &["Gauche", "Droite"], if wd.left { 0 } else { 1 }, &|s| Set::Side(i, s == 0));
                    }
                    switch(y, wd.on, Set::On(i));
                }
                line(524.0);
                label("Vagues de son quand une musique joue", 532.0);
                switch(532.0, look.viz, Set::Viz);
                label("Ville de la météo", 572.0);
                let bx = right - 220.0;
                p.rect(bx, 573.0, 220.0, 32.0, 6.0, white(if over(&Set::City) { 0.12 } else { 0.07 }));
                match &self.edit {
                    Some(t) => {
                        p.outline(bx + 0.75, 573.75, 218.5, 30.5, 6.0, 1.5, accent);
                        if t.is_empty() { p.text("Tape une ville puis Entrée", bx + 14.0, 573.0, 200.0, 32.0, 12.0, 400, SOFT, Align::Left); } else { p.text(t, bx + 10.0, 573.0, 200.0, 32.0, 13.0, 500, TEXT, Align::Left); }
                        p.rect(bx + 10.0 + p.measure(t, 13.0, 500).min(198.0), 582.0, 1.5, 14.0, 0.0, TEXT);
                    }
                    None => p.text(if self.city_busy { "Recherche…" } else if self.city_bad { "Ville introuvable" } else { &self.cfg.city.name }, bx + 10.0, 573.0, 200.0, 32.0, 13.0, 500, TEXT, Align::Left),
                }
                spot(bx, 572.0, 220.0, 34.0, Set::City);
                label("Températures en", 612.0);
                segments(right, 613.0, 60.0, &["°C", "°F"], self.cfg.fahrenheit as usize, &|i| Set::Unit(i == 1));
            }
            Tab::Menu => {
                let m = self.cfg.menu;
                // Aperçu : un panneau tel qu'il s'ouvrira, avec la vraie mémoire.
                let (bx, by, bw, bh) = (X, 60.0, CW, 176.0);
                p.fade(bx, by, bw, bh, 8.0, [0.20, 0.215, 0.235, 1.0], [0.11, 0.115, 0.125, 1.0]);
                p.outline(bx + 0.5, by + 0.5, bw - 1.0, bh - 1.0, 7.5, 1.0, white(0.07));
                let (pw, ph, k) = (250.0, 132.0, [0.9, 1.0, 1.12][m.size.min(2) as usize]);
                p.zoom(0.0, 0.0, k, bx + bw / 2.0 - k * pw / 2.0, by + bh / 2.0 - k * ph / 2.0);
                self.panel_back(pw, ph, None);
                p.text("Mémoire", 14.0, 12.0, 160.0, 18.0, 12.0, 500, DIM, Align::Left);
                let used = comma(gb(d.ram.0), 1);
                let n = p.measure(&used, 30.0, 600);
                p.text(&used, 14.0, 32.0, n + 4.0, 38.0, 30.0, 600, TEXT, Align::Left);
                p.text(&format!("Go sur {}", comma(gb(d.ram.1), 1)), 20.0 + n, 46.0, 120.0, 18.0, 12.0, 400, DIM, Align::Left);
                p.rect(14.0, 80.0, pw - 28.0, 40.0, 6.0, white(0.05));
                p.graph(14.0, 82.0, pw - 28.0, 38.0, &d.hist.ram.iter().copied().collect::<Vec<_>>(), accent);
                p.unzoom();
                label("S'ouvrent", 252.0);
                segments(right, 253.0, 100.0, &["Au survol", "Au clic"], m.click as usize, &|i| Set::Click(i == 1));
                label("Fond", 296.0);
                segments(right, 297.0, 92.0, &["Verre", "Sombre", "Teinté"], m.back as usize, &|i| Set::MBack(i as u8));
                label("Coins", 340.0);
                segments(right, 341.0, 92.0, &["Carrés", "Légers", "Arrondis"], m.corner as usize, &|i| Set::Corner(i as u8));
                label("Taille", 384.0);
                segments(right, 385.0, 92.0, &["Petits", "Normaux", "Grands"], m.size as usize, &|i| Set::MSize(i as u8));
                label("Glissent en s'ouvrant", 428.0);
                switch(428.0, m.slide, Set::Slide);
                line(474.0);
                let tips = if m.click { ["Au clic, le panneau reste ouvert jusqu'à ce que tu cliques ailleurs.", "La musique s'ouvre aussi en panneau ; son bouton pochette montre le lecteur."] }
                    else { ["Au survol, le panneau s'ouvre quand la souris s'arrête sur un widget.", "Un clic sur la musique montre le lecteur."] };
                for (i, t) in tips.into_iter().chain(["Teinté reprend la couleur choisie dans Apparence."]).enumerate() { p.text(t, X, 488.0 + i as f32 * 20.0, CW, 18.0, 12.0, 400, SOFT, Align::Left); }
            }
            Tab::Bar => {
                head("Fond de la barre", 60.0);
                let now = if self.cfg.clear { 1 + self.cfg.bar_back.min(2) as usize } else { 0 };
                for (i, n) in ["Windows", "Transparente", "Floutée", "Sombre"].into_iter().enumerate() {
                    let (x, w) = card(i, 4, 84.0, 100.0, n, now == i, Set::BarBack(i as u8));
                    // Un bout de fond d'écran, et la barre posée dessus.
                    let (wx, wy, ww) = (x + 12.0, 96.0, w - 24.0);
                    p.fade(wx, wy, ww, 48.0, 5.0, [0.33, 0.47, 0.86, 1.0], [0.93, 0.62, 0.42, 1.0]);
                    match i {
                        0 => p.rect(wx, wy + 32.0, ww, 16.0, 0.0, [0.125, 0.125, 0.14, 1.0]),
                        2 => { p.rect(wx, wy + 32.0, ww, 16.0, 0.0, [0.55, 0.55, 0.62, 0.55]); p.rect(wx, wy + 32.0, ww, 16.0, 0.0, [0.05, 0.05, 0.06, 0.25]); }
                        3 => p.rect(wx, wy + 32.0, ww, 16.0, 0.0, [0.07, 0.07, 0.08, 0.78]),
                        _ => {}
                    }
                    for j in 0..4 { p.rect(wx + ww / 2.0 - 26.0 + j as f32 * 14.0, wy + 36.0, 9.0, 9.0, 2.5, white(0.92)); }
                }
                label("Sombre sous une fenêtre agrandie", 196.0);
                switch(196.0, self.cfg.clear && self.cfg.shade, Set::Shade);
                label("Masquer la barre", 236.0);
                switch(236.0, crate::bars::autohide(), Set::Hide);
                label("Icônes animées au survol", 276.0);
                switch(276.0, self.cfg.dock, Set::Dock);
                line(320.0);
                head("Effet au survol", 334.0);
                for (i, n) in ["Loupe", "Icône seule", "Saut"].into_iter().enumerate() {
                    let on = self.cfg.dock && self.cfg.effect as usize == i;
                    let (x, w) = card(i, 3, 358.0, 104.0, n, on, Set::Effect(i as u8));
                    // Cinq icônes, la souris sur celle du milieu.
                    let f = [0.5, 1.0, 1.4][self.cfg.force as usize];
                    for j in 0..5 {
                        let near = [0.12, 0.6, 1.0, 0.6, 0.12][j];
                        let (g, up) = match i { 0 => (near * 0.5 * f, near * 4.0 * f), 1 => (if j == 2 { 0.5 * f } else { 0.0 }, if j == 2 { 4.0 * f } else { 0.0 }), _ => (0.0, if j == 2 { 9.0 * f } else { 0.0 }) };
                        let s = 15.0 * (1.0 + g);
                        let cx = x + w / 2.0 + (j as f32 - 2.0) * 25.0;
                        p.rect(cx - s / 2.0, 400.0 - s / 2.0 - up, s, s, s * 0.27, if j == 2 { if on { accent } else { TEXT } } else { white(0.35) });
                    }
                }
                label("Force", 476.0);
                segments(right, 477.0, 92.0, &["Discrète", "Normale", "Forte"], self.cfg.force as usize, &|i| Set::Force(i as u8));
                line(522.0);
                if self.clear.as_ref().is_some_and(|l| l.refused()) {
                    let warn = [0.96, 0.69, 0.33, 1.0];
                    p.rect(X, 536.0, CW, 108.0, 8.0, [0.96, 0.69, 0.33, 0.08]);
                    p.text("Les icônes Windows ne bougent pas pour l'instant.", X + 16.0, 546.0, CW - 32.0, 20.0, 13.0, 600, warn, Align::Left);
                    p.text("Un ancien module Fantôme est resté dans l'Explorateur et Windows n'en accepte qu'un.", X + 16.0, 568.0, CW - 32.0, 18.0, 12.0, 400, TEXT, Align::Left);
                    p.text("Redémarrer l'Explorateur règle ça : la barre clignote et tes fenêtres de dossiers se ferment.", X + 16.0, 586.0, CW - 32.0, 18.0, 12.0, 400, SOFT, Align::Left);
                    button(X + 16.0, 604.0, 220.0, "Redémarrer l'Explorateur", Set::Restart);
                } else {
                    for (i, t) in ["Ces effets chargent un petit module dans l'Explorateur Windows.", "Pour jouer sans lui, choisis le fond Windows et coupe les icônes animées, puis redémarre le PC."].into_iter().enumerate() {
                        p.text(t, X, 536.0 + i as f32 * 20.0, CW, 18.0, 12.0, 400, SOFT, Align::Left);
                    }
                }
            }
            Tab::Lock => {
                label("Mes widgets sur l'écran de verrouillage", 52.0);
                switch(52.0, self.cfg.lock.on, Set::LockOn);
                // Aperçu : le fond, l'heure de Windows pour se repérer, et les widgets en direct, à déplacer.
                let (vx, vy, vw, vh) = lock_view();
                match &self.lock_thumb {
                    Some(t) => p.picture(unsafe { std::slice::from_raw_parts(t.px.as_ptr() as *const u8, t.px.len() * 4) }, t.w, t.h, vx, vy, vw, vh, 8.0, 1.0),
                    None => p.rect(vx, vy, vw, vh, 8.0, white(0.05)),
                }
                p.text("12:00", vx, vy + vh * 0.08, vw, vh * 0.16, vh * 0.13, 600, white(0.4), Align::Center);
                p.text("Heure de Windows", vx, vy + vh * 0.24, vw, 14.0, 10.0, 500, white(0.4), Align::Center);
                let s = vh / lock::UNIT_H;
                let shown = self.lock_shown(&d);
                let mut boxes = vec![];
                for (i, it) in &shown {
                    let Some(dim) = self.lock_dims.get(*i).copied() else { continue };
                    let k = s * Self::lock_k(it);
                    let (dw, dh) = (dim.0 * k, dim.1 * k);
                    let (x, y) = (vx + (it.x * vw).clamp(0.0, (vw - dw).max(0.0)), vy + (it.y * vh).clamp(0.0, (vh - dh).max(0.0)));
                    // Le repère de la fenêtre est en points : l'échelle de l'écran s'ajoute après.
                    p.zoom(0.0, 0.0, k, x, y);
                    self.lock_item(it, dim, &d);
                    p.unzoom();
                    boxes.push((*i, x, y, dw, dh));
                }
                for (i, x, y, dw, dh) in boxes.iter().rev() {
                    let a = Set::LockGrab(*i);
                    if self.lock_sel == Some(*i) { p.outline(x - 3.0, y - 3.0, dw + 6.0, dh + 6.0, 8.0, 2.0, accent); }
                    else if over(&a) { p.outline(x - 3.0, y - 3.0, dw + 6.0, dh + 6.0, 8.0, 1.5, white(0.5)); }
                    spot(*x, *y, *dw, *dh, a);
                }
                p.outline(vx + 0.5, vy + 0.5, vw - 1.0, vh - 1.0, 7.5, 1.0, white(0.1));
                let mut y = vy + vh + 12.0;
                p.text("Widgets", X, y, 200.0, 18.0, 12.0, 500, SOFT, Align::Left);
                p.text("Glisse-les sur l'aperçu, clique pour en régler un", X, y, CW, 18.0, 12.0, 400, SOFT, Align::Right);
                y += 22.0;
                let list: Vec<Kind> = KINDS.iter().map(|k| k.0).filter(|k| *k != Kind::Jeu).collect();
                let cw5 = (CW - 4.0 * 6.0) / 5.0;
                for (i, k) in list.iter().enumerate() {
                    let (x, cy) = (X + (i % 5) as f32 * (cw5 + 6.0), y + (i / 5) as f32 * 32.0);
                    let on = self.cfg.lock.items.iter().any(|it| it.kind == *k);
                    let a = Set::LockKind(*k as usize);
                    p.rect(x, cy, cw5, 26.0, 6.0, if on { white(0.1) } else { white(if over(&a) { 0.07 } else { 0.04 }) });
                    if on { p.outline(x + 0.75, cy + 0.75, cw5 - 1.5, 24.5, 5.5, 1.5, accent); }
                    p.text(k.label(), x, cy, cw5, 26.0, 11.5, 500, if on && self.alive(*k, &d) { TEXT } else { SOFT }, Align::Center);
                    spot(x, cy, cw5, 26.0, a);
                }
                y += 70.0;
                match self.lock_sel.and_then(|i| self.cfg.lock.items.get(i)) {
                    Some(it) => {
                        p.text(it.kind.label(), X, y, 150.0, 32.0, 13.0, 600, TEXT, Align::Left);
                        segments(right - 178.0, y, 74.0, &["Barre", "Carte", "Détails"], it.form as usize, &|i| Set::LockForm(i as u8));
                        segments(right, y, 56.0, &["Petit", "Moyen", "Grand"], it.size as usize, &|i| Set::LockSize(i as u8));
                    }
                    None => p.text("Clique un widget sur l'aperçu pour choisir sa forme et sa taille.", X, y, CW, 32.0, 12.0, 400, SOFT, Align::Left),
                }
                y += 42.0;
                segments(X + 2.0 * 104.0 + 4.0, y, 104.0, &["Fond d'écran", "Mon image"], self.cfg.lock.own as usize, &|i| Set::LockOwn(i == 1));
                if self.cfg.lock.own { button(X + 222.0, y - 1.0, 90.0, "Choisir…", Set::LockPick); }
                p.text("Cartes", right - 3.0 * 66.0 - 60.0, y, 52.0, 32.0, 12.0, 500, SOFT, Align::Right);
                segments(right, y, 66.0, &["Verre", "Sombre", "Aucun"], self.cfg.lock.back as usize, &|i| Set::LockBack(i as u8));
                y += 44.0;
                let mut bx = X;
                if self.cfg.lock.on { button(bx, y, 200.0, "Mettre à jour maintenant", Set::LockNow); bx += 212.0; }
                button(bx, y, 170.0, "Réglages Windows…", Set::LockWindows);
                let note = lock::NOTE.lock().map(|n| n.clone()).unwrap_or_default();
                let note = if note.is_empty() { "Refaite toutes les 10 min".to_string() } else { note };
                p.text(&note, bx + 182.0, y, right - bx - 182.0, 34.0, 11.5, 400, SOFT, Align::Left);
            }
            Tab::General => {
                label("Lancer avec Windows", 60.0);
                switch(60.0, self.auto, Set::Auto);
                label("Widgets aussi sur le deuxième écran", 100.0);
                switch(100.0, self.cfg.second, Set::Second);
                line(146.0);
                head("Mes réglages", 162.0);
                button(X, 186.0, 240.0, "Enregistrer dans un fichier…", Set::Export);
                button(X + 252.0, 186.0, 200.0, "Charger un fichier…", Set::Import);
                p.text("Pour les garder de côté, ou les passer à un autre PC. Tes images perso sont comprises.", X, 230.0, CW, 18.0, 12.0, 400, SOFT, Align::Left);
                if let Some(t) = &self.note { p.text(t, X, 252.0, CW, 18.0, 12.0, 500, TEXT, Align::Left); }
                line(288.0);
                button(X, 304.0, 180.0, "Quitter Fantôme", Set::Quit);
                p.text("La barre Windows redevient normale.", X + 196.0, 304.0, 300.0, 34.0, 12.0, 400, SOFT, Align::Left);
                p.text(concat!("Fantôme ", env!("CARGO_PKG_VERSION")), X, H - 40.0, CW, 18.0, 12.0, 400, SOFT, Align::Left);
            }
        }
    }

    fn set(&mut self, a: Set) {
        let mut save = true;
        let look = &mut self.cfg.look;
        if a != Set::City { self.edit = None; }
        match a {
            Set::Tab(t) => { self.tab = t; self.note = None; save = false; if t == Tab::Lock && self.lock_thumb.is_none() { self.lock_preview(); } }
            Set::LockOn => { self.cfg.lock.on ^= true; self.lock_soon(Duration::from_millis(600)); }
            Set::LockOwn(o) => {
                self.cfg.lock.own = o;
                if o && files::icon_file(&crate::config::dir(), "verrouillage").is_none() {
                    unsafe { let _ = PostMessageW(Some(HWND(self.s.ui.load(Ordering::Relaxed) as _)), WM_PICK, WPARAM(4), LPARAM(0)); }
                }
                self.lock_soon(Duration::from_secs(2));
            }
            Set::LockPick => { unsafe { let _ = PostMessageW(Some(HWND(self.s.ui.load(Ordering::Relaxed) as _)), WM_PICK, WPARAM(4), LPARAM(0)); } return; }
            Set::LockKind(i) => {
                let k = KINDS[i].0;
                let l = &mut self.cfg.lock.items;
                match l.iter().position(|x| x.kind == k) {
                    Some(j) => { l.remove(j); self.lock_sel = None; }
                    None => { let (x, y) = crate::config::Lock::spot(l.len()); l.push(crate::config::LockItem { kind: k, x, y, size: 1, form: 1 }); self.lock_sel = Some(l.len() - 1); }
                }
                self.lock_soon(Duration::from_secs(2));
            }
            Set::LockGrab(i) => { self.lock_sel = Some(i); save = false; }
            Set::LockForm(f) => { if let Some(it) = self.lock_sel.and_then(|i| self.cfg.lock.items.get_mut(i)) { it.form = f; } self.lock_soon(Duration::from_secs(2)); }
            Set::LockSize(z) => { if let Some(it) = self.lock_sel.and_then(|i| self.cfg.lock.items.get_mut(i)) { it.size = z; } self.lock_soon(Duration::from_secs(2)); }
            Set::LockBack(b) => { self.cfg.lock.back = b; self.lock_soon(Duration::from_secs(2)); }
            Set::LockNow => { self.lock_now(); save = false; }
            Set::LockWindows => { super::shell("ms-settings:lockscreen"); save = false; }
            Set::Slot(i) => { self.slot = i; self.note = None; save = false; }
            // Un dessin choisi met l'image perso de côté : elle est retirée.
            Set::Glyph(i, j) => { look.glyphs[i] = j; if self.icons[SLOTS[i] as usize].is_some() { files::set_icon(&crate::config::dir(), SLOTS[i].id(), None); self.icons = super::load_icons(); } }
            Set::NoImage => { files::set_icon(&crate::config::dir(), SLOTS[self.slot].id(), None); self.icons = super::load_icons(); save = false; }
            Set::Image | Set::Export | Set::Import => {
                let code = match a { Set::Export => 1, Set::Import => 2, _ => 3 };
                unsafe { let _ = PostMessageW(Some(HWND(self.s.ui.load(Ordering::Relaxed) as _)), WM_PICK, WPARAM(code), LPARAM(0)); }
                return;
            }
            Set::Click(c) => self.cfg.menu.click = c,
            // Seulement sur un clic de la personne. Fantôme se rebranche tout seul sur la nouvelle barre.
            Set::Restart => {
                use std::os::windows::process::CommandExt;
                crate::log("redémarrage de l'Explorateur demandé");
                let _ = std::process::Command::new("cmd.exe").raw_arg("/c taskkill /f /im explorer.exe & start \"\" explorer.exe").creation_flags(0x0800_0000).spawn();
                self.close_settings();
                return;
            }
            Set::MBack(i) => self.cfg.menu.back = i,
            Set::Corner(i) => self.cfg.menu.corner = i,
            Set::MSize(i) => self.cfg.menu.size = i,
            Set::Slide => self.cfg.menu.slide ^= true,
            Set::Close => { self.close_settings(); return; }
            Set::Style(i) => look.style = i,
            Set::Back(i) => look.back = i,
            Set::Size(i) => look.size = i,
            Set::Pack(i) => look.pack = i,
            Set::Tint(i) => look.tint = i,
            Set::Viz => look.viz ^= true,
            Set::Accent(i) => self.cfg.accent = ACCENTS[i].into(),
            Set::Hue => return,
            Set::On(i) => self.cfg.widgets[i].on ^= true,
            Set::Side(i, left) => self.cfg.widgets[i].left = left,
            Set::Up(i) => if let Some(j) = self.before(i) { self.cfg.widgets.swap(i, j) },
            Set::Down(i) => if let Some(j) = self.after(i) { self.cfg.widgets.swap(i, j) },
            Set::Unit(f) => { self.cfg.fahrenheit = f; self.s.lock().fahrenheit = f; }
            Set::City => { self.edit = Some(String::new()); self.city_bad = false; save = false; }
            Set::Second => { self.cfg.second ^= true; self.rebuild(); }
            Set::BarBack(i) => { self.cfg.clear = i > 0; if i > 0 { self.cfg.bar_back = i - 1; } self.relink(); }
            // Rallumer l'option remet aussi une barre effacée.
            Set::Hide => { crate::bars::set_autohide(!crate::bars::autohide()); }
            Set::Shade => { if self.cfg.clear { self.cfg.shade ^= true; } else { self.cfg.clear = true; self.cfg.shade = true; } self.relink(); }
            Set::Dock => { self.cfg.dock ^= true; self.relink(); }
            // Choisir un effet l'allume.
            Set::Effect(i) => { self.cfg.effect = i; self.cfg.dock = true; self.relink(); }
            Set::Force(i) => { self.cfg.force = i; self.relink(); }
            Set::Auto => { self.auto = autostart(Some(!self.auto)); save = false; }
            // L'ordre et le choix des widgets restent : seule l'allure revient.
            Set::Reset => { self.cfg.look = Look { viz: self.cfg.look.viz, ..Default::default() }; self.cfg.accent = "#ffffff".into(); }
            Set::Quit => { self.close_settings(); self.close_panel(); unsafe { PostQuitMessage(0); } return; }
        }
        debug_assert!(self.cfg.widgets.len() == KINDS.len());
        if save { self.cfg.save(); }
        if matches!(a, Set::LockOwn(_)) { self.lock_preview(); }
        // L'option coupée garde la planification jusqu'à la dernière pose (le fond seul).
        if !self.cfg.lock.on && self.lock_due.is_none() && a == Set::LockOn { self.lock_soon(Duration::from_millis(600)); }
        self.draw_strips();
        self.draw_win();
    }

    /// Aperçu : chaque onglet dans une image.
    pub(super) fn shot_settings(&mut self, out: &Path) {
        let mut shots: Vec<(Tab, usize, String)> = TABS.iter().enumerate().map(|(i, t)| (t.0, 0, format!("reglages-{i}.bmp"))).collect();
        shots.push((Tab::Icons, 3, "reglages-1-jeu.bmp".into()));
        shots.push((Tab::Icons, 5, "reglages-1-batterie.bmp".into()));
        { let s = self.s.clone(); let d = s.lock(); self.lock_dims = self.lock_measure(&d); }
        for (t, slot, name) in shots {
            self.tab = t;
            self.slot = slot;
            let mut win = Win { hwnd: HWND::default(), scale: 1.0, dib: None, spots: vec![], hover: None, held: None, icon: HICON::default(), grab: None };
            let Ok(mut dib) = Dib::new(W as i32, H as i32) else { continue };
            if self.p.begin(&dib, 1.0).is_ok() { self.sheet(&mut win); self.plain(); self.p.end(); }
            super::write_bmp(&mut dib, &out.join(name), [16, 15, 15]);
        }
    }

    /// Fichier choisi (voir `WM_PICK`).
    pub(super) fn picked(&mut self, code: usize, path: &Path) {
        let dir = crate::config::dir();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match code {
            1 => {
                self.cfg.save();
                let ok = files::export(&dir).is_some_and(|v| files::write_json(path, &v));
                self.note = Some(if ok { format!("Réglages enregistrés dans {name}") } else { "Impossible d'écrire ce fichier".into() });
            }
            2 => match files::read_json(path) {
                Some(v) if files::import(&v, &dir) => {
                    self.cfg = Config::load();
                    self.icons = super::load_icons();
                    { let mut d = self.s.lock(); d.city = Some(self.cfg.city.clone()); d.fahrenheit = self.cfg.fahrenheit; }
                    self.relink();
                    self.rebuild();
                    self.note = Some(format!("Réglages chargés depuis {name}"));
                }
                _ => self.note = Some("Ce fichier ne contient pas de réglages de Fantôme".into()),
            },
            4 => {
                if files::cover(path, 64, 36).is_some() && files::set_icon(&dir, "verrouillage", Some(path)) { self.cfg.lock.own = true; self.cfg.save(); self.lock_soon(Duration::from_secs(1)); self.lock_preview(); }
                else { lock::NOTE.lock().map(|mut n| *n = format!("{name} ne s'ouvre pas comme une image")).ok(); }
            }
            _ => {
                let k = SLOTS[self.slot.min(SLOTS.len() - 1)];
                if files::image(path).is_some() && files::set_icon(&dir, k.id(), Some(path)) { self.icons = super::load_icons(); self.note = None; }
                else { self.note = Some(format!("{name} ne s'ouvre pas comme une image")); }
            }
        }
        self.draw_strips();
        self.draw_win();
    }

    /// Glissière de couleur ; `end` : la souris est relâchée, on enregistre.
    /// Widget du verrouillage déplacé à la souris (x, y en points de la fenêtre). Il reste dans l'écran,
    /// et s'aimante au milieu et aux bords proches.
    fn lock_drag(&mut self, x: f32, y: f32) {
        let Some((i, ox, oy)) = self.win.as_ref().and_then(|w| w.grab) else { return };
        let (vx, vy, vw, vh) = lock_view();
        let (Some(it), Some(dim)) = (self.cfg.lock.items.get(i).copied(), self.lock_dims.get(i).copied()) else { return };
        let k = vh / lock::UNIT_H * Self::lock_k(&it);
        let (fw, fh) = (dim.0 * k / vw, dim.1 * k / vh);
        let snap = |v: f32, size: f32, margin: f32| {
            let v = (v / 0.005).round() * 0.005;
            for t in [margin, 0.5 - size / 2.0, 1.0 - margin - size] { if (v - t).abs() < 0.012 { return t; } }
            v
        };
        let nx = snap((x - vx) / vw - ox, fw, 0.03).clamp(0.0, (1.0 - fw).max(0.0));
        let ny = snap((y - vy) / vh - oy, fh, 0.05).clamp(0.0, (1.0 - fh).max(0.0));
        if let Some(t) = self.cfg.lock.items.get_mut(i) { t.x = nx; t.y = ny; }
        self.draw_win();
    }

    fn slide_hue(&mut self, x: f32, end: bool) {
        let Some(win) = self.win.as_mut() else { return };
        let Some((from, w)) = win.held else { return };
        if end { win.held = None; }
        self.cfg.accent = from_hue(((x - from) / w).clamp(0.0, 0.995));
        if end { self.cfg.save(); }
        self.draw_strips();
        self.draw_win();
    }
}

fn win_held(h: &Option<Set>) -> bool { *h == Some(Set::Hue) }

pub(super) unsafe extern "system" fn win_proc(h: HWND, m: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
    let find = |u: &Ui, x: f32, y: f32| u.win.as_ref().and_then(|w| w.spots.iter().find(|s| x / w.scale >= s.x && x / w.scale < s.x + s.w && y / w.scale >= s.y && y / w.scale < s.y + s.h).map(|s| s.act.clone()));
    match m {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let ok = with(|u| if let Some(d) = u.win.as_ref().and_then(|p| p.dib.as_ref()) { let _ = BitBlt(dc, 0, 0, d.w, d.h, Some(d.dc), 0, 0, SRCCOPY); });
            let _ = EndPaint(h, &ps);
            if !ok { let _ = InvalidateRect(Some(h), None, false); }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_CLOSE => { with(|u| u.close_settings()); }
        // Le haut de la fenêtre sert à la déplacer.
        WM_NCHITTEST => {
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            let (x, y) = (xy(l).0 - r.left as f32, xy(l).1 - r.top as f32);
            let mut drag = false;
            with(|u| drag = u.win.as_ref().is_some_and(|w| y < 54.0 * w.scale) && find(u, x, y).is_none());
            return LRESULT(if drag { HTCAPTION } else { HTCLIENT } as isize);
        }
        // Passage sur un écran d'une autre échelle.
        WM_DPICHANGED => {
            let r = *(l.0 as *const RECT);
            let k = GetDpiForWindow(h) as f32 / 96.0;
            with(|u| { if let Some(w) = u.win.as_mut() { w.scale = k; } u.draw_win(); });
            let _ = SetWindowPos(h, None, r.left, r.top, (W * k).round() as i32, (H * k).round() as i32, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        WM_KEYDOWN => if wp.0 == VK_ESCAPE.0 as usize {
            // Échap annule d'abord la saisie de la ville, puis ferme.
            with(|u| if u.edit.take().is_some() { u.draw_win() } else { u.close_settings() });
        },
        WM_CHAR => {
            with(|u| {
                let Some(t) = u.edit.as_mut() else { return };
                match wp.0 as u32 {
                    13 => { let q = t.trim().to_string(); u.edit = None; if !q.is_empty() { u.city_busy = true; u.s.lock().ask_city = Some(q); } }
                    8 => { t.pop(); }
                    c if c >= 32 && t.chars().count() < 40 => if let Some(c) = char::from_u32(c) { t.push(c) },
                    _ => {}
                }
                u.draw_win();
            });
        }
        WM_MOUSEMOVE | WM_MOUSELEAVE => {
            if m == WM_MOUSEMOVE { track(h); }
            with(|u| {
                let (x, y) = xy(l);
                let Some((k, held)) = u.win.as_ref().map(|w| (w.scale, w.held.is_some())) else { return };
                if held { if m == WM_MOUSEMOVE { u.slide_hue(x / k, false); } return; }
                if u.win.as_ref().is_some_and(|w| w.grab.is_some()) { if m == WM_MOUSEMOVE { u.lock_drag(x / k, y / k); } return; }
                let now = if m == WM_MOUSEMOVE { find(u, x, y) } else { None };
                if let Some(w) = u.win.as_mut() { if now != w.hover { w.hover = now; u.draw_win(); } }
            });
        }
        WM_LBUTTONDOWN => {
            with(|u| {
                let (x, y) = xy(l);
                if let Some(Set::LockGrab(i)) = find(u, x, y) {
                    let k = u.win.as_ref().map(|w| w.scale).unwrap_or(1.0);
                    let (vx, vy, vw, vh) = lock_view();
                    let Some(it) = u.cfg.lock.items.get(i).copied() else { return };
                    u.lock_sel = Some(i);
                    if let Some(w) = u.win.as_mut() { w.grab = Some((i, (x / k - vx) / vw - it.x, (y / k - vy) / vh - it.y)); }
                    SetCapture(h);
                    u.draw_win();
                    return;
                }
                if find(u, x, y) != Some(Set::Hue) { return; }
                let Some(w) = u.win.as_mut() else { return };
                w.held = w.spots.iter().find(|s| s.act == Set::Hue).map(|s| (s.x, s.w));
                let k = w.scale;
                SetCapture(h);
                u.slide_hue(x / k, false);
            });
        }
        WM_CAPTURECHANGED => { with(|u| {
            if u.win.as_mut().is_some_and(|w| w.held.take().is_some()) { u.cfg.save(); }
            if u.win.as_mut().is_some_and(|w| w.grab.take().is_some()) { u.cfg.save(); u.lock_soon(Duration::from_secs(2)); u.draw_win(); }
        }); }
        WM_LBUTTONUP => {
            let mut held = false;
            with(|u| {
                if u.win.as_ref().is_some_and(|w| w.grab.is_some()) { held = true; return; }
                let ((x, y), Some((k, h))) = (xy(l), u.win.as_ref().map(|w| (w.scale, w.held.is_some()))) else { return };
                held = h;
                if h { u.slide_hue(x / k, true); } else if let Some(a) = find(u, x, y) { u.set(a); }
            });
            if held { let _ = ReleaseCapture(); }
        }
        _ => return DefWindowProcW(h, m, wp, l),
    }
    LRESULT(0)
}
