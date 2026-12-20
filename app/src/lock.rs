//! Écran de verrouillage. Windows n'y laisse aucune appli dessiner : on y pose une image
//! du fond choisi avec une carte de widgets, refaite de temps en temps et au moment de verrouiller.
use super::*;
use crate::config::LockItem;
use std::sync::Mutex;

/// Une image BGRA prémultipliée.
pub(super) struct Shot { pub px: Vec<u32>, pub w: u32, pub h: u32 }

/// Ce qu'a donné la dernière pose, pour les réglages.
pub(super) static NOTE: Mutex<String> = Mutex::new(String::new());
/// Toutes les combien l'image est refaite.
const EVERY: Duration = Duration::from_secs(600);

fn note(t: String) { if let Ok(mut n) = NOTE.lock() { *n = t; } }

/// Taille de l'écran principal, en pixels.
fn screen() -> (u32, u32) { unsafe { (GetSystemMetrics(SM_CXSCREEN).max(640) as u32, GetSystemMetrics(SM_CYSCREEN).max(360) as u32) } }

/// `o` posé sur `b` (prémultiplié).
fn over(o: u32, b: u32) -> u32 {
    let a = o >> 24;
    if a == 255 { return o; }
    let mix = |s: u32| { let (x, y) = ((o >> s) & 255, (b >> s) & 255); ((x + y * (255 - a) / 255).min(255)) << s };
    0xff00_0000 | mix(16) | mix(8) | mix(0)
}

/// Flou (trois passes de moyenne) et léger assombrissement d'une zone : le verre de la carte.
fn blur(px: &mut [u32], w: u32, h: u32, area: (i32, i32, i32, i32), r: usize) {
    let (x0, y0) = (area.0.max(0) as usize, area.1.max(0) as usize);
    let (x1, y1) = ((area.0 + area.2).clamp(0, w as i32) as usize, (area.1 + area.3).clamp(0, h as i32) as usize);
    if r == 0 || x1 <= x0 + 2 || y1 <= y0 + 2 { return; }
    let (cw, ch) = (x1 - x0, y1 - y0);
    let mut c: Vec<[f32; 3]> = Vec::with_capacity(cw * ch);
    for y in y0..y1 { for x in x0..x1 { let p = px[y * w as usize + x]; c.push([((p >> 16) & 255) as f32, ((p >> 8) & 255) as f32, (p & 255) as f32]); } }
    let mut line: Vec<[f32; 3]> = vec![];
    let mut pass = |c: &mut Vec<[f32; 3]>, n: usize, count: usize, at: &dyn Fn(usize, usize) -> usize| {
        for j in 0..count {
            line.clear();
            line.extend((0..n).map(|i| c[at(j, i)]));
            let mut sum = [0f32; 3];
            let get = |i: isize| line[i.clamp(0, n as isize - 1) as usize];
            for i in -(r as isize)..=(r as isize) { let v = get(i); for k in 0..3 { sum[k] += v[k]; } }
            let d = (2 * r + 1) as f32;
            for i in 0..n {
                c[at(j, i)] = [sum[0] / d, sum[1] / d, sum[2] / d];
                let (a, b) = (get(i as isize + r as isize + 1), get(i as isize - r as isize));
                for k in 0..3 { sum[k] += a[k] - b[k]; }
            }
        }
    };
    for _ in 0..3 {
        pass(&mut c, cw, ch, &|j, i| j * cw + i);
        pass(&mut c, ch, cw, &|j, i| i * cw + j);
    }
    for y in 0..ch { for x in 0..cw {
        let v = c[y * cw + x];
        let q = |f: f32| (f * 0.78) as u32;
        px[(y + y0) * w as usize + x + x0] = 0xff00_0000 | q(v[0]) << 16 | q(v[1]) << 8 | q(v[2]);
    } }
}

/// Dégradé sombre quand aucune image ne s'ouvre.
fn plain_back(w: u32, h: u32) -> Vec<u32> {
    (0..w * h).map(|i| { let t = (i / w) as f32 / h as f32; let v = (34.0 - 20.0 * t) as u32; 0xff00_0000 | v << 16 | v << 8 | (v + 6) }).collect()
}

/// Hauteur de tout écran, en points : les places et les tailles ne dépendent pas de sa définition.
pub(super) const UNIT_H: f32 = 864.0;
/// Échelle de chaque forme, puis de chaque taille.
const FORM_K: [f32; 3] = [1.9, 1.3, 1.1];
const SIZE_K: [f32; 3] = [0.75, 1.0, 1.3];

