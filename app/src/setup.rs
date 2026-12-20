//! Installation et désinstallation. Le même fichier sert aux deux, et devient l'appli une fois installé.
//! Tout se range dans le profil de la personne : aucun droit administrateur n'est demandé.
use std::cell::RefCell;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::draw::*;
use crate::files;
use windows::core::{w, Interface, GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Module de la barre, glissé ici à la fabrication de l'installateur ; vide dans une compilation ordinaire.
const TAP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tap.dll"));
const LICENCES: &str = concat!(include_str!("../../licences/Geist.txt"), "\n\n", include_str!("../../licences/Phosphor.txt"));
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_ONCE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce");
const UNINSTALL: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Fantome");

const W: f32 = 480.0;
/// Hauteur de la fenêtre ; plus grande quand une ancienne version est là.
const H: f32 = 300.0;

const BG: Rgba = [0.059, 0.059, 0.063, 1.0];
const INK: Rgba = [0.059, 0.059, 0.063, 1.0];
const SOFT: Rgba = [0.616, 0.616, 0.639, 1.0];
const WARN: Rgba = [0.96, 0.69, 0.33, 1.0];

#[derive(Clone, Copy, PartialEq)]
enum Step { Ask, Done, Failed }
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act { Close, Go, Back, Auto, Desk, Launch, Keep, Backup, File }
struct Spot { x: f32, y: f32, w: f32, h: f32, act: Act }

struct Setup {
    hwnd: HWND, p: Painter, dib: Option<Dib>, scale: f32, spots: Vec<Spot>, hover: Option<Act>,
    remove: bool, step: Step, auto: bool, desk: bool, error: String, left: bool, h: f32,
    /// Versions déjà là, réglages à garder, copie dans Documents, fichier de réglages choisi.
    old: Vec<Old>, keep: bool, backup: bool, file: Option<PathBuf>,
    /// Après coup : où la copie a été écrite, et si des réglages ont été repris.
    saved: Option<PathBuf>, restored: bool,
}
/// Une version de Fantôme trouvée sur le PC. `installed` : celle de l'installateur ; sinon une copie posée à la main.
#[derive(Clone)]
struct Old { dir: PathBuf, version: Option<String>, installed: bool }
thread_local! { static SWEEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
thread_local! { static SETUP: RefCell<Option<Setup>> = const { RefCell::new(None) }; }
fn with(f: impl FnOnce(&mut Setup)) -> bool {
    SETUP.with(|s| match s.try_borrow_mut() { Ok(mut g) => { if let Some(x) = g.as_mut() { f(x); } true } Err(_) => false })
}

/// Dossier d'installation : `AppData\Local\Programs\Fantome`. `FANTOME_DOSSIER` le remplace (essais).
pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("FANTOME_DOSSIER") { return d.into(); }
    unsafe { known(&FOLDERID_UserProgramFiles) }.unwrap_or_else(|| PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Programs")).join("Fantome")
}
unsafe fn known(id: &GUID) -> Option<PathBuf> {
    let p = SHGetKnownFolderPath(id, KF_FLAG_CREATE, None).ok()?;
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as _));
    s.map(PathBuf::from)
}
fn same(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().to_lowercase();
    n(a) == n(b)
}

/// Essais : `FANTOME_DOSSIER` est donné, on ne regarde que lui et `FANTOME_ANCIENNE`, jamais le vrai Fantôme.
fn trial() -> bool { std::env::var_os("FANTOME_DOSSIER").is_some() }

/// Le dossier d'un programme, d'après une commande (`"C:\…\Fantome.exe" /option`).
fn folder_of(cmd: &str) -> Option<PathBuf> {
    let low = cmd.to_lowercase();
    let end = low.find(".exe")? + 4;
    Path::new(cmd[..end].trim().trim_matches('"')).parent().map(Path::to_path_buf)
}

/// Le dossier du Fantôme lancé en ce moment, s'il y en a un.
fn running_dir() -> Option<PathBuf> {
    unsafe {
        let h = FindWindowW(w!("FantomeCentre"), None).ok()?;
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        crate::apps::path_of(pid).and_then(|p| Path::new(&p).parent().map(Path::to_path_buf))
    }
}