impl Ui {
    /// Échelle d'un widget posé (points de dessin → points d'écran).
    pub(super) fn lock_k(it: &LockItem) -> f32 { FORM_K[it.form.min(2) as usize] * SIZE_K[it.size.min(2) as usize] }

    /// Ce qui s'affiche : les widgets qui ont quelque chose à dire (le mode jeu n'a rien à faire là).
    pub(super) fn lock_shown(&self, d: &Data) -> Vec<(usize, LockItem)> {
        self.cfg.lock.items.iter().copied().enumerate().filter(|(_, i)| i.kind != Kind::Jeu && self.alive(i.kind, d)).collect()
    }

    /// Taille de chaque widget, avant son échelle. Le panneau entier demande un dessin à blanc pour connaître sa hauteur.
    pub(super) fn lock_measure(&self, d: &Data) -> Vec<(f32, f32)> {
        self.cfg.lock.items.iter().map(|it| match it.form {
            0 => (self.width(it.kind, false, 60.0, d) + 16.0, 56.0),
            1 => (if it.kind == Kind::Musique { 250.0 } else { 172.0 }, 104.0),
            _ => {
                let w = if it.kind == Kind::Musique { 348.0 } else { 316.0 };
                let mut pn = self.blank_panel(it.kind);
                let mut h = 200.0;
                if let Ok(tmp) = Dib::new(1, 1) { if self.p.begin(&tmp, 1.0).is_ok() { h = self.page_in(&mut pn, w, 100.0, d) + 16.0; self.p.end(); } }
                (w, h)
            }
        }).collect()
    }

    fn blank_panel(&self, page: Kind) -> Panel {
        let bar = Bar { hwnd: 0, rect: RECT::default(), dpi: 96, main: true, left: (0, 0), right: (0, 0), covered: false, tucked: false };
        Panel { hwnd: HWND::default(), page, bar, anchor: 0.0, scale: 1.0, dib: None, hits: vec![], hover: None, x: 0.0, to: (0, 0), slide: 1.0, at: (0, 0) }
    }

    /// Icône, remplissage (négatif : aucun), valeur et légende d'un widget, pour la forme carte.
    fn reading(&self, k: Kind, d: &Data) -> (char, f32, String, String) {
        match k {
            Kind::Meteo => d.weather.as_ref().map(|m| (sky(m.code, m.day), -1.0, format!("{}°", m.temp), format!("{} · ressenti {}°", m.label, m.feels))).unwrap_or((self.choice(k), -1.0, "—".into(), String::new())),
            Kind::Ram => (self.choice(k), d.ram.0 as f32 / d.ram.1.max(1) as f32, format!("{} Go", comma(gb(d.ram.0), 1)), format!("sur {} Go", gb(d.ram.1).round())),
            Kind::Gpu => { let g = d.gpu.clone().unwrap_or_default(); (self.choice(k), g.load as f32 / 100.0, g.temp.map(|t| format!("{t}°")).unwrap_or_else(|| format!("{} %", g.load)), format!("Utilisée à {} %", g.load)) }
            Kind::Reseau => (if d.net.ping.is_some() { self.choice(k) } else { IC_OFF }, -1.0, d.net.ping.map(|v| format!("{v} ms")).unwrap_or_else(|| "—".into()), "Ping".into()),
            Kind::Cpu => (self.live(k, d), d.cpu, format!("{} %", (d.cpu * 100.0).round()), format!("{} cœurs", d.cores)),
            Kind::Batterie => d.battery.as_ref().map(|b| (self.live(k, d), b.percent as f32 / 100.0, format!("{} %", b.percent), if b.charging { "En charge".to_string() } else { "Sur batterie".into() })).unwrap_or((self.choice(k), -1.0, "—".into(), String::new())),
            Kind::Disque => system_disk(d).map(|s| (self.live(k, d), 1.0 - s.free as f32 / s.total.max(1) as f32, format!("{} Go", gb(s.free).round()), format!("libres sur {} Go", gb(s.total).round()))).unwrap_or((self.choice(k), -1.0, "—".into(), String::new())),
            Kind::Debit => (self.live(k, d), -1.0, rate(d.net.down), format!("Envoi {}", rate(d.net.up))),
            Kind::Son => d.sound.as_ref().map(|s| (self.live(k, d), if s.muted { 0.0 } else { s.level }, if s.muted { "Muet".to_string() } else { format!("{} %", (s.level * 100.0).round()) }, "Volume".into())).unwrap_or((self.choice(k), -1.0, "—".into(), String::new())),
            Kind::Musique | Kind::Jeu => (self.choice(k), -1.0, String::new(), String::new()),
        }
    }