/// Toutes les versions de Fantôme déjà sur le PC : celle installée, celle lancée, celle qui démarre avec Windows.
fn find_old() -> Vec<Old> {
    let d = dir();
    let here = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let has_app = |p: &Path| p.join("Fantome.exe").exists() || p.join("fantome.exe").exists();
    let mut v: Vec<Old> = vec![];
    let version = unsafe { get_text(UNINSTALL, w!("DisplayVersion")) };
    if trial() {
        if has_app(&d) { v.push(Old { dir: d.clone(), version, installed: true }); }
        if let Some(o) = std::env::var_os("FANTOME_ANCIENNE").map(PathBuf::from).filter(|p| has_app(p)) { v.push(Old { dir: o, version: None, installed: false }); }
        return v;
    }
    let listed = unsafe { get_text(UNINSTALL, w!("InstallLocation")) }.map(PathBuf::from).filter(|p| has_app(p));
    if let Some(p) = listed.or_else(|| has_app(&d).then(|| d.clone())) { v.push(Old { dir: p, version, installed: true }); }
    let mut more = vec![];
    if let Some(p) = unsafe { get_text(RUN, w!("Fantome")) }.as_deref().and_then(folder_of) { more.push(p); }
    if let Some(p) = running_dir() { more.push(p); }
    for p in more {
        if has_app(&p) && !same(&p, &here) && !v.iter().any(|o| same(&o.dir, &p)) { v.push(Old { dir: p, version: None, installed: false }); }
    }
    v
}

/// Écran de mise à jour : début des interrupteurs, ligne d'explication, hauteur de la fenêtre.
fn layout(olds: usize, rows: usize) -> (f32, f32, f32) {
    let top = 128.0 + 18.0 * olds.min(2) as f32 + 14.0;
    let note = top + rows as f32 * 38.0 + 4.0;
    (top, note, note + 22.0 + 22.0 + 36.0 + 24.0)
}

/// Chemin court pour l'affichage : le dossier personnel devient « ~ ».
fn short(p: &Path) -> String {
    let s = p.display().to_string();
    match std::env::var("USERPROFILE") { Ok(home) if s.to_lowercase().starts_with(&home.to_lowercase()) => format!("~{}", &s[home.len()..]), _ => s }
}

/// Appelé au tout début. Rend `true` quand ce lancement était une installation ou une désinstallation.
pub fn run() -> bool {
    let remove = std::env::args().any(|a| a.eq_ignore_ascii_case("/desinstaller"));
    let here = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    if !remove && (TAP.is_empty() || same(&here, &dir())) { return false; }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if show(remove).is_none() { return true; }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() { let _ = TranslateMessage(&m); DispatchMessageW(&m); }
    }
    // Ce programme ne peut pas s'effacer lui-même : un instant après sa fermeture, le dossier part.
    if remove && SWEEP.with(|s| s.get()) {
        let _ = std::process::Command::new("cmd.exe").raw_arg(format!("/c ping 127.0.0.1 -n 3 >nul & rmdir /s /q \"{}\"", dir().display())).creation_flags(0x0800_0000).spawn();
    }
    true
}

unsafe fn show(remove: bool) -> Option<()> {
    let inst = GetModuleHandleW(None).ok()?;
    let icon = LoadIconW(Some(inst.into()), PCWSTR(1 as _)).unwrap_or_default();
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: w!("FantomeInstallation"), hCursor: LoadCursorW(None, IDC_ARROW).ok()?, hIcon: icon, ..Default::default() });
    // Sur l'écran de la souris, au milieu.
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(mon, &mut mi);
    let (mut dx, mut dy) = (96u32, 96u32);
    let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    let scale = dx as f32 / 96.0;
    let a = mi.rcWork;
    let old = if remove { vec![] } else { find_old() };
    let rows = if old.iter().any(|o| o.dir.join("fantome.json").exists()) { 4 } else { 2 };
    let hh = if old.is_empty() { H } else { layout(old.len(), rows).2 };
    let (w, h) = ((W * scale).round() as i32, (hh * scale).round() as i32);
    let title = if remove { w!("Désinstaller Fantôme") } else { w!("Installer Fantôme") };
    let hwnd = CreateWindowExW(WS_EX_APPWINDOW, w!("FantomeInstallation"), title, WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX, (a.left + a.right - w) / 2, (a.top + a.bottom - h) / 2, w, h, None, None, Some(inst.into()), None).ok()?;
    let set = |a: DWMWINDOWATTRIBUTE, v: i32| { let _ = DwmSetWindowAttribute(hwnd, a, &v as *const _ as _, 4); };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
    set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0);
    set(DWMWA_BORDER_COLOR, 0x2c2a2a);
    let s = Setup { hwnd, p: Painter::new().ok()?, dib: None, scale, spots: vec![], hover: None, remove, step: Step::Ask, auto: true, desk: true, error: String::new(), left: false, h: hh,
        keep: old.iter().any(|o| o.dir.join("fantome.json").exists()), backup: true, old, file: None, saved: None, restored: false };
    SETUP.with(|x| *x.borrow_mut() = Some(s));
    with(|s| s.draw());
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);
    Some(())
}

/// Version de Windows : la barre transparente demande Windows 11 (build 22000 et plus).
fn windows11() -> bool {
    let mut buf = [0u16; 16];
    let mut n = 32u32;
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"), w!("CurrentBuildNumber"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut n)) }.is_ok()
        && String::from_utf16_lossy(&buf).trim_end_matches('\0').parse::<u32>().is_ok_and(|b| b >= 22000)
}

impl Setup {
    fn draw(&mut self) {
        let px = |v: f32| (v * self.scale).round() as i32;
        let Ok(dib) = Dib::new(px(W), px(self.h)) else { return };
        if self.p.begin(&dib, self.scale).is_ok() { self.sheet(); self.p.end(); }
        self.dib = Some(dib);
        unsafe { let _ = InvalidateRect(Some(self.hwnd), None, false); }
    }

    fn sheet(&mut self) {
        let p = &self.p;
        let hover = self.hover;
        let mut spots = vec![];
        let over = |a: Act| hover == Some(a);
        let h = self.h;
        p.rect(0.0, 0.0, W, h, 0.0, BG);
        p.rect(24.0, 24.0, 44.0, 44.0, 11.0, [0.106, 0.106, 0.114, 1.0]);
        p.pack.set(1);
        p.icon('\u{e62a}', 24.0, 24.0, 44.0, 44.0, 28.0, TEXT);
        p.pack.set(0);
        p.text("Fantôme", 82.0, 24.0, 300.0, 24.0, 17.0, 600, TEXT, Align::Left);
        p.text("Ta barre des tâches transparente, avec des widgets.", 82.0, 47.0, 370.0, 20.0, 12.5, 400, SOFT, Align::Left);
        if over(Act::Close) { p.rect(W - 44.0, 14.0, 30.0, 30.0, 6.0, white(0.12)); }
        p.icon('\u{e4f6}', W - 44.0, 14.0, 30.0, 30.0, 15.0, if over(Act::Close) { TEXT } else { SOFT });
        spots.push(Spot { x: W - 48.0, y: 10.0, w: 38.0, h: 38.0, act: Act::Close });
        p.rect(24.0, 92.0, W - 48.0, 1.0, 0.0, white(0.07));

        let line = |y: f32, t: &str, big: bool, c: Rgba| p.text(t, 24.0, y, W - 48.0, 22.0, if big { 15.0 } else { 12.5 }, if big { 600 } else { 400 }, c, Align::Left);
        let mut buttons: Vec<(&str, Act, bool)> = vec![];
        let mut toggles = |y0: f32, list: &[(&str, bool, Act)]| {
            for (i, (t, on, a)) in list.iter().copied().enumerate() {
                let y = y0 + i as f32 * 38.0;
                p.text(t, 24.0, y, 340.0, 34.0, 13.0, 400, TEXT, Align::Left);
                let x = W - 24.0 - 36.0;
                p.rect(x, y + 7.0, 36.0, 20.0, 10.0, if on { TEXT } else { white(if over(a) { 0.24 } else { 0.16 }) });
                p.rect(if on { x + 18.0 } else { x + 2.0 }, y + 9.0, 16.0, 16.0, 8.0, if on { INK } else { TEXT });
                spots.push(Spot { x: 16.0, y, w: W - 32.0, h: 36.0, act: a });
            }
        };
        let new = env!("CARGO_PKG_VERSION");
        let update = !self.old.is_empty();
        let warn = !windows11();
        match (self.remove, self.step) {
            (false, Step::Ask) if update => {
                let first = &self.old[0];
                let head = match (&first.version, first.installed) {
                    (Some(v), true) if v == new => format!("Fantôme {v} est déjà installé."),
                    (Some(v), true) => format!("Fantôme {v} est installé. Voici la {new}."),
                    (None, true) => "Fantôme est déjà installé.".to_string(),
                    _ => "Une autre copie de Fantôme est sur ce PC.".to_string(),
                };
                line(104.0, &head, true, TEXT);
                for (i, o) in self.old.iter().take(2).enumerate() {
                    line(128.0 + i as f32 * 18.0, &format!("{} {}", if o.installed { "Installé dans" } else { "Copie dans" }, short(&o.dir)), false, SOFT);
                }
                let mut list = vec![];
                if self.old.iter().any(|o| o.dir.join("fantome.json").exists()) {
                    list.push(("Garder mes réglages", self.keep, Act::Keep));
                    list.push(("En mettre une copie dans Documents", self.backup, Act::Backup));
                }
                list.push(("Lancer avec Windows", self.auto, Act::Auto));
                list.push(("Raccourci sur le bureau", self.desk, Act::Desk));
                let (top, note, _) = layout(self.old.len(), list.len());
                toggles(top, &list);
                line(note, if warn { "Fantôme est fait pour Windows 11 : ici, il risque de mal marcher." } else { "L'ancienne version est désinstallée d'abord, puis remplacée." }, false, if warn { WARN } else { SOFT });
                buttons = vec![("Annuler", Act::Close, false), ("Désinstaller et mettre à jour", Act::Go, true)];
            }
            (false, Step::Ask) => {
                toggles(104.0, &[("Lancer avec Windows", self.auto, Act::Auto), ("Raccourci sur le bureau", self.desk, Act::Desk)]);
                if warn { line(186.0, "Fantôme est fait pour Windows 11 : ici, il risque de mal marcher.", false, WARN); }
                else { line(186.0, "Sans droits administrateur, dans ton dossier personnel.", false, SOFT); }
                match &self.file {
                    Some(f) => line(206.0, &format!("Réglages repris de {}", f.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()), false, TEXT),
                    None => line(206.0, "Tu as gardé tes réglages dans un fichier ? Charge-le ici.", false, SOFT),
                }
                // Bouton à gauche, à part des deux autres.
                let (t, bx, by) = (if self.file.is_some() { "Autre fichier…" } else { "Mes réglages…" }, 24.0, h - 60.0);
                let bw = p.measure(t, 13.0, 600) + 32.0;
                p.rect(bx, by, bw, 36.0, 7.0, white(if over(Act::File) { 0.14 } else { 0.08 }));
                p.text(t, bx, by, bw, 36.0, 13.0, 600, TEXT, Align::Center);
                spots.push(Spot { x: bx, y: by, w: bw, h: 36.0, act: Act::File });
                buttons = vec![("Annuler", Act::Close, false), ("Installer", Act::Go, true)];
            }
            (false, Step::Done) => {
                line(110.0, if update { "C'est à jour." } else { "C'est installé." }, true, TEXT);
                let mut y = 140.0;
                let mut say = |t: &str, c: Rgba| { line(y, t, false, c); y += 20.0; };
                if update { say(&format!("Fantôme {new} remplace l'ancienne version."), SOFT); }
                if self.restored { say("Tes réglages sont repris.", SOFT); } else if update && !self.keep { say("Réglages remis à zéro.", SOFT); }
                if let Some(s) = &self.saved { say(&format!("Copie des réglages : {}", short(s)), SOFT); }
                say("Clic droit sur un widget de la barre pour tout régler.", SOFT);
                buttons = vec![("Fermer", Act::Close, false), ("Lancer Fantôme", Act::Launch, true)];
            }
            (true, Step::Ask) => {
                line(110.0, "Désinstaller Fantôme ?", true, TEXT);
                line(140.0, "L'appli, ses réglages et ses raccourcis seront supprimés.", false, SOFT);
                line(160.0, "Ta barre des tâches redevient normale.", false, SOFT);
                buttons = vec![("Annuler", Act::Close, false), ("Désinstaller", Act::Go, true)];
            }
            (true, Step::Done) => {
                line(110.0, "Fantôme est désinstallé.", true, TEXT);
                if self.left { line(140.0, "Un dernier fichier partira au prochain redémarrage du PC.", false, SOFT); }
                buttons = vec![("Fermer", Act::Close, true)];
            }
            (_, Step::Failed) => {
                line(110.0, if self.remove { "La désinstallation n'a pas abouti." } else { "L'installation n'a pas abouti." }, true, TEXT);
                for (i, l) in self.error.lines().enumerate() { line(140.0 + i as f32 * 20.0, l, false, WARN); }
                buttons = vec![("Fermer", Act::Close, false), ("Retour", Act::Back, false), ("Réessayer", Act::Go, true)];
            }
        }
        let mut x = W - 24.0;
        for (t, a, main) in buttons.into_iter().rev() {
            let w = p.measure(t, 13.0, 600).max(64.0) + 36.0;
            x -= w;
            let y = h - 24.0 - 36.0;
            let c = if main { if over(a) { white(0.82) } else { TEXT } } else { white(if over(a) { 0.14 } else { 0.08 }) };
            p.rect(x, y, w, 36.0, 7.0, c);
            p.text(t, x, y, w, 36.0, 13.0, 600, if main { INK } else { TEXT }, Align::Center);
            spots.push(Spot { x, y, w, h: 36.0, act: a });
            x -= 8.0;
        }
        self.spots = spots;
    }