    /// Dessine un widget posé à l'origine du repère courant, dans sa taille `dim`. `glass` : le flou est déjà sous lui.
    pub(super) fn lock_item(&self, it: &LockItem, dim: (f32, f32), d: &Data) {
        let p = &self.p;
        let (w, h) = dim;
        let r = if it.form == 0 { 14.0 } else { 18.0 };
        if it.form < 2 {
            match self.cfg.lock.back {
                0 => { p.rect(0.0, 0.0, w, h, r, [0.0, 0.0, 0.0, 0.2]); p.glass(w, h, r); }
                1 => { p.rect(0.0, 0.0, w, h, r, [0.04, 0.04, 0.05, 0.62]); p.outline(0.5, 0.5, w - 1.0, h - 1.0, r, 1.0, white(0.08)); }
                _ => {}
            }
        }
        self.dress();
        match it.form {
            0 => p.zoom_in(8.0, 4.0, || self.draw_widget(it.kind, 0.0, w - 16.0, false, d, None, None, 0.0, &mut vec![])),
            1 if it.kind == Kind::Musique => {
                let Some(m) = &d.media else { self.plain(); return };
                match &d.cover {
                    Some(c) => p.image(&c.px, c.size, 16.0, 16.0, 72.0, 72.0, 10.0, 1.0),
                    None => { p.rect(16.0, 16.0, 72.0, 72.0, 10.0, white(0.1)); p.icon(IC_NOTES, 16.0, 16.0, 72.0, 72.0, 30.0, DIM); }
                }
                p.text(&m.app, 102.0, 18.0, w - 116.0, 16.0, 11.5, 500, DIM, Align::Left);
                p.text(&m.title, 102.0, 38.0, w - 116.0, 22.0, 16.0, 600, TEXT, Align::Left);
                p.text(&m.artist, 102.0, 62.0, w - 116.0, 18.0, 12.5, 400, DIM, Align::Left);
            }
            1 => {
                let (g, v, value, sub) = self.reading(it.kind, d);
                let (ic, fill) = self.tint(it.kind);
                p.text(it.kind.label(), 16.0, 14.0, w - 70.0, 16.0, 12.0, 500, DIM, Align::Left);
                p.text(&value, 16.0, 34.0, w - 66.0, 34.0, 26.0, 600, TEXT, Align::Left);
                p.text(&sub, 16.0, 74.0, w - 24.0, 16.0, 11.5, 400, DIM, Align::Left);
                let (cx, cy) = (w - 36.0, 38.0);
                if v >= 0.0 { p.ring(cx, cy, 19.0, 3.0, v, fill, white(0.14)); p.icon(g, cx - 19.0, cy - 19.0, 38.0, 38.0, 16.0, ic); }
                else { p.icon(g, cx - 22.0, cy - 22.0, 44.0, 44.0, 30.0, ic); }
            }
            _ => { let mut pn = self.blank_panel(it.kind); self.page_in(&mut pn, w, h, d); }
        }
        self.plain();
    }

    /// Le fond choisi en w × h, avec les widgets par-dessus si `widgets`.
    pub(super) fn lock_compose(&self, w: u32, h: u32, widgets: bool) -> Option<Shot> {
        let mut px = self.lock_background(w, h);
        if !widgets { return Some(Shot { px, w, h }); }
        let shared = self.s.clone();
        let d = shared.lock();
        let shown = self.lock_shown(&d);
        if shown.is_empty() { return Some(Shot { px, w, h }); }
        let dims = self.lock_measure(&d);
        let s = h as f32 / UNIT_H;
        // Place réelle de chaque widget, gardée dans l'écran.
        let at: Vec<(f32, f32, f32)> = shown.iter().map(|(i, it)| {
            let k = s * Self::lock_k(it);
            let (dw, dh) = (dims[*i].0 * k, dims[*i].1 * k);
            ((it.x * w as f32).clamp(0.0, (w as f32 - dw).max(0.0)), (it.y * h as f32).clamp(0.0, (h as f32 - dh).max(0.0)), k)
        }).collect();
        if self.cfg.lock.back == 0 {
            for ((i, it), (x, y, k)) in shown.iter().zip(&at) {
                if it.form == 2 { continue; }
                blur(&mut px, w, h, (*x as i32, *y as i32, (dims[*i].0 * k) as i32, (dims[*i].1 * k) as i32), (12.0 * s).max(1.0) as usize);
            }
        }
        let dib = Dib::new(w as i32, h as i32).ok()?;
        if self.p.begin(&dib, 1.0).is_err() { return Some(Shot { px, w, h }); }
        for ((i, it), (x, y, k)) in shown.iter().zip(&at) {
            self.p.zoom(0.0, 0.0, *k, *x, *y);
            self.lock_item(it, dims[*i], &d);
        }
        self.p.unzoom();
        self.p.end();
        let ov = unsafe { std::slice::from_raw_parts(dib.bits, (w * h) as usize) };
        for (b, o) in px.iter_mut().zip(ov) { *b = over(*o, *b); }
        Some(Shot { px, w, h })
    }

    /// Le fond choisi seul.
    fn lock_background(&self, w: u32, h: u32) -> Vec<u32> {
        let dir = crate::config::dir();
        let src = if self.cfg.lock.own { files::icon_file(&dir, "verrouillage") } else { None }.or_else(files::wallpaper);
        src.and_then(|p| files::cover(&p, w, h)).unwrap_or_else(|| plain_back(w, h))
    }

    /// Le fond de l'aperçu des réglages (les widgets y sont dessinés en direct, pour les déplacer).
    pub(super) fn lock_preview(&mut self) {
        let (sw, sh) = screen();
        let w = 1128u32;
        let h = (w as f32 * sh as f32 / sw as f32) as u32;
        self.lock_thumb = Some(Shot { px: self.lock_background(w, h), w, h });
    }

    /// Forme de l'écran principal (largeur / hauteur).
    pub(super) fn lock_ratio() -> f32 { let (w, h) = screen(); w as f32 / h as f32 }

    /// Refait l'image dans `delay` (les réglages qui bougent ne la refont qu'une fois).
    pub(super) fn lock_soon(&mut self, delay: Duration) { self.lock_due = Some(Instant::now() + delay); }

    /// Appelé chaque seconde.
    pub(super) fn lock_tick(&mut self) {
        if self.lock_due.is_some_and(|t| Instant::now() >= t) { self.lock_now(); }
    }

    /// Compose et pose l'image tout de suite. Option coupée : le fond seul, une dernière fois.
    pub(super) fn lock_now(&mut self) {
        let on = self.cfg.lock.on;
        self.lock_due = on.then(|| Instant::now() + EVERY);
        let (w, h) = screen();
        let Some(shot) = self.lock_compose(w, h, on) else { return };
        let ui = self.s.ui.load(Ordering::Relaxed);
        std::thread::spawn(move || {
            let r = apply(&shot);
            if let Err(e) = &r { crate::log(&format!("écran de verrouillage : {e}")); }
            note(match r {
                Ok(()) => { let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }; format!("Image posée à {}:{:02}", t.wHour, t.wMinute) }
                Err(e) => format!("Windows a refusé l'image : {e}"),
            });
            unsafe { let _ = PostMessageW(Some(HWND(ui as _)), WM_LOCKED, WPARAM(0), LPARAM(0)); }
        });
    }
}

/// Écrit l'image et la donne à Windows. Deux noms en alternance : Windows voit un nouveau fichier à chaque fois.
fn apply(shot: &Shot) -> std::result::Result<(), String> {
    use std::sync::atomic::AtomicBool;
    static FLIP: AtomicBool = AtomicBool::new(false);
    unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
    let dir = crate::config::dir().join("verrouillage");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(if FLIP.fetch_xor(true, Ordering::Relaxed) { "ecran-b.jpg" } else { "ecran-a.jpg" });
    if !files::save_jpeg(&shot.px, shot.w, shot.h, &path) { return Err("image impossible à écrire".into()); }
    let run = || -> windows::core::Result<()> {
        let f = windows::Storage::StorageFile::GetFileFromPathAsync(&windows::core::HSTRING::from(path.as_os_str()))?.join()?;
        windows::System::UserProfile::LockScreen::SetImageFileAsync(&f)?.join()
    };
    run().map_err(|e| e.message().to_string())
}