    fn act(&mut self, a: Act) {
        match a {
            Act::Close => unsafe { let _ = DestroyWindow(self.hwnd); },
            Act::Auto => self.auto ^= true,
            Act::Desk => self.desk ^= true,
            Act::Keep => self.keep ^= true,
            Act::Back => self.step = Step::Ask,
            Act::Backup => self.backup ^= true,
            Act::File => {}
            Act::Launch => {
                let _ = std::process::Command::new(dir().join("Fantome.exe")).spawn();
                unsafe { let _ = DestroyWindow(self.hwnd); }
            }
            Act::Go => {
                unsafe { SetCursor(LoadCursorW(None, IDC_WAIT).ok()); }
                let r = if self.remove { uninstall().map(|left| self.left = left) } else { self.update() };
                match r { Ok(()) => self.step = Step::Done, Err(e) => { self.error = e; self.step = Step::Failed; } }
                unsafe { SetCursor(LoadCursorW(None, IDC_ARROW).ok()); }
            }
        }
        self.draw();
    }
}

impl Setup {
    /// Installe, en remplaçant les versions déjà là et en reprenant les réglages.
    fn update(&mut self) -> Result<(), String> {
        let d = dir();
        let chosen = match &self.file { Some(f) => Some(files::read_json(f).ok_or_else(|| "Ce fichier de réglages ne se lit pas.".to_string())?), None => None };
        // Les réglages sont lus avant de toucher à quoi que ce soit.
        let source = self.old.iter().find(|o| o.dir.join("fantome.json").exists()).map(|o| o.dir.clone());
        let kept = source.as_deref().filter(|_| self.keep || self.backup).and_then(files::export);
        // Réglages illisibles : on s'arrête avant d'effacer quoi que ce soit.
        if source.is_some() && (self.keep || self.backup) && kept.is_none() {
            return Err("Tes réglages ne se lisent pas : rien n'a été changé.\nReviens en arrière et coupe « Garder mes réglages » pour continuer.".into());
        }
        if self.backup {
            if let Some(v) = &kept {
                let p = backup_path();
                if !files::write_json(&p, v) { return Err("Impossible d'écrire la copie des réglages dans Documents.".into()); }
                self.saved = Some(p);
            }
        }
        let dirs: Vec<PathBuf> = self.old.iter().map(|o| o.dir.clone()).chain([d.clone()]).collect();
        stop_running(&dirs);
        // L'ancienne version qui démarrait avec Windows ne démarre plus.
        if !trial() {
            if let Some(p) = unsafe { get_text(RUN, w!("Fantome")) }.as_deref().and_then(folder_of) {
                if dirs.iter().any(|x| same(x, &p)) { unsafe { let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Fantome")); } }
            }
        }
        for o in &self.old { remove_copy(&o.dir, !same(&o.dir, &d)); }
        install(self.auto, self.desk)?;
        let restore = chosen.or(if self.keep { kept } else { None });
        self.restored = restore.is_some_and(|v| files::import(&v, &d));
        Ok(())
    }
}

/// `Documents\Fantome-reglages-AAAA-MM-JJ.json`, sans écraser une copie du même jour.
fn backup_path() -> PathBuf {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    // Essais : jamais dans les vrais Documents.
    let docs = if trial() { let p = dir().parent().unwrap_or(Path::new(".")).join("documents"); let _ = std::fs::create_dir_all(&p); Some(p) } else { unsafe { known(&FOLDERID_Documents) } };
    let docs = docs.unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()));
    let base = format!("Fantome-reglages-{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay);
    (1..).map(|i| docs.join(if i == 1 { format!("{base}.json") } else { format!("{base} ({i}).json") })).find(|p| !p.exists()).unwrap_or_default()
}

/// Retire une ancienne version : seulement ses propres fichiers, jamais le reste du dossier.
/// `elsewhere` : copie hors du dossier d'installation ; un module encore ouvert y part au prochain démarrage.
fn remove_copy(d: &Path, elsewhere: bool) {
    let ours = |n: &str| {
        let n = n.to_lowercase();
        n == "fantome.exe" || (n.starts_with("fantome_tap") && n.ends_with(".dll")) || (n.starts_with("fantome") && n.ends_with(".pdb"))
            || matches!(n.as_str(), "fantome.json" | "fantome.json.tmp" | "fantome.log" | "licences.txt")
    };
    let mut left = vec![];
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let (p, n) = (e.path(), e.file_name().to_string_lossy().into_owned());
        if p.is_dir() { if n.eq_ignore_ascii_case("icones") { let _ = std::fs::remove_dir_all(&p); } continue; }
        if ours(&n) && patient(|| std::fs::remove_file(&p)).is_err() { left.push(p); }
    }
    if elsewhere {
        if left.is_empty() { let _ = std::fs::remove_dir(d); return; }
        let files: Vec<String> = left.iter().map(|p| format!("\"{}\"", p.display())).collect();
        let tag = d.to_string_lossy().bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
        // `rmdir` sans /s : le dossier ne part que s'il est vide.
        unsafe { set_text(RUN_ONCE, &format!("FantomeNettoyage{tag:08x}"), &format!("cmd.exe /c del /f /q {} & rmdir \"{}\"", files.join(" "), d.display())); }
    }
}

// ------------------------------------------------------------------ installation

/// Ferme le Fantôme lancé depuis l'un de ces dossiers, et attend qu'il soit parti. Un autre est laissé tranquille.
fn stop_running(dirs: &[PathBuf]) {
    unsafe {
        let Ok(h) = FindWindowW(w!("FantomeCentre"), None) else { return };
        if !running_dir().is_some_and(|r| dirs.iter().any(|d| same(d, &r))) { return; }
        let _ = PostMessageW(Some(h), crate::ui::WM_QUIT_APP, WPARAM(0), LPARAM(0));
        let end = Instant::now() + Duration::from_secs(8);
        while FindWindowW(w!("FantomeCentre"), None).is_ok() && Instant::now() < end { std::thread::sleep(Duration::from_millis(100)); }
        // Il redonne son fond à la barre juste après avoir fermé ses fenêtres.
        std::thread::sleep(Duration::from_millis(900));
    }
}

/// Réessaie un moment : un processus qui vient de quitter garde parfois son fichier quelques instants.
fn patient(mut f: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let mut last = Ok(());
    for _ in 0..20 {
        last = f();
        if last.is_ok() { break; }
        std::thread::sleep(Duration::from_millis(250));
    }
    last
}

fn modules(d: &Path) -> Vec<PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| {
        let n = e.file_name().to_string_lossy().to_lowercase();
        n.starts_with("fantome_tap") && n.ends_with(".dll")
    }).collect();
    v.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
    v.into_iter().map(|e| e.path()).collect()
}

/// L'Explorateur garde l'ancien module ouvert : le nouveau prend alors un autre nom, et l'appli prend le plus récent.
fn put_module(d: &Path) -> Result<(), String> {
    let old = modules(d);
    if old.last().and_then(|p| std::fs::read(p).ok()).is_some_and(|b| b == TAP) { return Ok(()); }
    let main = d.join("fantome_tap.dll");
    let ok = std::fs::write(&main, TAP).is_ok();
    let file = if ok { main } else {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|t| t.as_secs()).unwrap_or(0);
        let f = d.join(format!("fantome_tap-{t}.dll"));
        std::fs::write(&f, TAP).map_err(|e| format!("Module de la barre : {e}"))?;
        f
    };
    for p in old { if p != file { let _ = std::fs::remove_file(p); } }
    Ok(())
}

unsafe fn shortcut(exe: &Path, at: &Path) -> windows::core::Result<()> {
    let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
    l.SetPath(&HSTRING::from(exe.as_os_str()))?;
    l.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap_or(exe).as_os_str()))?;
    l.SetDescription(w!("Barre des tâches transparente et widgets"))?;
    l.cast::<IPersistFile>()?.Save(&HSTRING::from(at.as_os_str()), true)
}
fn links() -> [Option<PathBuf>; 2] {
    unsafe { [known(&FOLDERID_Programs).map(|p| p.join("Fantôme.lnk")), known(&FOLDERID_Desktop).map(|p| p.join("Fantôme.lnk"))] }
}

unsafe fn set_text(key: PCWSTR, name: &str, v: &str) {
    let v: Vec<u16> = v.encode_utf16().chain([0]).collect();
    let _ = RegSetKeyValueW(HKEY_CURRENT_USER, key, &HSTRING::from(name), REG_SZ.0, Some(v.as_ptr() as _), v.len() as u32 * 2);
}
unsafe fn set_number(key: PCWSTR, name: &str, v: u32) {
    let _ = RegSetKeyValueW(HKEY_CURRENT_USER, key, &HSTRING::from(name), REG_DWORD.0, Some(&v as *const u32 as _), 4);
}
unsafe fn get_text(key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut n = (buf.len() * 2) as u32;
    RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut n)).ok().ok()?;
    Some(String::from_utf16_lossy(&buf[..(n as usize / 2).saturating_sub(1)]))
}

fn install(auto: bool, desk: bool) -> Result<(), String> {
    let d = dir();
    std::fs::create_dir_all(&d).map_err(|e| format!("Dossier : {e}"))?;
    stop_running(&[d.clone()]);
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = d.join("Fantome.exe");
    patient(|| std::fs::copy(&me, &exe).map(|_| ())).map_err(|_| "Fantôme est encore ouvert : quitte-le, puis réessaie.".to_string())?;
    put_module(&d)?;
    let _ = std::fs::write(d.join("licences.txt"), LICENCES);
    let [menu, bureau] = links();
    unsafe {
        if let Some(m) = menu { shortcut(&exe, &m).map_err(|e| format!("Raccourci : {e}"))?; }
        if let Some(b) = bureau { if desk { let _ = shortcut(&exe, &b); } else { let _ = std::fs::remove_file(b); } }
        let size = std::fs::metadata(&exe).map(|m| m.len()).unwrap_or(0) + TAP.len() as u64;
        let q = format!("\"{}\"", exe.display());
        set_text(UNINSTALL, "DisplayName", "Fantôme");
        set_text(UNINSTALL, "DisplayVersion", env!("CARGO_PKG_VERSION"));
        set_text(UNINSTALL, "Publisher", "Fantôme");
        set_text(UNINSTALL, "DisplayIcon", &exe.display().to_string());
        set_text(UNINSTALL, "InstallLocation", &d.display().to_string());
        set_text(UNINSTALL, "UninstallString", &format!("{q} /desinstaller"));
        set_number(UNINSTALL, "EstimatedSize", (size / 1024) as u32);
        set_number(UNINSTALL, "NoModify", 1);
        set_number(UNINSTALL, "NoRepair", 1);
        if auto { set_text(RUN, "Fantome", &q); } else if get_text(RUN, w!("Fantome")).is_some_and(|v| v.to_lowercase().contains(&d.to_string_lossy().to_lowercase())) { let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Fantome")); }
    }
    Ok(())
}

/// Rend `true` s'il reste un fichier verrouillé, effacé au prochain démarrage de session.
fn uninstall() -> Result<bool, String> {
    let d = dir();
    stop_running(&[d.clone()]);
    let low = d.to_string_lossy().to_lowercase();
    unsafe {
        if get_text(RUN, w!("Fantome")).is_some_and(|v| v.to_lowercase().contains(&low)) { let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Fantome")); }
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, UNINSTALL);
    }
    for l in links().into_iter().flatten() { let _ = std::fs::remove_file(l); }
    let me = std::env::current_exe().ok();
    let mut locked = false;
    for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
        let p = e.path();
        if me.as_ref().is_some_and(|m| same(m, &p)) { continue; }
        if p.is_dir() { let _ = std::fs::remove_dir_all(&p); } else if patient(|| std::fs::remove_file(&p)).is_err() { locked = true; }
    }
    let q = format!("rmdir /s /q \"{}\"", d.display());
    // Le module reste ouvert par l'Explorateur jusqu'à la fin de la session : on le reprend à la suivante.
    if locked { unsafe { set_text(RUN_ONCE, "FantomeNettoyage", &format!("cmd.exe /c {q}")); } }
    SWEEP.with(|s| s.set(d.exists()));
    Ok(locked)
}

// ------------------------------------------------------------------ fenêtre

fn xy(l: LPARAM) -> (f32, f32) { ((l.0 & 0xffff) as u16 as i16 as f32, ((l.0 >> 16) & 0xffff) as u16 as i16 as f32) }

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
    let find = |s: &Setup, x: f32, y: f32| { let (x, y) = (x / s.scale, y / s.scale); s.spots.iter().find(|p| x >= p.x && x < p.x + p.w && y >= p.y && y < p.y + p.h).map(|p| p.act) };
    match m {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            with(|s| if let Some(d) = &s.dib { let _ = BitBlt(dc, 0, 0, d.w, d.h, Some(d.dc), 0, 0, SRCCOPY); });
            let _ = EndPaint(h, &ps);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_DESTROY => PostQuitMessage(0),
        WM_NCHITTEST => {
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            let (x, y) = (xy(l).0 - r.left as f32, xy(l).1 - r.top as f32);
            let mut drag = false;
            with(|s| drag = y < 92.0 * s.scale && find(s, x, y).is_none());
            return LRESULT(if drag { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_DPICHANGED => {
            let r = *(l.0 as *const RECT);
            let k = (wp.0 & 0xffff) as f32 / 96.0;
            with(|s| { s.scale = k; s.draw(); });
            let mut hh = H;
            with(|s| hh = s.h);
            let _ = SetWindowPos(h, None, r.left, r.top, (W * k).round() as i32, (hh * k).round() as i32, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => { let _ = DestroyWindow(h); }
        WM_SETCURSOR => {
            let mut over = false;
            with(|s| over = s.hover.is_some());
            let _ = SetCursor(LoadCursorW(None, if over { IDC_HAND } else { IDC_ARROW }).ok());
            return LRESULT(1);
        }
        WM_MOUSEMOVE => {
            let mut t = windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT { cbSize: std::mem::size_of::<windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT>() as u32, dwFlags: windows::Win32::UI::Input::KeyboardAndMouse::TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::TrackMouseEvent(&mut t);
            with(|s| { let (x, y) = xy(l); let n = find(s, x, y); if n != s.hover { s.hover = n; s.draw(); } });
        }
        0x02A3 /* WM_MOUSELEAVE */ => { with(|s| if s.hover.take().is_some() { s.draw() }); }
        WM_LBUTTONUP => {
            let mut a = None;
            with(|s| { let (x, y) = xy(l); a = find(s, x, y); });
            // Le choix d'un fichier fait tourner sa propre boucle : il se fait hors de la fenêtre en cours.
            if a == Some(Act::File) {
                let f = files::pick(h, None, &[("Réglages de Fantôme", "*.json")]);
                with(|s| { if f.is_some() { s.file = f; } s.draw(); });
            } else if let Some(a) = a { with(|s| s.act(a)); }
        }
        _ => return DefWindowProcW(h, m, wp, l),
    }
    LRESULT(0)
}
