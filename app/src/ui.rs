//! Fenêtres posées sur la barre, panneaux qui s'ouvrent au survol, clics.
use std::cell::RefCell;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use crate::config::{Config, Kind, COUNT};
#[path = "settings.rs"]
mod settings;
#[path = "lock.rs"]
mod lock;
use settings::{Tab, Win};
use crate::draw::*;
use crate::media::Cmd;
use crate::state::*;
use crate::{apps, bars, clear, files, media, sensors};
use windows::core::{s, w, Result, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_SETTINGS: u32 = WM_APP + 4;
const WM_SHUT: u32 = WM_APP + 5;
/// Demande de fermeture propre (installation d'une nouvelle version, désinstallation).
pub const WM_QUIT_APP: u32 = WM_APP + 6;
/// Choix d'un fichier, hors du message en cours : 1 enregistrer les réglages, 2 les charger, 3 une image perso.
const WM_PICK: u32 = WM_APP + 7;
/// L'image de l'écran de verrouillage est posée (ou refusée).
const WM_LOCKED: u32 = WM_APP + 8;

const IC_PAUSE: char = '\u{e39e}';
const IC_PLAY: char = '\u{e3d0}';
const IC_NEXT: char = '\u{e5a6}';
const IC_PREV: char = '\u{e5a4}';
const IC_SHUFFLE: char = '\u{e422}';
const IC_REPEAT: char = '\u{e3f6}';
const IC_ONCE: char = '\u{e3f8}';
const IC_LOUD: char = '\u{e44a}';
const IC_MUTE: char = '\u{e45c}';
const IC_NOTES: char = '\u{e340}';
const IC_SPOTIFY: char = '\u{e66e}';
const IC_RAM: char = '\u{e9c4}';
const IC_GPU: char = '\u{e612}';
const IC_WIFI: char = '\u{e4ea}';
const IC_OFF: char = '\u{e4f2}';
const IC_DOWN: char = '\u{e03e}';
const IC_SEND: char = '\u{e08e}';
const IC_GAME: char = '\u{e26e}';
const IC_GEAR: char = '\u{e272}';
const IC_CHECK: char = '\u{e182}';
const IC_UP: char = '\u{e13c}';
const IC_DISK: char = '\u{e29e}';
/// Dessins au choix, dans l'ordre de `SLOTS`. Le premier de la batterie et du son suit leur niveau.
const GLYPHS: [[char; 8]; 9] = [
    [IC_RAM, '\u{e610}', '\u{e466}', '\u{e628}', '\u{e000}', '\u{e1da}', '\u{e1de}', '\u{e9c2}'],
    [IC_GPU, '\u{e5c6}', '\u{e32e}', '\u{e624}', '\u{e2de}', '\u{e628}', '\u{e242}', '\u{e560}'],
    [IC_WIFI, '\u{e288}', '\u{e000}', '\u{e0f2}', '\u{e098}', '\u{e28c}', '\u{e142}', '\u{edde}'],
    [IC_GAME, '\u{ea5e}', '\u{e3fe}', '\u{e5ba}', '\u{e46a}', '\u{e62a}', '\u{e67e}', '\u{e1d6}'],
    ['\u{e610}', '\u{e9c2}', '\u{e5e4}', '\u{ee74}', '\u{e628}', '\u{e2de}', '\u{e762}', '\u{e000}'],
    ['\u{e0c2}', '\u{e2de}', '\u{e946}', '\u{eb5a}', '\u{e7c4}', '\u{e2da}', '\u{e472}', '\u{e3da}'],
    [IC_DISK, '\u{e2a0}', '\u{e1de}', '\u{e248}', '\u{e24a}', '\u{e00c}', '\u{e564}', '\u{e1da}'],
    ['\u{e098}', '\u{e20c}', '\u{e1ac}', IC_DOWN, '\u{ea9a}', '\u{e154}', '\u{e408}', '\u{e3fc}'],
    [IC_LOUD, '\u{e2a6}', '\u{e33c}', '\u{e802}', '\u{ebbc}', '\u{e326}', '\u{ecac}', '\u{e432}'],
];
const RED: Rgba = [1.0, 0.42, 0.37, 1.0];
const INK: Rgba = [0.059, 0.059, 0.063, 1.0];
const FAINT: Rgba = white(0.5);

/// Icône du temps qu'il fait.
fn sky(code: i64, day: bool) -> char {
    match (code, day) {
        (0, true) => '\u{e472}', (0, false) => '\u{e330}',
        (1 | 2, true) => '\u{e540}', (1 | 2, false) => '\u{e53e}',
        (45 | 48, _) => '\u{e53c}', (51..=67 | 80..=82, _) => '\u{e1b4}', (71..=77 | 85 | 86, _) => '\u{e1b8}', (95..=99, _) => '\u{e1b2}',
        _ => '\u{e1aa}',
    }
}

#[derive(Clone, PartialEq, Debug)]
enum Act { Panel(Kind), Settings, Toggle, Next, Prev, Shuffle, Repeat, Open, Seek, Level, Pick(String), Game, Row(String), Kill(String), /** Volume du PC. */ Pc, Mute, Uri(&'static str), Drive(String) }
struct Hit { x: f32, y: f32, w: f32, h: f32, act: Act }

struct Strip {
    hwnd: HWND, viz: HWND, left: bool, bar: Bar, scale: f32, x: i32, w: i32, hits: Vec<Hit>, hover: Option<Act>,
    /// Place de chaque widget, celui sous la souris, et leur avancée (0 à 1).
    zones: Vec<(Kind, f32, f32)>, over: Option<Kind>, lift: [f32; COUNT],
    shown: String, viz_at: (i32, i32), viz_dib: Option<Dib>, viz_on: bool,
}
/// `anchor` : centre du widget, en points depuis la gauche de la barre. `x` glisse vers `to.0`, `slide` va de 0 à 1 à l'ouverture.
struct Panel { hwnd: HWND, page: Kind, bar: Bar, anchor: f32, scale: f32, dib: Option<Dib>, hits: Vec<Hit>, hover: Option<Act>, x: f32, to: (i32, i32), slide: f32, at: (i32, i32) }
/// Glissière tenue à la souris : position et largeur de la piste, valeur de 0 à 1.
struct Drag { act: Act, x: f32, w: f32, v: f32 }

struct Ui {
    s: S, cfg: Config, p: Painter, tx: Sender<Cmd>,
    strips: Vec<Strip>, panel: Option<Panel>, win: Option<Win>, tab: Tab, drag: Option<Drag>,
    /// Widget survolé (barre, lequel, depuis quand), et depuis quand la souris a quitté le panneau.
    aim: Option<(isize, Kind, Instant)>, away: Option<Instant>, ticking: bool, last: Instant,
    edit: Option<String>, city_bad: bool, city_busy: bool, playing: bool, auto: bool, clear: Option<clear::Link>, falls: Vec<Instant>,
    /// Processus de l'Explorateur qui affiche la barre.
    shell: u32,
    /// Appli dont on a demandé la fermeture une première fois : le second clic confirme.
    sure: Option<String>,
    /// Widget choisi dans l'onglet Icônes, images perso (par widget) et dernier message des réglages.
    slot: usize, icons: Vec<Option<Vec<u8>>>, note: Option<String>,
    /// Le refus de Windows a déjà été montré.
    warned: bool,
    /// Fond posé sur chaque barre (fenêtre, effet, quand).
    backs: Vec<(isize, (u32, u32), Instant)>,
    /// Prochaine image de l'écran de verrouillage, et son aperçu dans les réglages.
    lock_due: Option<Instant>,
    lock_thumb: Option<lock::Shot>,
    /// Taille de chaque widget posé (avant son échelle), et celui qu'on règle.
    lock_dims: Vec<(f32, f32)>,
    lock_sel: Option<usize>,
}

thread_local! { static UI: RefCell<Option<Ui>> = const { RefCell::new(None) }; }

fn comma(v: f64, d: usize) -> String { format!("{v:.d$}").replace('.', ",") }
fn gb(b: u64) -> f64 { b as f64 / (1u64 << 30) as f64 }
fn size(b: u64) -> String { if b >= 1 << 30 { format!("{} Go", comma(gb(b), 1)) } else { format!("{} Mo", b >> 20) } }
fn rate(b: f64) -> String { if b >= 1048576.0 { format!("{} Mo/s", comma(b / 1048576.0, 1)) } else { format!("{} Ko/s", (b / 1024.0).round()) } }
fn time(s: f64) -> String { format!("{}:{:02}", s as u64 / 60, s as u64 % 60) }

pub fn start() -> Result<()> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
        for (name, f) in [(w!("FantomeCentre"), center_proc as Proc), (w!("FantomeBarre"), strip_proc as Proc), (w!("FantomePanneau"), panel_proc as Proc), (w!("FantomeReglages"), settings::win_proc as Proc)] {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(f), hInstance: inst.into(), lpszClassName: name, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() });
        }
        let center = CreateWindowExW(WS_EX_TOOLWINDOW, w!("FantomeCentre"), w!("Fantôme"), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst.into()), None)?;
        let s = Shared::new();
        s.ui.store(center.0 as isize, Ordering::Relaxed);
        let cfg = Config::load();
        { let mut d = s.lock(); d.city = Some(cfg.city.clone()); d.fahrenheit = cfg.fahrenheit; }
        let (tx, rx) = std::sync::mpsc::channel();
        let clear = link(&cfg, false);
        let ui = Ui { s: s.clone(), cfg, p: Painter::new()?, tx, strips: vec![], panel: None, win: None, tab: Tab::Look, drag: None, aim: None, away: None, ticking: false, last: Instant::now(), edit: None, city_bad: false, city_busy: false, playing: false, auto: autostart(None), clear, falls: vec![], shell: clear::explorer_pid(), sure: None, slot: 0, icons: load_icons(), note: None, warned: false, backs: vec![], lock_due: None, lock_thumb: None, lock_dims: vec![], lock_sel: None };
        UI.with(|u| *u.borrow_mut() = Some(ui));
        // Le temps que les mesures arrivent.
        with(|u| if u.cfg.lock.on { u.lock_soon(Duration::from_secs(20)); });
        let _ = windows::Win32::System::RemoteDesktop::WTSRegisterSessionNotification(center, windows::Win32::System::RemoteDesktop::NOTIFY_FOR_THIS_SESSION);
        bars::start(s.clone());
        sensors::start(s.clone());
        media::start(s, rx);
        SetTimer(Some(center), 1, 1000, None);
        let _ = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        let _ = SetWinEventHook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND, None, Some(foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        let _ = SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(moved), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
    }
    Ok(())
}

/// Liaison avec la vraie barre, si un réglage en a besoin.
fn link(c: &Config, wait: bool) -> Option<clear::Link> { (c.clear || c.dock).then(|| clear::start(c, wait)) }

/// Rend son fond à la barre avant de partir.
pub fn stop() {
    UI.with(|u| if let Ok(mut u) = u.try_borrow_mut() { if let Some(x) = u.as_mut() {
        x.clear = None;
        // La barre retrouve son propre fond.
        for b in x.s.lock().bars.iter() { accent(HWND(b.hwnd as _), 0, 0); }
    } });
    std::thread::sleep(Duration::from_millis(600));
}

unsafe extern "system" fn foreground(_: HWINEVENTHOOK, e: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    with(|u| { if e == EVENT_SYSTEM_FOREGROUND { u.keep_above(); } u.bar_backs(); });
}
/// Une fenêtre change de taille ou de place : peut-être agrandie, ou rendue à sa taille.
unsafe extern "system" fn moved(_: HWINEVENTHOOK, _: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object != 0 || h.is_invalid() || GetAncestor(h, GA_ROOT) != h { return; }
    let tray = matches!(crate::bars::class_of(h).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd");
    with(|u| { if tray { u.follow(h); } u.bar_backs(); });
}

/// La fenêtre du dessus, sur l'écran de cette barre, est agrandie. Celles qui restent agrandies
/// derrière une autre, ou derrière le bureau affiché (Windows + D), ne comptent pas.
fn maximized_on(b: &Bar) -> bool {
    struct Q { mon: HMONITOR, found: bool }
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let q = &mut *(l.0 as *mut Q);
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) != q.mon { return true.into(); }
        let class = bars::class_of(h);
        // Le bureau passé devant : rien d'agrandi en vue.
        if matches!(class.as_str(), "Progman" | "WorkerW") { return false.into(); }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) != 0 || class.starts_with("Shell_") || class.starts_with("Fantome") { return true.into(); }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as _, 4);
        if cloaked != 0 { return true.into(); }
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        if r.right - r.left < 120 || r.bottom - r.top < 80 { return true.into(); }
        // La première vraie fenêtre décide.
        q.found = IsZoomed(h).as_bool();
        false.into()
    }
    unsafe {
        let mut q = Q { mon: MonitorFromRect(&b.rect, MONITOR_DEFAULTTONEAREST), found: false };
        let _ = EnumWindows(Some(each), LPARAM(&mut q as *mut Q as isize));
        q.found
    }
}

/// Faux si l'interface est déjà occupée (message reçu pendant un autre).
fn with(f: impl FnOnce(&mut Ui)) -> bool {
    UI.with(|u| match u.try_borrow_mut() { Ok(mut g) => { if let Some(x) = g.as_mut() { f(x); } true } Err(_) => false })
}

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Lit (None) ou change le lancement avec Windows ; renvoie l'état.
fn autostart(set: Option<bool>) -> bool {
    unsafe {
        match set {
            Some(true) => {
                let v: Vec<u16> = format!("\"{}\"", std::env::current_exe().unwrap_or_default().display()).encode_utf16().chain([0]).collect();
                let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("Fantome"), REG_SZ.0, Some(v.as_ptr() as _), v.len() as u32 * 2);
            }
            Some(false) => { let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Fantome")); }
            None => {}
        }
        RegGetValueW(HKEY_CURRENT_USER, RUN, w!("Fantome"), RRF_RT_REG_SZ, None, None, None).is_ok()
    }
}

/// Flou derrière les panneaux, teinté très légèrement. L'effet officiel de Windows 11 devient un gris plein
/// dès que la fenêtre n'est pas active ; celui-ci (non documenté, celui du menu Démarrer) reste du verre.
fn frost(h: HWND) { accent(h, 4, 0x59_14_12_12); }

/// Effet de fond d'une fenêtre, même d'un autre programme (la barre) : 0 aucun, 2 couleur, 4 flou.
/// `color` : 0xAABBGGRR.
fn accent(h: HWND, state: u32, color: u32) {
    #[repr(C)]
    struct Accent { state: u32, flags: u32, color: u32, anim: u32 }
    #[repr(C)]
    struct Attribute { id: u32, data: *mut Accent, size: usize }
    type Set = unsafe extern "system" fn(HWND, *mut Attribute) -> BOOL;
    unsafe {
        let Ok(user) = GetModuleHandleW(w!("user32.dll")) else { return };
        let Some(f) = GetProcAddress(user, s!("SetWindowCompositionAttribute")) else { return };
        let set: Set = std::mem::transmute(f);
        let mut a = Accent { state, flags: if state == 0 { 0 } else { 2 }, color, anim: 0 };
        let _ = set(h, &mut Attribute { id: 19, data: &mut a, size: std::mem::size_of::<Accent>() });
    }
}

fn show(h: HWND, on: bool) { unsafe { let _ = ShowWindow(h, if on { SW_SHOWNOACTIVATE } else { SW_HIDE }); } }
fn to_top(h: HWND) { unsafe { let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); } }

impl Ui {
    fn accent(&self) -> Rgba { hex(&self.cfg.accent) }
    /// Le widget affiché juste avant, du même côté : c'est avec lui qu'on échange sa place.
    fn before(&self, i: usize) -> Option<usize> { let w = &self.cfg.widgets; (0..i).rev().find(|j| w[*j].on && w[*j].left == w[i].left) }
    fn after(&self, i: usize) -> Option<usize> { let w = &self.cfg.widgets; (i + 1..w.len()).find(|j| w[*j].on && w[*j].left == w[i].left) }

    // -------------------------------------------------------------- allure des widgets

    /// Agrandissement choisi.
    fn grow(&self) -> f32 { [0.88, 1.0, 1.12][self.cfg.look.size as usize] }
    /// Couleur d'un widget : celle de son icône, puis celle de sa jauge.
    fn tint(&self, k: Kind) -> (Rgba, Rgba) {
        match self.cfg.look.tint {
            0 => (TEXT, self.accent()),
            1 => (self.accent(), self.accent()),
            _ => { let c = hex(match k { Kind::Meteo => "#ffd166", Kind::Musique => "#7ee0a1", Kind::Ram => "#7cc7ff", Kind::Gpu => "#ff9d6e", Kind::Reseau => "#a8e05f", Kind::Jeu => "#ff8fb1",
                Kind::Cpu => "#c3a6ff", Kind::Batterie => "#5eead4", Kind::Disque => "#f0b37e", Kind::Debit => "#6e8bff", Kind::Son => "#ff7dd1" }); (c, c) }
        }
    }
    /// Dessin choisi pour un widget.
    fn choice(&self, k: Kind) -> char {
        let i = k.slot().unwrap_or(3);
        GLYPHS[i][self.cfg.look.glyphs[i].min(7) as usize]
    }
    /// Pareil, mais la batterie et le son montrent leur niveau quand on a gardé leur premier dessin.
    fn live(&self, k: Kind, d: &Data) -> char {
        let first = k.slot().is_some_and(|i| self.cfg.look.glyphs[i] == 0);
        match (k, first) {
            (Kind::Batterie, true) => match &d.battery {
                Some(b) if b.charging => '\u{e0ba}',
                Some(b) => match b.percent { 90.. => '\u{e0c0}', 60.. => '\u{e0c2}', 35.. => '\u{e0c6}', 12.. => '\u{e0c4}', _ => '\u{e0be}' },
                None => '\u{e0c2}',
            },
            (Kind::Son, true) => match &d.sound { Some(s) if s.muted => IC_MUTE, Some(s) if s.level < 0.01 => '\u{e44e}', Some(s) if s.level < 0.4 => '\u{e44c}', _ => IC_LOUD },
            _ => self.choice(k),
        }
    }
    /// Image perso d'un widget.
    fn custom(&self, k: Kind) -> Option<&[u8]> { k.slot().and(self.icons.get(k as usize)).and_then(|i| i.as_deref()) }
    /// L'icône d'un widget sur la barre : son image perso, sinon le dessin.
    fn mark(&self, k: Kind, g: char, x: f32, w: f32, size: f32, c: Rgba) {
        match self.custom(k) {
            Some(px) => { let s = size * 1.1; self.p.image(px, files::SIDE, x + (w - s) / 2.0, 24.0 - s / 2.0, s, s, s * 0.24, 1.0); }
            None => self.p.bar_icon(g, x, w, size, c),
        }
    }
    /// Applique la famille d'icônes choisie au dessin qui suit ; `plain` la retire.
    fn dress(&self) {
        self.p.pack.set(self.cfg.look.pack);
        self.p.second.set((self.cfg.look.tint == 0).then(|| self.accent()));
    }
    fn plain(&self) { self.p.pack.set(0); self.p.second.set(None); }

    /// Icône, valeur et légende d'un widget dans le style demandé. `v` : remplissage de 0 à 1, négatif quand il n'y en a pas.
    #[allow(clippy::too_many_arguments)]
    fn gauge(&self, style: u8, k: Kind, x: f32, w: f32, compact: bool, g: char, v: f32, a: &str, b: &str, past: &[f32]) {
        let p = &self.p;
        let (ic, fill) = self.tint(k);
        let cx = x + 23.0;
        let two = |at: f32| if !compact {
            p.bar_text(a, at, 7.0, w - (at - x) - 4.0, 18.0, 13.0, 600, TEXT, Align::Left);
            p.bar_text(b, at, 24.0, w - (at - x) - 4.0, 15.0, 11.0, 400, DIM, Align::Left);
        };
        match style {
            // Jauge en barre sous la valeur.
            1 if v >= 0.0 => {
                let (bx, by, bw) = if compact { (x + 11.0, 37.0, 24.0) } else { (x + 44.0, 30.0, w - 52.0) };
                if compact { p.zoom_in(0.0, -3.0, || self.mark(k, g, cx - 14.0, 28.0, 19.0, ic)); } else { self.mark(k, g, cx - 14.0, 28.0, 21.0, ic); p.bar_text(a, x + 44.0, 8.0, w - 48.0, 18.0, 13.0, 600, TEXT, Align::Left); }
                p.rect(bx, by, bw, 4.0, 2.0, white(0.22));
                p.rect(bx, by, (bw * v.min(1.0)).max(4.0), 4.0, 2.0, fill);
            }
            // Courbe des dernières mesures.
            2 if past.len() > 1 => {
                p.rect(x + 7.0, 10.0, 32.0, 28.0, 6.0, white(0.08));
                p.graph(x + 8.0, 12.0, 30.0, 25.0, past, fill);
                two(x + 46.0);
            }
            // Icône dans une pastille pleine.
            3 => {
                let plain = self.cfg.look.tint == 0;
                p.rect(x + 8.0, 9.0, 30.0, 30.0, 9.0, if plain { white(0.17) } else { fill });
                if self.custom(k).is_some() { self.mark(k, g, cx - 15.0, 30.0, 18.0, TEXT); } else if plain { p.bar_icon(g, cx - 15.0, 30.0, 18.0, TEXT); } else { let s = p.second.replace(None); p.icon(g, cx - 15.0, 9.0, 30.0, 30.0, 18.0, INK); p.second.set(s); }
                two(x + 46.0);
            }
            // Rien que du texte.
            4 => {
                let c = if self.cfg.look.tint == 0 { TEXT } else { ic };
                if compact { p.bar_text(a, x, 15.0, w, 18.0, 12.0, 600, c, Align::Center); }
                else { p.bar_text(b, x + 10.0, 7.0, w - 14.0, 15.0, 11.0, 400, DIM, Align::Left); p.bar_text(a, x + 10.0, 21.0, w - 14.0, 19.0, 14.0, 600, c, Align::Left); }
            }
            _ => {
                if style == 0 && v >= 0.0 { p.ring(cx, 24.0, 13.0, 2.0, v, fill, white(0.2)); self.mark(k, g, cx - 13.0, 26.0, 14.0, ic); }
                else { self.mark(k, g, cx - 14.0, 28.0, 22.0, ic); }
                two(x + 44.0);
            }
        }
    }

    // -------------------------------------------------------------- fenêtres sur la barre

    fn rebuild(&mut self) {
        let list: Vec<Bar> = self.s.lock().bars.iter().filter(|b| b.main || self.cfg.second).copied().collect();
        let (panel, c) = (self.panel.as_ref().map(|p| p.bar.hwnd), cursor());
        self.strips.retain(|s| {
            let keep = list.iter().any(|b| b.hwnd == s.bar.hwnd);
            if !keep { unsafe { let _ = DestroyWindow(s.hwnd); let _ = DestroyWindow(s.viz); } }
            keep
        });
        for b in list {
            for left in [true, false] {
                if !self.strips.iter().any(|s| s.bar.hwnd == b.hwnd && s.left == left) {
                    let make = |ex: WINDOW_EX_STYLE| unsafe {
                        CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | ex, w!("FantomeBarre"), w!("Fantôme"), WS_POPUP, 0, 0, 1, 1, None, None, None, None)
                    };
                    let (Ok(hwnd), Ok(viz)) = (make(WINDOW_EX_STYLE(0)), make(WS_EX_TRANSPARENT)) else { continue };
                    self.strips.push(Strip { hwnd, viz, left, bar: b, scale: 1.0, x: 0, w: 0, hits: vec![], hover: None, zones: vec![], over: None, lift: [0.0; COUNT], shown: String::new(), viz_at: (0, 0), viz_dib: None, viz_on: false });
                }
                let Some(st) = self.strips.iter_mut().find(|s| s.bar.hwnd == b.hwnd && s.left == left) else { continue };
                let z = if left { b.left } else { b.right };
                st.bar = b;
                st.scale = b.dpi as f32 / 96.0;
                st.x = z.0;
                st.w = (z.1 - z.0).max(0);
                st.shown.clear();
                let on = st.wanted(panel, c);
                show(st.hwnd, on);
                // Une fenêtre cachée ne reçoit plus la sortie de la souris : on oublie le survol nous-mêmes.
                if !on { st.viz_on = false; show(st.viz, false); st.over = None; st.hover = None; st.lift = [0.0; COUNT]; }
            }
        }
        let gone = self.panel.as_ref().is_some_and(|p| !self.s.lock().bars.iter().any(|b| b.hwnd == p.bar.hwnd && b.rect == p.bar.rect && b.dpi == p.bar.dpi && !b.covered));
        if gone { self.close_panel(); }
        self.draw_strips();
        self.keep_above();
    }

    /// Barre masquée : les widgets partent avec elle quand la souris les quitte.
    fn tuck_sync(&mut self) {
        let (panel, c) = (self.panel.as_ref().map(|p| p.bar.hwnd), cursor());
        let mut redraw = false;
        for st in self.strips.iter_mut() {
            let on = st.wanted(panel, c);
            if on == unsafe { IsWindowVisible(st.hwnd).as_bool() } { continue; }
            show(st.hwnd, on);
            if on { st.shown.clear(); redraw = true; } else { st.viz_on = false; show(st.viz, false); st.over = None; st.hover = None; st.lift = [0.0; COUNT]; }
        }
        if redraw { self.draw_strips(); self.keep_above(); }
    }

    /// La barre sort ou rentre (masquage automatique) : les widgets suivent tout de suite.
    fn follow(&mut self, h: HWND) {
        let (r, tucked) = crate::bars::read(h);
        let changed = {
            let mut s = self.s.lock();
            match s.bars.iter_mut().find(|b| b.hwnd == h.0 as isize && b.rect == r) { Some(b) if b.tucked != tucked => { b.tucked = tucked; true } _ => false }
        };
        if changed { self.rebuild(); }
    }

    /// La barre repasse devant quand on clique dessus : on se remet au-dessus d'elle.
    fn keep_above(&self) {
        for s in &self.strips {
            unsafe {
                if !IsWindowVisible(s.hwnd).as_bool() { continue; }
                let mut h = GetWindow(HWND(s.bar.hwnd as _), GW_HWNDNEXT);
                for _ in 0..400 {
                    let Ok(x) = h else { break };
                    if x == s.hwnd { to_top(s.viz); to_top(s.hwnd); break; }
                    h = GetWindow(x, GW_HWNDNEXT);
                }
            }
        }
    }

    /// Un widget sans rien à dire disparaît : pas de musique, pas de widget Musique.
    fn alive(&self, k: Kind, d: &Data) -> bool {
        match k { Kind::Musique => d.media.is_some(), Kind::Meteo => d.weather.is_some(), Kind::Batterie => d.battery.is_some(), Kind::Disque => !d.disks.is_empty(), Kind::Son => d.sound.is_some(), _ => true }
    }

    /// `cap` : place laissée au titre de la musique.
    fn width(&self, k: Kind, compact: bool, cap: f32, d: &Data) -> f32 {
        let side = match self.cfg.look.style { 4 => 22.0, 2 | 3 => 56.0, _ => 54.0 };
        let two = |a: f32, b: f32| if compact { 46.0 } else { side + a.max(b) };
        match k {
            Kind::Meteo => d.weather.as_ref().map(|w| two(self.p.measure(&format!("{}°", w.temp), 13.0, 600), self.p.measure(w.label, 11.0, 400))).unwrap_or(0.0),
            Kind::Musique => d.media.as_ref().map(|m| {
                let t = self.p.measure(&m.title, 13.0, 600).max(self.p.measure(&m.artist, 11.0, 400));
                if compact { 80.0 } else { 148.0 + t.clamp(60.0, cap.max(60.0)) }
            }).unwrap_or(0.0),
            Kind::Ram => two(52.0, 0.0),
            // La barre a besoin d'un peu de longueur pour se lire.
            Kind::Gpu => two(if self.cfg.look.style == 1 { 40.0 } else { 30.0 }, 0.0),
            Kind::Reseau => two(40.0, 0.0),
            Kind::Jeu => 46.0,
            Kind::Cpu | Kind::Batterie | Kind::Son => two(40.0, 0.0),
            Kind::Disque => two(48.0, 0.0),
            Kind::Debit => two(56.0, 86.0),
        }
    }

    fn draw_strips(&mut self) {
        let shared = self.s.clone();
        let d = shared.lock();
        let mut strips = std::mem::take(&mut self.strips);
        for st in strips.iter_mut().filter(|s| s.usable()) { self.draw_strip(st, &d); }
        self.strips = strips;
    }

    fn draw_strip(&self, st: &mut Strip, d: &Data) {
        let zone = st.w as f32 / st.scale;
        let z = self.grow();
        let (pad, gap) = if st.left { (12.0, 4.0) } else { (14.0, 2.0) };
        let gap = gap + if self.cfg.look.back > 0 { 4.0 } else { 0.0 };
        let mut list: Vec<Kind> = self.cfg.widgets.iter().filter(|w| w.on && w.left == st.left && self.alive(w.kind, d)).map(|w| w.kind).collect();
        let total = |l: &[Kind], c: bool, cap: f32| l.iter().map(|k| self.width(*k, c, cap, d) * z).sum::<f32>() + gap * l.len().saturating_sub(1) as f32 + pad + 6.0;
        // S'il manque un peu de place, le titre de la musique raccourcit d'abord.
        let spare = zone - total(&list, false, 60.0);
        let cap = (60.0 + spare / z).clamp(60.0, 170.0);
        let compact = spare < 0.0;
        // Trop d'applis ouvertes : les widgets rétrécissent, puis s'effacent du moins utile au plus utile.
        for k in [Kind::Debit, Kind::Disque, Kind::Son, Kind::Batterie, Kind::Cpu, Kind::Reseau, Kind::Gpu, Kind::Meteo, Kind::Ram, Kind::Jeu, Kind::Musique] {
            if total(&list, compact, cap) > zone { list.retain(|x| *x != k); }
        }
        let used = total(&list, compact, cap);

        let volume = d.volume.filter(|v| v.1.elapsed() < Duration::from_millis(1300)).map(|v| v.0);
        let mut key = format!("{:?}{list:?}{compact}{zone}{cap}{:?}{}{volume:?}{}{:?}", self.cfg.look, st.hover, self.cfg.accent, st.scale, st.lift.map(|v| (v * 60.0) as i32));
        for k in &list { key += &self.facts(*k, d); }
        if key != st.shown {
            st.shown = key;
            let Ok(dib) = Dib::new(st.w, st.bar.rect.bottom - st.bar.rect.top) else { return };
            if self.p.begin(&dib, st.scale).is_err() { return; }
            st.hits.clear();
            st.zones.clear();
            self.dress();
            let mut x = if st.left { pad } else { zone - used + 6.0 };
            for (i, k) in list.iter().enumerate() {
                let base = self.width(*k, compact, cap, d);
                let w = base * z;
                // Le widget survolé s'avance et pousse un peu les autres, comme les icônes de la barre.
                let l = st.lift[*k as usize];
                let push: f32 = list.iter().enumerate().map(|(j, o)| st.lift[*o as usize] * if j < i { 5.0 } else if j > i { -5.0 } else { 0.0 }).sum();
                st.zones.push((*k, x, w));
                let cx = x + w / 2.0;
                self.p.zoom(cx, 24.0, z * (1.0 + 0.1 * l), push, -1.5 * l);
                let mut hits = vec![];
                self.draw_widget(*k, cx - base / 2.0, base, compact, d, volume, st.hover.as_ref(), l, &mut hits);
                self.p.unzoom();
                st.hits.extend(hits.into_iter().map(|h| Hit { x: cx + (h.x - cx) * z, w: h.w * z, ..h }));
                x += w + gap;
            }
            self.plain();
            self.p.end();
            dib.present(st.hwnd, st.x, st.bar.rect.top);
        }

        // Le visualiseur prend ce qui reste à gauche.
        let room = zone - used - 22.0;
        let viz = st.left && room > 80.0 && self.cfg.look.viz && self.cfg.widgets.iter().any(|w| w.kind == Kind::Musique && w.on);
        st.viz_at = if viz { (st.x + ((used + 8.0) * st.scale) as i32, (room * st.scale) as i32) } else { (0, 0) };
    }

    /// Ce qui est affiché : on ne redessine que si ça change.
    fn facts(&self, k: Kind, d: &Data) -> String {
        if self.cfg.look.style == 2 { if let Some(v) = past(k, d) { return format!("{}{v:.2?}", self.value(k, d)); } }
        self.value(k, d)
    }
    fn value(&self, k: Kind, d: &Data) -> String {
        match k {
            Kind::Meteo => format!("{:?}", d.weather.as_ref().map(|w| (w.temp, w.label, w.day))),
            Kind::Musique => format!("{:?}{}", d.media.as_ref().map(|m| (&m.title, &m.artist, m.playing)), d.cover.as_ref().map(|c| std::sync::Arc::as_ptr(c) as usize).unwrap_or(0)),
            Kind::Ram => format!("{:.1}", gb(d.ram.0)),
            Kind::Gpu => format!("{:?}", d.gpu.as_ref().map(|g| (g.temp, g.load / 2))),
            Kind::Reseau => format!("{:?}", d.net.ping),
            Kind::Jeu => format!("{}", self.playing),
            Kind::Cpu => format!("{}", (d.cpu * 100.0).round()),
            Kind::Batterie => format!("{:?}", d.battery.as_ref().map(|b| (b.percent, b.charging))),
            Kind::Disque => format!("{:?}", system_disk(d).map(|s| s.free >> 27)),
            Kind::Debit => format!("{}{}", rate(d.net.down), rate(d.net.up)),
            Kind::Son => format!("{:?}", d.sound.as_ref().map(|s| ((s.level * 100.0).round(), s.muted))),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_widget(&self, k: Kind, x: f32, w: f32, compact: bool, d: &Data, volume: Option<u32>, hover: Option<&Act>, lift: f32, hits: &mut Vec<Hit>) {
        let p = &self.p;
        let style = self.cfg.look.style;
        // Presque invisible au repos, mais assez pour recevoir la souris.
        p.rect(x, 3.0, w, 42.0, 10.0, white(0.006 + 0.1 * lift + if self.cfg.look.back == 1 { 0.09 } else { 0.0 }));
        if self.cfg.look.back > 0 { p.outline(x + 0.5, 3.5, w - 1.0, 41.0, 9.5, 1.0, white(if self.cfg.look.back == 1 { 0.12 } else { 0.3 })); }
        hits.push(Hit { x, y: 0.0, w, h: 48.0, act: Act::Panel(k) });
        let (ic, fill) = self.tint(k);
        let cx = x + 23.0;
        let two = |at: f32, w: f32, a: &str, b: &str| if !compact {
            p.bar_text(a, at, 7.0, w, 18.0, 13.0, 600, TEXT, Align::Left);
            p.bar_text(b, at, 24.0, w, 15.0, 11.0, 400, DIM, Align::Left);
        };
        let history = past(k, d).unwrap_or_default();
        let gauge = |g: char, v: f32, a: &str, b: &str| self.gauge(style, k, x, w, compact, g, v, a, b, &history);
        match k {
            Kind::Meteo => if let Some(m) = &d.weather { gauge(sky(m.code, m.day), -1.0, &format!("{}°", m.temp), m.label) },
            Kind::Musique => if let Some(m) = &d.media {
                match &d.cover {
                    Some(c) => p.image(&c.thumb.1, c.thumb.0, x + 8.0, 9.0, 30.0, 30.0, 6.0, 1.0),
                    None => { p.rect(x + 8.0, 9.0, 30.0, 30.0, 6.0, white(0.12)); p.bar_icon(if m.app == "Spotify" { IC_SPOTIFY } else { IC_NOTES }, x + 8.0, 30.0, 17.0, ic); }
                }
                if let Some(v) = volume {
                    if !compact {
                        p.bar_text(&format!("Volume {v} %"), x + 46.0, 7.0, w - 148.0, 18.0, 13.0, 600, TEXT, Align::Left);
                        p.rect(x + 46.0, 31.0, w - 152.0, 3.0, 1.5, white(0.22));
                        p.rect(x + 46.0, 31.0, (w - 152.0) * v as f32 / 100.0, 3.0, 1.5, fill);
                    }
                } else { two(x + 46.0, w - 148.0, &m.title, &m.artist); }
                let keys: &[(char, Act)] = &[(IC_PREV, Act::Prev), (if m.playing { IC_PAUSE } else { IC_PLAY }, Act::Toggle), (IC_NEXT, Act::Next)];
                let keys = if compact { &keys[1..2] } else { keys };
                let mut bx = x + w - 6.0 - 32.0 * keys.len() as f32;
                for (g, a) in keys {
                    if hover == Some(a) { p.rect(bx, 8.0, 32.0, 32.0, 16.0, white(0.16)); }
                    p.bar_icon(*g, bx, 32.0, 16.0, TEXT);
                    // Devant la zone du widget : un bouton gagne sur elle.
                    hits.insert(0, Hit { x: bx, y: 0.0, w: 32.0, h: 48.0, act: a.clone() });
                    bx += 32.0;
                }
            },
            Kind::Ram => gauge(self.choice(k), d.ram.0 as f32 / d.ram.1.max(1) as f32, &format!("{} Go", comma(gb(d.ram.0), 1)), "RAM"),
            Kind::Gpu => {
                let g = d.gpu.clone().unwrap_or_default();
                gauge(self.choice(k), g.load as f32 / 100.0, &g.temp.map(|t| format!("{t}°")).unwrap_or_else(|| format!("{} %", g.load)), "GPU");
            }
            Kind::Reseau => {
                // En barre : plus le ping est court, plus elle est pleine.
                let v = if style == 1 { d.net.ping.map(|v| 1.0 - v as f32 / 150.0).unwrap_or(0.0).max(0.0) } else { -1.0 };
                gauge(if d.net.ping.is_some() { self.choice(k) } else { IC_OFF }, v, &d.net.ping.map(|v| format!("{v} ms")).unwrap_or_else(|| "—".into()), "Ping");
            }
            Kind::Jeu => {
                if style == 4 { p.bar_text("Jeu", x, 15.0, w, 18.0, 13.0, 600, if self.playing { fill } else { TEXT }, Align::Center); return; }
                if style == 3 { self.gauge(3, k, x, w, true, self.choice(k), -1.0, "", "", &[]); if self.playing { p.outline(x + 6.0, 7.0, 34.0, 34.0, 11.0, 1.5, fill); } return; }
                if self.playing { p.ring(cx, 24.0, 15.0, 2.0, 1.0, fill, white(0.2)); }
                self.mark(k, self.choice(k), cx - 15.0, 30.0, if self.playing { 17.0 } else { 22.0 }, ic);
            }
            Kind::Cpu => gauge(self.live(k, d), d.cpu, &format!("{} %", (d.cpu * 100.0).round()), "CPU"),
            Kind::Batterie => if let Some(b) = &d.battery { gauge(self.live(k, d), b.percent as f32 / 100.0, &format!("{} %", b.percent), if b.charging { "Charge" } else { "Batterie" }) },
            Kind::Disque => if let Some(s) = system_disk(d) { gauge(self.live(k, d), 1.0 - s.free as f32 / s.total.max(1) as f32, &format!("{} Go", gb(s.free).round()), "libres") },
            Kind::Debit => gauge(self.live(k, d), -1.0, &rate(d.net.down), &format!("Envoi {}", rate(d.net.up))),
            Kind::Son => if let Some(s) = &d.sound {
                let t = if s.muted { "Muet".to_string() } else { format!("{} %", (s.level * 100.0).round()) };
                gauge(self.live(k, d), if s.muted { 0.0 } else { s.level }, &t, "Son");
            },
        }
    }

    fn draw_viz(&mut self) {
        let (bands, color) = { let d = self.s.lock(); (d.bands.clone(), d.cover.as_ref().and_then(|c| c.color)) };
        if bands.len() < BANDS { return; }
        let c = color.unwrap_or(self.accent());
        let alive = bands.iter().any(|b| *b > 0.01);
        for st in &mut self.strips {
            let on = alive && st.viz_at.1 > 0 && st.usable();
            if on {
                let h = (36.0 * st.scale) as i32;
                if st.viz_dib.as_ref().is_none_or(|d| d.w != st.viz_at.1 || d.h != h) { st.viz_dib = Dib::new(st.viz_at.1, h).ok(); }
                let Some(dib) = st.viz_dib.as_mut() else { continue };
                let (bw, step, w) = ((3.0 * st.scale).round().max(2.0) as i32, 8.0 * st.scale, dib.w);
                let n = (w as f32 / step) as usize;
                let a = 0.55f32;
                let px = u32::from_le_bytes([(c[2] * a * 255.0) as u8, (c[1] * a * 255.0) as u8, (c[0] * a * 255.0) as u8, (a * 255.0) as u8]);
                let buf = dib.pixels();
                buf.fill(0);
                for i in 0..n {
                    let at = i as f32 * (BANDS - 1) as f32 / (n.max(2) - 1) as f32;
                    let (lo, f) = (at as usize, at.fract());
                    let v = bands[lo] * (1.0 - f) + bands[(lo + 1).min(BANDS - 1)] * f;
                    let top = h - ((v * h as f32) as i32).clamp(if v > 0.01 { 2 } else { 0 }, h);
                    let x0 = (i as f32 * step) as i32;
                    for y in top..h {
                        for x in x0..(x0 + bw).min(w) {
                            // Coins du haut adoucis.
                            if y == top && bw > 2 && (x == x0 || x == x0 + bw - 1) { continue; }
                            buf[(y * w + x) as usize] = px;
                        }
                    }
                }
                dib.present(st.viz, st.viz_at.0, st.bar.rect.bottom - h);
            }
            if on != st.viz_on {
                st.viz_on = on;
                show(st.viz, on);
                if on { to_top(st.hwnd); }
            }
        }
    }

    // -------------------------------------------------------------- panneaux

    /// Ouvre un panneau au-dessus de `anchor`, ou transforme celui qui est déjà ouvert.
    fn open_panel(&mut self, page: Kind, bar: Bar, anchor: f32) {
        if self.panel.as_ref().is_some_and(|p| p.bar.hwnd != bar.hwnd) { self.close_panel(); }
        self.away = None;
        self.drag = None;
        let fresh = self.panel.is_none();
        if fresh {
            unsafe {
                let Ok(hwnd) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, w!("FantomePanneau"), w!("Fantôme"), WS_POPUP, bar.rect.left, bar.rect.top, 10, 10, None, None, None, None) else { return };
                let set = |a: DWMWINDOWATTRIBUTE, v: i32| { let _ = DwmSetWindowAttribute(hwnd, a, &v as *const _ as _, 4); };
                set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
                set(DWMWA_WINDOW_CORNER_PREFERENCE, [DWMWCP_DONOTROUND, DWMWCP_ROUNDSMALL, DWMWCP_ROUND][self.cfg.menu.corner.min(2) as usize].0);
                set(DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE as i32);
                set(DWMWA_TRANSITIONS_FORCEDISABLED, 1);
                let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 });
                frost(hwnd);
                let (scale, slide) = (bar.dpi as f32 / 96.0 * [0.9, 1.0, 1.12][self.cfg.menu.size.min(2) as usize], if self.cfg.menu.slide { 0.0 } else { 1.0 });
                self.panel = Some(Panel { hwnd, page, bar, anchor, scale, dib: None, hits: vec![], hover: None, x: f32::NAN, to: (0, 0), slide, at: (0, 0) });
            }
        } else if let Some(p) = self.panel.as_mut() { p.page = page; p.anchor = anchor; p.hover = None; }
        self.s.want_apps.store(matches!(page, Kind::Ram | Kind::Jeu), Ordering::Relaxed);
        self.s.open.store(true, Ordering::Relaxed);
        let music = page == Kind::Musique;
        self.s.want_level.store(music, Ordering::Relaxed);
        if music { let _ = self.tx.send(Cmd::Look); }
        self.draw_panel();
        if let (true, Some(p)) = (fresh, &self.panel) {
            unsafe {
                // Au survol, le panneau ne prend pas la main : on peut continuer à taper ou à jouer.
                let _ = ShowWindow(p.hwnd, SW_SHOWNOACTIVATE);
                // Ouvert d'un clic : il prend la main, et se ferme quand on clique ailleurs.
                if self.cfg.menu.click { let _ = SetForegroundWindow(p.hwnd); }
            }
        }
        self.wake();
    }

    fn close_panel(&mut self) {
        self.drag = None;
        self.away = None;
        for f in [&self.s.want_apps, &self.s.open, &self.s.want_level] { f.store(false, Ordering::Relaxed); }
        if let Some(p) = self.panel.take() { unsafe { let _ = DestroyWindow(p.hwnd); } }
        self.tuck_sync();
        self.wake();
    }

    fn draw_panel(&mut self) {
        let Some(mut pn) = self.panel.take() else { return };
        let w = if pn.page == Kind::Musique { 348.0 } else { 316.0 };
        let scale = pn.scale;
        let px = |v: f32| (v * scale).round() as i32;
        // Premier passage pour connaître la hauteur, second pour dessiner.
        let mut h = 100.0;
        if let Ok(tmp) = Dib::new(1, 1) {
            if self.p.begin(&tmp, 1.0).is_ok() { h = self.page(&mut pn, w, 100.0) + 16.0; self.p.end(); }
        }
        if let Ok(dib) = Dib::new(px(w), px(h)) {
            if self.p.begin(&dib, scale).is_ok() {
                self.page(&mut pn, w, h);
                self.p.end();
            }
            let (l, r) = (pn.bar.rect.left + px(8.0), pn.bar.rect.right - px(8.0) - dib.w);
            let x = (pn.bar.rect.left + px(pn.anchor) - dib.w / 2).clamp(l, r.max(l));
            pn.to = (x, pn.bar.rect.top - px(10.0) - dib.h);
            if pn.x.is_nan() || !self.cfg.menu.slide { pn.x = x as f32; }
            let same = pn.dib.as_ref().is_some_and(|d| d.w == dib.w && d.h == dib.h);
            pn.dib = Some(dib);
            self.place(&mut pn, !same);
            unsafe { let _ = InvalidateRect(Some(pn.hwnd), None, false); }
        }
        self.panel = Some(pn);
    }

    /// Position du panneau à cet instant de son animation.
    fn place(&self, pn: &mut Panel, resized: bool) {
        let Some(d) = &pn.dib else { return };
        let at = (pn.x.round() as i32, pn.to.1 + ((1.0 - pn.slide) * 14.0 * pn.scale).round() as i32);
        if at == pn.at && !resized { return; }
        pn.at = at;
        unsafe { let _ = SetWindowPos(pn.hwnd, Some(HWND_TOPMOST), at.0, at.1, d.w, d.h, SWP_NOACTIVATE); }
    }

    // -------------------------------------------------------------- survol

    /// Lance l'horloge des animations ; elle s'arrête d'elle-même quand plus rien ne bouge.
    fn wake(&mut self) {
        if self.ticking { return; }
        self.ticking = true;
        self.last = Instant::now();
        unsafe { SetTimer(Some(HWND(self.s.ui.load(Ordering::Relaxed) as _)), 2, 10, None); }
    }

    fn tick(&mut self) {
        let dt = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        let ease = 1.0 - (-dt * 20.0).exp();
        let shown = self.panel.as_ref().map(|p| (p.bar.hwnd, p.page));

        let mut moving = false;
        for st in &mut self.strips {
            for (i, v) in st.lift.iter_mut().enumerate() {
                let on = st.over.is_some_and(|k| k as usize == i) || (st.over.is_none() && shown.is_some_and(|(b, k)| b == st.bar.hwnd && k as usize == i));
                let to = if on { 1.0 } else { 0.0 };
                if *v == to { continue; }
                *v += (to - *v) * ease;
                if (*v - to).abs() < 0.01 { *v = to; }
                moving = true;
            }
        }
        if moving { self.draw_strips(); }
        if let Some(mut p) = self.panel.take() {
            if p.slide < 1.0 { p.slide += (1.0 - p.slide) * ease; if p.slide > 0.99 { p.slide = 1.0; } moving = true; }
            let gap = p.to.0 as f32 - p.x;
            if gap != 0.0 { p.x = if gap.abs() < 1.0 { p.to.0 as f32 } else { p.x + gap * ease }; moving = true; }
            self.place(&mut p, false);
            self.panel = Some(p);
        }

        // Le widget survolé ouvre son panneau ; l'attente évite de l'ouvrir en ne faisant que passer.
        let over = self.strips.iter().filter(|s| s.usable()).find_map(|s| {
            // Un widget peut disparaître sous la souris (fin de la musique).
            let z = s.zones.iter().find(|z| Some(z.0) == s.over)?;
            Some((s.bar, z.0, (s.x - s.bar.rect.left) as f32 / s.scale + z.1 + z.2 / 2.0))
        });
        match over {
            Some((bar, k, anchor)) => {
                if !self.aim.is_some_and(|a| a.0 == bar.hwnd && a.1 == k) { self.aim = Some((bar.hwnd, k, Instant::now())); }
                let wait = if shown.is_some() { 70 } else { 130 };
                let ready = self.aim.is_some_and(|a| a.2.elapsed() > Duration::from_millis(wait));
                if ready && self.drag.is_none() && shown != Some((bar.hwnd, k)) && !self.cfg.menu.click {
                    self.open_panel(k, bar, anchor);
                    return;
                }
            }
            None => self.aim = None,
        }
        // Le panneau se ferme quand la souris n'est ni sur lui, ni sur son widget, ni entre les deux.
        if let (Some(p), false) = (&self.panel, self.drag.is_some()) {
            let mut c = POINT::default();
            let mut r = RECT::default();
            unsafe { let _ = GetCursorPos(&mut c); let _ = GetWindowRect(p.hwnd, &mut r); }
            let m = (8.0 * p.scale) as i32;
            let inside = c.x >= r.left - m && c.x < r.right + m && c.y >= r.top - m && c.y < p.bar.rect.top + m / 4;
            // Ouvert d'un clic et au premier plan : il attend qu'on clique ailleurs.
            let held = self.cfg.menu.click && unsafe { GetForegroundWindow() } == p.hwnd;
            if inside || over.is_some() || held { self.away = None; }
            else if self.away.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(220) { self.close_panel(); return; }
        }
        if !moving && self.panel.is_none() && self.aim.is_none() {
            self.ticking = false;
            unsafe { let _ = KillTimer(Some(HWND(self.s.ui.load(Ordering::Relaxed) as _)), 2); }
        }
    }

    /// Déplace la glissière tenue ; `end` : la souris vient d'être relâchée.
    fn slide(&mut self, x: f32, end: bool) {
        let Some(g) = self.drag.as_mut() else { return };
        g.v = ((x - g.x) / g.w).clamp(0.0, 1.0);
        let (act, v) = (g.act.clone(), g.v);
        if act == Act::Level { self.s.lock().level = Some(v); let _ = self.tx.send(Cmd::Level(v)); }
        if act == Act::Pc { let s = sensors::sound(Some(v), None); if s.is_some() { self.s.lock().sound = s; } self.draw_strips(); }
        if end {
            if act == Act::Seek {
                let mut d = self.s.lock();
                if let Some(m) = d.media.as_mut() { m.pos = v as f64 * m.len; m.at = Instant::now(); let _ = self.tx.send(Cmd::Seek(m.pos)); }
            }
            self.drag = None;
        }
        self.draw_panel();
    }

    // -------------------------------------------------------------- contenu des panneaux

    /// Dessine une page et rend sa hauteur. `h` : hauteur totale, pour le fond.
    fn page(&self, pn: &mut Panel, w: f32, h: f32) -> f32 {
        let shared = self.s.clone();
        let d = shared.lock();
        self.page_in(pn, w, h, &d)
    }
    /// Pareil, avec les mesures déjà en main (le verrou ne se reprend pas).
    fn page_in(&self, pn: &mut Panel, w: f32, h: f32, d: &Data) -> f32 {
        let p = &self.p;
        let hover = pn.hover.clone();
        pn.hits.clear();
        let hits = &mut pn.hits;
        let inner = w - 32.0;
        let accent = self.accent();
        let ink = INK;
        let over = |a: &Act| hover.as_ref() == Some(a);
        // Fond : verre, teinté par la pochette dans le panneau Musique.
        self.panel_back(w, h, if pn.page == Kind::Musique { d.cover.as_deref() } else { None });
        {
            let a = Act::Settings;
            let x = w - 42.0;
            if over(&a) { p.rect(x, 10.0, 30.0, 30.0, 15.0, white(0.13)); }
            p.icon(IC_GEAR, x, 10.0, 30.0, 30.0, 16.0, if over(&a) { TEXT } else { FAINT });
            hits.push(Hit { x, y: 10.0, w: 30.0, h: 30.0, act: a });
        }
        let title = |a: &str| p.text(a, 16.0, 16.0, inner - 40.0, 18.0, 13.0, 500, DIM, Align::Left);
        // Grand chiffre, sa légende, et une valeur à droite.
        let big = |v: &str, sub: &str, right: &str, note: &str| {
            let n = p.measure(v, 34.0, 600);
            p.text(v, 16.0, 40.0, n + 4.0, 42.0, 34.0, 600, TEXT, Align::Left);
            p.text(sub, 24.0 + n, 56.0, 130.0, 18.0, 13.0, 400, DIM, Align::Left);
            p.text(right, w - 136.0, 44.0, 120.0, 18.0, 14.0, 600, TEXT, Align::Right);
            p.text(note, w - 136.0, 62.0, 120.0, 16.0, 12.0, 400, DIM, Align::Right);
        };
        let curve = |y: f32, h: f32, v: Vec<f32>| {
            p.rect(16.0, y, inner, h, 6.0, white(0.05));
            p.graph(16.0, y + 2.0, inner, h - 2.0, &v, accent);
        };
        let line = |y: f32| p.rect(16.0, y, inner, 1.0, 0.0, white(0.1));
        // Une ligne : nom à gauche, valeur à droite.
        let row = |y: f32, a: &str, b: &str| {
            p.text(a, 16.0, y, inner - 130.0, 20.0, 13.0, 400, TEXT, Align::Left);
            p.text(b, w - 156.0, y, 140.0, 20.0, 13.0, 600, TEXT, Align::Right);
        };
        let note = |t: &str| { p.text(t, 16.0, 44.0, inner, 18.0, 13.0, 400, DIM, Align::Left); 62.0 };
        let app_icon = |a: &App, x: f32, y: f32| match &a.icon {
            Some(i) => p.image(i, 32, x, y, 20.0, 20.0, 0.0, 1.0),
            None => { p.rect(x + 1.0, y + 1.0, 18.0, 18.0, 5.0, white(0.14)); p.text(&a.name.chars().take(1).collect::<String>(), x + 1.0, y + 1.0, 18.0, 18.0, 11.0, 600, DIM, Align::Center); }
        };
        // Glissière : fine au repos, plus épaisse avec un bouton quand on la vise.
        let slider = |hits: &mut Vec<Hit>, x: f32, y: f32, w: f32, v: f32, act: Act, c: Rgba| {
            let held = self.drag.as_ref().filter(|g| g.act == act);
            let (v, hot) = (held.map(|g| g.v).unwrap_or(v).clamp(0.0, 1.0), held.is_some() || over(&act));
            let t = if hot { 6.0 } else { 4.0 };
            p.rect(x, y + 10.0 - t / 2.0, w, t, t / 2.0, white(0.2));
            p.rect(x, y + 10.0 - t / 2.0, w * v, t, t / 2.0, c);
            if hot { p.rect(x + w * v - 7.0, y + 3.0, 14.0, 14.0, 7.0, TEXT); }
            hits.push(Hit { x, y: y - 3.0, w, h: 26.0, act });
        };
        let button = |hits: &mut Vec<Hit>, y: f32, t: &str, act: Act, main: bool| {
            let c = if main { [accent[0], accent[1], accent[2], if over(&act) { 0.88 } else { 1.0 }] } else { white(if over(&act) { 0.16 } else { 0.09 }) };
            p.rect(16.0, y, inner, 38.0, 6.0, c);
            p.text(t, 16.0, y, inner, 38.0, 13.0, 600, if main { ink } else { TEXT }, Align::Center);
            hits.push(Hit { x: 16.0, y, w: inner, h: 38.0, act });
        };
        match pn.page {
            Kind::Meteo => {
                title(&self.cfg.city.name);
                let Some(m) = &d.weather else { return note(if d.weather_error { "Pas de réponse, nouvel essai bientôt" } else { "Chargement…" }) };
                p.icon(sky(m.code, m.day), 12.0, 42.0, 52.0, 52.0, 46.0, TEXT);
                p.text(&format!("{}°", m.temp), 72.0, 44.0, 100.0, 48.0, 40.0, 600, TEXT, Align::Left);
                p.text(m.label, w - 156.0, 50.0, 140.0, 18.0, 14.0, 600, TEXT, Align::Right);
                p.text(&format!("Ressenti {}°", m.feels), w - 156.0, 69.0, 140.0, 16.0, 12.0, 400, DIM, Align::Right);
                // Les 24 prochaines heures : la courbe des températures, le ciel et le vent.
                p.text("Prochaines 24 h · vent en km/h", 16.0, 104.0, inner, 16.0, 12.0, 500, DIM, Align::Left);
                let n = m.curve.len().max(1);
                let c = inner / n as f32;
                let (lo, hi) = (m.curve.iter().map(|x| x.temp).min().unwrap_or(0) as f32, m.curve.iter().map(|x| x.temp).max().unwrap_or(1) as f32);
                let norm: Vec<f32> = m.curve.iter().map(|x| 0.12 + 0.76 * (x.temp as f32 - lo) / (hi - lo).max(1.0)).collect();
                let (gy, gh) = (146.0, 34.0);
                p.graph(16.0 + c / 2.0, gy, c * (n - 1) as f32, gh, &norm, accent);
                for (i, x) in m.curve.iter().enumerate() {
                    let at = 16.0 + c * i as f32;
                    let py = gy + gh - 1.0 - norm[i] * (gh - 2.0);
                    if i == 0 { p.rect(at + c / 2.0 - 3.5, py - 3.5, 7.0, 7.0, 3.5, TEXT); }
                    p.text(&format!("{}°", x.temp), at - 4.0, py - 22.0, c + 8.0, 16.0, 12.0, 600, TEXT, Align::Center);
                    p.icon(sky(x.code, x.day), at, gy + gh + 4.0, c, 22.0, 17.0, TEXT);
                    p.text(&x.wind.to_string(), at, gy + gh + 28.0, c, 14.0, 10.5, 400, DIM, Align::Center);
                    p.text(&x.at, at - 4.0, gy + gh + 43.0, c + 8.0, 14.0, 10.5, 400, DIM, Align::Center);
                }
                line(244.0);
                // Barres des jours sur une même échelle, du plus froid au plus chaud de la période.
                let lo = m.days.iter().map(|x| x.lo).min().unwrap_or(0) as f32;
                let span = (m.days.iter().map(|x| x.hi).max().unwrap_or(1) as f32 - lo).max(1.0);
                let mut y = 252.0;
                for x in &m.days {
                    p.text(x.name, 16.0, y, 90.0, 28.0, 13.0, 400, TEXT, Align::Left);
                    p.icon(sky(x.code, true), 104.0, y, 24.0, 28.0, 17.0, TEXT);
                    p.text(&format!("{}°", x.lo), 132.0, y, 32.0, 28.0, 13.0, 400, DIM, Align::Right);
                    let (bx, bw) = (174.0, w - 174.0 - 58.0);
                    p.rect(bx, y + 12.0, bw, 4.0, 2.0, white(0.13));
                    p.rect(bx + bw * (x.lo as f32 - lo) / span, y + 12.0, (bw * (x.hi - x.lo) as f32 / span).max(4.0), 4.0, 2.0, accent);
                    p.text(&format!("{}°", x.hi), w - 50.0, y, 34.0, 28.0, 13.0, 600, TEXT, Align::Right);
                    y += 28.0;
                }
                // Quatre cases : UV, humidité, ressenti, vent.
                line(y + 4.0);
                let (tw, th) = ((inner - 8.0) / 2.0, 62.0);
                let tile = |i: usize, name: &str, value: &str, sub: &str| -> (f32, f32) {
                    let (x, ty) = (16.0 + (i % 2) as f32 * (tw + 8.0), y + 14.0 + (i / 2) as f32 * (th + 8.0));
                    p.rect(x, ty, tw, th, 10.0, white(0.06));
                    p.text(name, x + 12.0, ty + 8.0, tw - 60.0, 16.0, 11.5, 500, DIM, Align::Left);
                    p.text(value, x + 12.0, ty + 24.0, tw - 60.0, 22.0, 17.0, 600, TEXT, Align::Left);
                    p.text(sub, x + 12.0, ty + 44.0, tw - 20.0, 14.0, 10.5, 400, DIM, Align::Left);
                    (x + tw - 30.0, ty + 31.0)
                };
                let uv = m.uv.unwrap_or(0.0);
                let (level, tone) = match uv { u if u < 3.0 => ("Faible", "#7ee0a1"), u if u < 6.0 => ("Modéré", "#ffd166"), u if u < 8.0 => ("Élevé", "#ff9d6e"), u if u < 11.0 => ("Très élevé", "#ff6b5e"), _ => ("Extrême", "#c3a6ff") };
                let (cx, cy) = tile(0, "UV", if m.uv.is_some() { level } else { "—" }, &m.uv.map(|u| format!("Indice {}", u.round())).unwrap_or_default());
                p.ring(cx, cy, 15.0, 3.0, (uv / 11.0).min(1.0), hex(tone), white(0.12));
                let (cx, cy) = tile(1, "Humidité", &m.humidity.map(|h| format!("{h} %")).unwrap_or_else(|| "—".into()), "");
                p.ring(cx, cy, 15.0, 3.0, m.humidity.unwrap_or(0) as f32 / 100.0, hex("#5aa9ff"), white(0.12));
                let (cx, cy) = tile(2, "Ressenti", &format!("{}°", m.feels), &format!("Réel {}°", m.temp));
                p.icon(sky(m.code, m.day), cx - 16.0, cy - 16.0, 32.0, 32.0, 24.0, DIM);
                let dirs = ["du Nord", "du Nord-Est", "de l'Est", "du Sud-Est", "du Sud", "du Sud-Ouest", "de l'Ouest", "du Nord-Ouest"];
                let (speed, from) = m.wind.unwrap_or((0, 0));
                let (cx, cy) = tile(3, "Vent", &m.wind.map(|_| format!("{speed} km/h")).unwrap_or_else(|| "—".into()), if m.wind.is_some() { dirs[((from as f32 + 22.5).rem_euclid(360.0) / 45.0) as usize % 8] } else { "" });
                // Boussole : le point montre où va le vent.
                p.outline(cx - 15.0, cy - 15.0, 30.0, 30.0, 15.0, 1.5, white(0.18));
                p.text("N", cx - 6.0, cy - 15.0, 12.0, 10.0, 8.0, 600, DIM, Align::Center);
                if m.wind.is_some() {
                    let a = ((from as f32) + 180.0).to_radians();
                    let (dx, dy) = (a.sin() * 10.0, -a.cos() * 10.0);
                    p.rect(cx - 3.0, cy - 3.0, 6.0, 6.0, 3.0, white(0.35));
                    p.rect(cx + dx - 4.0, cy + dy - 4.0, 8.0, 8.0, 4.0, accent);
                }
                y + 14.0 + 2.0 * th + 8.0 + 12.0
            }
            Kind::Musique => {
                let Some(m) = &d.media else { title("Musique"); return note("Plus rien en lecture") };
                let spotify = m.app == "Spotify";
                let tint = d.cover.as_ref().and_then(|c| c.color).unwrap_or(accent);
                let side = 92.0;
                match &d.cover {
                    Some(c) => p.image(&c.px, c.size, 16.0, 16.0, side, side, 8.0, 1.0),
                    None => { p.rect(16.0, 16.0, side, side, 8.0, white(0.1)); p.icon(if spotify { IC_SPOTIFY } else { IC_NOTES }, 16.0, 16.0, side, side, 40.0, DIM); }
                }
                hits.push(Hit { x: 16.0, y: 16.0, w: side, h: side, act: Act::Open });
                let (x, tw) = (124.0, w - 140.0);
                if spotify { p.icon(IC_SPOTIFY, x - 1.0, 17.0, 16.0, 16.0, 15.0, DIM); }
                p.text(&m.app, x + if spotify { 20.0 } else { 0.0 }, 16.0, tw - 60.0, 18.0, 12.0, 400, DIM, Align::Left);
                // Un titre long s'écrit plus petit avant d'être coupé.
                let big = [18.0, 16.0, 14.0].into_iter().find(|s| p.measure(&m.title, *s, 600) <= tw).unwrap_or(14.0);
                p.text(&m.title, x, 50.0, tw, 24.0, big, 600, TEXT, Align::Left);
                p.text(&m.artist, x, 75.0, tw, 18.0, 13.0, 400, DIM, Align::Left);
                let mut y = 120.0;
                if m.len >= 1.0 {
                    let pos = (m.pos + if m.playing { m.at.elapsed().as_secs_f64() } else { 0.0 }).min(m.len);
                    let pos = self.drag.as_ref().filter(|g| g.act == Act::Seek).map(|g| g.v as f64 * m.len).unwrap_or(pos);
                    if m.seek { slider(hits, 16.0, y, inner, (pos / m.len) as f32, Act::Seek, tint); }
                    else { p.rect(16.0, y + 8.0, inner, 4.0, 2.0, white(0.2)); p.rect(16.0, y + 8.0, inner * (pos / m.len) as f32, 4.0, 2.0, tint); }
                    p.text(&time(pos), 16.0, y + 20.0, 80.0, 14.0, 11.0, 400, DIM, Align::Left);
                    p.text(&time(m.len), w - 96.0, y + 20.0, 80.0, 14.0, 11.0, 400, DIM, Align::Right);
                    y += 42.0;
                }
                // Aléatoire, précédent, lecture, suivant, répétition.
                let mid = w / 2.0;
                let mut key = |g: char, cx: f32, a: Act, size: f32, on: bool| {
                    if over(&a) { p.rect(cx - 20.0, y + 4.0, 40.0, 40.0, 20.0, white(0.13)); }
                    p.icon(g, cx - 20.0, y + 4.0, 40.0, 40.0, size, if on { tint } else { TEXT });
                    if on { p.rect(cx - 2.0, y + 37.0, 4.0, 4.0, 2.0, tint); }
                    hits.push(Hit { x: cx - 20.0, y: y + 4.0, w: 40.0, h: 40.0, act: a });
                };
                if let Some(s) = m.shuffle { key(IC_SHUFFLE, mid - 112.0, Act::Shuffle, 18.0, s); }
                key(IC_PREV, mid - 58.0, Act::Prev, 22.0, false);
                key(IC_NEXT, mid + 58.0, Act::Next, 22.0, false);
                if let Some(r) = m.repeat { key(if r == 1 { IC_ONCE } else { IC_REPEAT }, mid + 112.0, Act::Repeat, 18.0, r != 0); }
                let k = if over(&Act::Toggle) { 25.0 } else { 23.0 };
                p.rect(mid - k, y + 24.0 - k, k * 2.0, k * 2.0, k, TEXT);
                p.icon(if m.playing { IC_PAUSE } else { IC_PLAY }, mid - 23.0, y + 1.0, 46.0, 46.0, 22.0, ink);
                hits.push(Hit { x: mid - 24.0, y, w: 48.0, h: 48.0, act: Act::Toggle });
                y += 60.0;
                if let Some(v) = d.level {
                    p.icon(if v < 0.005 { IC_MUTE } else { IC_LOUD }, 12.0, y, 24.0, 20.0, 16.0, DIM);
                    slider(hits, 44.0, y, w - 44.0 - 60.0, v, Act::Level, TEXT);
                    p.text(&format!("{} %", (v * 100.0).round()), w - 56.0, y, 40.0, 20.0, 12.0, 500, DIM, Align::Right);
                    y += 20.0;
                }
                y
            }
            Kind::Ram => {
                title("Mémoire");
                let k = d.ram.0 as f32 / d.ram.1.max(1) as f32;
                big(&comma(gb(d.ram.0), 1), &format!("Go sur {}", comma(gb(d.ram.1), 1)), &format!("{} %", (k * 100.0).round()), "utilisés");
                curve(94.0, 52.0, d.hist.ram.iter().copied().collect());
                if d.apps.is_empty() { p.text("Lecture des applis…", 16.0, 160.0, inner, 18.0, 13.0, 400, DIM, Align::Left); return 178.0; }
                let top = d.apps[0].bytes.max(1) as f32;
                let mut y = 158.0;
                for a in d.apps.iter().take(6) {
                    app_icon(a, 16.0, y + 3.0);
                    p.text(&a.name, 46.0, y, inner - 110.0, 22.0, 13.0, 400, TEXT, Align::Left);
                    let (row, kill) = (Act::Row(a.key.clone()), Act::Kill(a.key.clone()));
                    if d.closing.contains(&a.key) { p.text("Fermeture…", w - 116.0, y, 100.0, 22.0, 12.0, 500, DIM, Align::Right); }
                    else if a.closable && (over(&row) || over(&kill)) {
                        p.rect(w - 80.0, y - 1.0, 64.0, 22.0, 6.0, white(if over(&kill) { 0.26 } else { 0.13 }));
                        p.text(if self.sure.as_ref() == Some(&a.key) { "Sûr ?" } else { "Fermer" }, w - 80.0, y - 1.0, 64.0, 22.0, 12.0, 600, TEXT, Align::Center);
                        hits.push(Hit { x: w - 80.0, y: y - 3.0, w: 64.0, h: 26.0, act: kill });
                    } else { p.text(&size(a.bytes), w - 96.0, y, 80.0, 22.0, 13.0, 600, TEXT, Align::Right); }
                    hits.push(Hit { x: 0.0, y: y - 4.0, w, h: 33.0, act: row });
                    p.rect(46.0, y + 23.0, inner - 30.0, 2.0, 1.0, white(0.1));
                    p.rect(46.0, y + 23.0, (inner - 30.0) * a.bytes as f32 / top, 2.0, 1.0, accent);
                    y += 33.0;
                }
                y - 6.0
            }
            Kind::Gpu => {
                let Some(g) = &d.gpu else { title("Carte graphique"); return note("Aucune carte lisible") };
                title(&g.name);
                match g.temp { Some(t) => big(&format!("{t}°"), if t >= 85 { "Chaud" } else { "Température" }, &format!("{} %", g.load), "Charge"), None => big(&format!("{} %", g.load), "Charge", "", "") }
                curve(94.0, 60.0, d.hist.gpu.iter().copied().collect());
                let k = g.used as f32 / g.total.max(1) as f32;
                p.text("Mémoire vidéo", 16.0, 166.0, 150.0, 18.0, 13.0, 400, TEXT, Align::Left);
                p.text(&format!("{} sur {} Go", comma(gb(g.used), 1), gb(g.total).round()), w - 156.0, 166.0, 140.0, 18.0, 13.0, 600, TEXT, Align::Right);
                p.rect(16.0, 190.0, inner, 4.0, 2.0, white(0.16));
                p.rect(16.0, 190.0, inner * k.clamp(0.0, 1.0), 4.0, 2.0, accent);
                p.text("Processeur", 16.0, 206.0, 150.0, 18.0, 13.0, 400, TEXT, Align::Left);
                p.text(&format!("{} %", (d.cpu * 100.0).round()), w - 156.0, 206.0, 140.0, 18.0, 13.0, 600, TEXT, Align::Right);
                p.rect(16.0, 230.0, inner, 4.0, 2.0, white(0.16));
                p.rect(16.0, 230.0, inner * d.cpu, 4.0, 2.0, accent);
                236.0
            }
            Kind::Reseau => {
                title(&d.net.name);
                match d.net.ping { Some(v) => big(&v.to_string(), "ms de ping", if v < 30 { "Très bon" } else if v < 70 { "Correct" } else { "Lent" }, ""), None => big("—", "Sans réponse", "", "") }
                let top = d.hist.ping.iter().copied().fold(40.0, f32::max);
                curve(94.0, 48.0, d.hist.ping.iter().map(|v| v / top).collect());
                let half = (inner - 10.0) / 2.0;
                for (i, (g, t, v, past)) in [(IC_DOWN, "Réception", d.net.down, &d.hist.down), (IC_SEND, "Envoi", d.net.up, &d.hist.up)].into_iter().enumerate() {
                    let x = 16.0 + i as f32 * (half + 10.0);
                    p.icon(g, x - 2.0, 156.0, 18.0, 16.0, 13.0, DIM);
                    p.text(t, x + 18.0, 156.0, half - 18.0, 16.0, 12.0, 400, DIM, Align::Left);
                    p.text(&rate(v), x, 173.0, half, 20.0, 15.0, 600, TEXT, Align::Left);
                    let top = past.iter().copied().fold(65536.0, f32::max);
                    p.graph(x, 196.0, half, 26.0, &past.iter().map(|v| v / top).collect::<Vec<_>>(), accent);
                }
                222.0
            }
            Kind::Jeu => {
                if self.playing {
                    title("Mode jeu");
                    p.text(if d.game_busy { "Fermeture…" } else { &d.game_note }, 16.0, 42.0, inner, 20.0, 15.0, 600, TEXT, Align::Left);
                    button(hits, 76.0, "Quitter et rouvrir mes applis", Act::Game, true);
                    return 114.0;
                }
                let list: Vec<&App> = d.apps.iter().filter(|a| a.closable && (a.bytes > 60 << 20 || self.cfg.close.contains(&a.key))).take(8).collect();
                let picked: u64 = list.iter().filter(|a| self.cfg.close.contains(&a.key)).map(|a| a.bytes).sum();
                title("Mode jeu");
                p.text(&if picked > 0 { format!("Environ {} à libérer", size(picked)) } else { "Que fermer avant de jouer ?".into() }, 16.0, 38.0, inner, 22.0, 15.0, 600, TEXT, Align::Left);
                if list.is_empty() { p.text(if d.apps.is_empty() { "Lecture des applis…" } else { "Aucune grosse appli ouverte" }, 16.0, 64.0, inner, 18.0, 13.0, 400, DIM, Align::Left); return 84.0; }
                let mut y = 70.0;
                for a in list {
                    let act = Act::Pick(a.key.clone());
                    if over(&act) { p.rect(10.0, y, w - 20.0, 34.0, 6.0, white(0.09)); }
                    if self.cfg.close.contains(&a.key) {
                        p.rect(16.0, y + 9.0, 16.0, 16.0, 4.0, accent);
                        p.icon(IC_CHECK, 16.0, y + 9.0, 16.0, 16.0, 12.0, ink);
                    } else { p.outline(16.75, y + 9.75, 14.5, 14.5, 4.0, 1.5, white(0.5)); }
                    app_icon(a, 42.0, y + 7.0);
                    p.text(&a.name, 72.0, y, inner - 130.0, 34.0, 13.0, 400, TEXT, Align::Left);
                    p.text(&size(a.bytes), w - 96.0, y, 80.0, 34.0, 13.0, 400, DIM, Align::Right);
                    hits.push(Hit { x: 10.0, y, w: w - 20.0, h: 34.0, act });
                    y += 34.0;
                }
                button(hits, y + 8.0, if picked > 0 { "Fermer ces applis et jouer" } else { "Coche les applis à fermer" }, Act::Game, picked > 0);
                y + 46.0
            }
            Kind::Cpu => {
                title(if d.cpu_name.is_empty() { "Processeur" } else { &d.cpu_name });
                big(&format!("{} %", (d.cpu * 100.0).round()), "utilisé", &d.cores.to_string(), "cœurs logiques");
                curve(94.0, 60.0, d.hist.cpu.iter().copied().collect());
                row(168.0, "Programmes en cours", &d.procs.to_string());
                row(194.0, "Mémoire utilisée", &format!("{} %", (d.ram.0 as f32 / d.ram.1.max(1) as f32 * 100.0).round()));
                let mut y = 220.0;
                if let Some(t) = d.gpu.as_ref().and_then(|g| g.temp) { row(y, "Carte graphique", &format!("{t}°")); y += 26.0; }
                button(hits, y + 8.0, "Ouvrir le Gestionnaire des tâches", Act::Uri("taskmgr"), false);
                y + 46.0
            }
            Kind::Batterie => {
                title("Batterie");
                let Some(b) = &d.battery else { return note("Pas de batterie sur ce PC") };
                let state = if b.charging { "en charge" } else if b.plugged { "branchée" } else { "sur batterie" };
                let left = b.left.filter(|_| !b.plugged).map(|s| format!("{} h {:02}", s / 3600, s / 60 % 60)).unwrap_or_default();
                big(&format!("{} %", b.percent), state, &left, if left.is_empty() { "" } else { "restantes" });
                p.rect(16.0, 98.0, inner, 8.0, 4.0, white(0.14));
                p.rect(16.0, 98.0, (inner * b.percent as f32 / 100.0).max(8.0), 8.0, 4.0, if b.percent <= 15 && !b.plugged { RED } else { accent });
                row(122.0, "Secteur", if b.plugged { "Branché" } else { "Débranché" });
                row(148.0, "Économiseur d'énergie", if b.saver { "Activé" } else { "Désactivé" });
                button(hits, 182.0, "Options d'alimentation", Act::Uri("ms-settings:powersleep"), false);
                220.0
            }
            Kind::Disque => {
                title("Disques");
                if d.disks.is_empty() { return note("Lecture des disques…") }
                let mut y = 44.0;
                for k in d.disks.iter().take(6) {
                    let act = Act::Drive(k.root.clone());
                    if over(&act) { p.rect(10.0, y - 4.0, w - 20.0, 48.0, 6.0, white(0.08)); }
                    p.icon(IC_DISK, 12.0, y, 28.0, 22.0, 17.0, TEXT);
                    let letter = k.root.trim_end_matches('\\');
                    let name = if k.label.is_empty() { format!("Disque ({letter})") } else { format!("{} ({letter})", k.label) };
                    p.text(&name, 44.0, y, inner - 150.0, 22.0, 13.0, 500, TEXT, Align::Left);
                    p.text(&format!("{} Go libres sur {} Go", gb(k.free).round(), gb(k.total).round()), w - 186.0, y, 170.0, 22.0, 12.0, 400, DIM, Align::Right);
                    let used = 1.0 - k.free as f32 / k.total.max(1) as f32;
                    p.rect(44.0, y + 27.0, inner - 28.0, 4.0, 2.0, white(0.14));
                    p.rect(44.0, y + 27.0, (inner - 28.0) * used, 4.0, 2.0, if used > 0.9 { RED } else { accent });
                    hits.push(Hit { x: 10.0, y: y - 4.0, w: w - 20.0, h: 48.0, act });
                    y += 48.0;
                }
                button(hits, y + 6.0, "Libérer de l'espace", Act::Uri("ms-settings:storagesense"), false);
                y + 44.0
            }
            Kind::Debit => {
                title(&d.net.name);
                let half = (inner - 10.0) / 2.0;
                for (i, (g, t, v, past)) in [(IC_DOWN, "Réception", d.net.down, &d.hist.down), (IC_SEND, "Envoi", d.net.up, &d.hist.up)].into_iter().enumerate() {
                    let x = 16.0 + i as f32 * (half + 10.0);
                    p.icon(g, x - 2.0, 42.0, 18.0, 16.0, 13.0, DIM);
                    p.text(t, x + 18.0, 42.0, half - 18.0, 16.0, 12.0, 400, DIM, Align::Left);
                    p.text(&rate(v), x, 60.0, half, 30.0, 22.0, 600, TEXT, Align::Left);
                    let top = past.iter().copied().fold(65536.0, f32::max);
                    p.rect(x, 98.0, half, 52.0, 6.0, white(0.05));
                    p.graph(x, 100.0, half, 50.0, &past.iter().map(|v| v / top).collect::<Vec<_>>(), accent);
                }
                line(164.0);
                row(174.0, "Reçu en tout", &size(d.net.got));
                row(200.0, "Envoyé en tout", &size(d.net.sent));
                228.0
            }
            Kind::Son => {
                let Some(s) = &d.sound else { title("Son"); return note("Aucune sortie audio") };
                title(if s.device.is_empty() { "Son" } else { &s.device });
                let t = if s.muted { "Muet".to_string() } else { format!("{} %", (s.level * 100.0).round()) };
                p.icon(self.live(Kind::Son, &d), 10.0, 40.0, 44.0, 44.0, 32.0, TEXT);
                p.text(&t, 60.0, 40.0, 200.0, 44.0, 34.0, 600, TEXT, Align::Left);
                slider(hits, 16.0, 98.0, inner, if s.muted { 0.0 } else { s.level }, Act::Pc, accent);
                button(hits, 136.0, if s.muted { "Remettre le son" } else { "Couper le son" }, Act::Mute, true);
                button(hits, 182.0, "Réglages du son", Act::Uri("ms-settings:sound"), false);
                220.0
            }
        }
    }

    // -------------------------------------------------------------- actions

    fn act(&mut self, a: Act, bar: Bar, anchor: f32) {
        let mut save = true;
        match a {
            Act::Open => { let _ = self.tx.send(Cmd::Open); return; }
            // Au clic : le même widget referme son panneau, un autre le remplace.
            Act::Panel(k) if self.cfg.menu.click => {
                if self.panel.as_ref().is_some_and(|p| p.page == k && p.bar.hwnd == bar.hwnd) { self.close_panel(); } else { self.open_panel(k, bar, anchor); }
                return;
            }
            // Clic sur la musique : montre le lecteur. Ailleurs, le survol a déjà tout ouvert.
            Act::Panel(Kind::Musique) => { let _ = self.tx.send(Cmd::Open); return; }
            Act::Panel(k) => { if self.panel.is_none() { self.open_panel(k, bar, anchor); } return; }
            Act::Seek | Act::Level | Act::Pc => return,
            Act::Mute => {
                save = false;
                let m = self.s.lock().sound.as_ref().map(|s| s.muted);
                if let Some(m) = m { let s = sensors::sound(None, Some(!m)); if s.is_some() { self.s.lock().sound = s; } }
            }
            Act::Uri(u) => { self.close_panel(); shell(u); return; }
            Act::Drive(r) => { self.close_panel(); shell(&r); return; }
            Act::Shuffle => { let _ = self.tx.send(Cmd::Shuffle); save = false; }
            Act::Repeat => { let _ = self.tx.send(Cmd::Repeat); save = false; }
            Act::Settings => { self.close_panel(); self.open_settings(bar); return; }
            Act::Toggle => {
                let _ = self.tx.send(Cmd::Toggle);
                // Réponse immédiate à l'écran ; Windows confirme juste après.
                if let Some(m) = self.s.lock().media.as_mut().filter(|m| !m.idle) { if m.playing { m.pos += m.at.elapsed().as_secs_f64(); } m.at = Instant::now(); m.playing ^= true; }
                save = false;
            }
            Act::Next => { let _ = self.tx.send(Cmd::Next); save = false; }
            Act::Prev => { let _ = self.tx.send(Cmd::Prev); save = false; }
            Act::Pick(k) => { if let Some(i) = self.cfg.close.iter().position(|x| *x == k) { self.cfg.close.remove(i); } else { self.cfg.close.push(k); } }
            Act::Game => {
                save = false;
                if self.s.lock().game_busy { return; }
                if self.playing {
                    self.playing = false;
                    std::thread::spawn(apps::reopen);
                    self.close_panel();
                } else {
                    let open: Vec<String> = self.s.lock().apps.iter().filter(|a| a.closable && self.cfg.close.contains(&a.key)).map(|a| a.key.clone()).collect();
                    if open.is_empty() { return; }
                    self.playing = true;
                    apps::close(self.s.clone(), open);
                }
            }
            Act::Row(_) => return,
            Act::Kill(k) => {
                save = false;
                if self.sure.take().as_ref() == Some(&k) { apps::quit(self.s.clone(), k); } else { self.sure = Some(k); }
            }
        }
        if save { self.cfg.save(); }
        self.draw_strips();
        self.draw_panel();
    }

    /// Un réglage de la barre a changé.
    fn relink(&mut self) {
        match &self.clear { Some(l) => l.set(&self.cfg), None => self.clear = link(&self.cfg, false) }
        self.bar_backs();
    }

    /// Fond posé derrière chaque barre Windows (son propre fond est effacé par le module).
    /// Réappliqué de temps en temps : l'Explorateur peut le remettre à zéro.
    fn bar_backs(&mut self) {
        let bars: Vec<Bar> = self.s.lock().bars.clone();
        for b in bars {
            // Transparente : dégradé de couleur vide (sans effet du tout, la barre effacée devient noire).
            let want = if !self.cfg.clear { (0, 0) } else if self.cfg.shade && maximized_on(&b) { (2, 0xD8_14_12_12) } else {
                match self.cfg.bar_back { 1 => (4, 0x10_14_12_12), 2 => (2, 0xA0_14_12_12), _ => (2, 0) }
            };
            let i = self.backs.iter().position(|x| x.0 == b.hwnd);
            let due = i.is_none_or(|i| self.backs[i].1 != want || self.backs[i].2.elapsed() > Duration::from_secs(5));
            if !due { continue; }
            accent(HWND(b.hwnd as _), want.0, want.1);
            match i { Some(i) => self.backs[i] = (b.hwnd, want, Instant::now()), None => self.backs.push((b.hwnd, want, Instant::now())) }
        }
    }

    /// L'Explorateur vient de redémarrer. S'il recommence vite, on ne touche plus à sa barre : mieux vaut une barre opaque.
    fn restarted(&mut self) {
        // Windows envoie aussi ce message quand on change l'échelle de l'écran, sans que rien ait redémarré.
        let (pid, old) = (clear::explorer_pid(), self.shell);
        if pid == old && pid != 0 { return; }
        self.shell = pid;
        // Fantôme était là avant la barre (ouverture de session) : la liaison en cours insiste d'elle-même.
        if old == 0 { return; }
        self.falls.retain(|t| t.elapsed() < Duration::from_secs(600));
        self.falls.push(Instant::now());
        self.clear = None;
        self.warned = false;
        self.backs.clear();
        if self.falls.len() >= 2 { crate::log("l'Explorateur a redémarré deux fois en 10 minutes : la barre Windows est laissée telle quelle"); return; }
        self.clear = link(&self.cfg, true);
    }

    /// Fond des panneaux, selon le réglage : verre, sombre, ou verre teinté de la couleur choisie.
    fn panel_back(&self, w: f32, h: f32, cover: Option<&Cover>) {
        let (p, r, a) = (&self.p, [0.0, 4.0, 8.0][self.cfg.menu.corner.min(2) as usize], self.accent());
        if self.cfg.menu.back == 1 { p.rect(0.0, 0.0, w, h, r, [0.078, 0.078, 0.086, 0.97]); }
        if let Some(c) = cover {
            p.image(&c.blur.1, c.blur.0, 0.0, 0.0, w, h, r, if self.cfg.menu.back == 1 { 0.3 } else { 0.5 });
            p.fade(0.0, 0.0, w, h, r, [0.04, 0.04, 0.05, 0.25], [0.04, 0.04, 0.05, 0.6]);
        }
        p.glass(w, h, r);
        if self.cfg.menu.back == 2 { p.fade(0.0, 0.0, w, h, r, [a[0], a[1], a[2], 0.2], [a[0], a[1], a[2], 0.05]); }
    }

    /// Molette sur le son : quatre points de plus ou de moins.
    fn step_volume(&mut self, up: bool) {
        let Some(now) = self.s.lock().sound.as_ref().map(|s| if s.muted { 0.0 } else { s.level }) else { return };
        let s = sensors::sound(Some((now + if up { 0.04 } else { -0.04 }).clamp(0.0, 1.0)), None);
        if s.is_some() { self.s.lock().sound = s; }
        self.draw_strips();
        if self.drag.is_none() { self.draw_panel(); }
    }

    fn on_data(&mut self) {
        let found = self.s.lock().found_city.take();
        if found.is_some() { self.city_busy = false; }
        match found {
            Some(Ok(c)) => { self.cfg.city = c.clone(); self.cfg.save(); self.s.lock().city = Some(c); self.city_bad = false; }
            Some(Err(())) => self.city_bad = true,
            None => {}
        }
        if self.drag.is_none() { self.draw_panel(); }
        self.draw_win();
        let viz = self.cfg.widgets.iter().any(|w| w.kind == Kind::Musique && w.on) && self.cfg.look.viz;
        self.s.want_viz.store(viz, Ordering::Relaxed);
        self.draw_strips();
    }
}

/// Dernières mesures d'un widget, ramenées entre 0 et 1 (les 24 plus récentes : au-delà, c'est illisible à cette taille).
fn past(k: Kind, d: &Data) -> Option<Vec<f32>> {
    let v = match k { Kind::Ram => &d.hist.ram, Kind::Gpu => &d.hist.gpu, Kind::Reseau => &d.hist.ping, Kind::Cpu => &d.hist.cpu, Kind::Debit => &d.hist.down, _ => return None };
    let top = match k { Kind::Reseau => v.iter().copied().fold(40.0, f32::max), Kind::Debit => v.iter().copied().fold(65536.0, f32::max), _ => 1.0 };
    Some(v.iter().skip(v.len().saturating_sub(24)).map(|x| x / top).collect())
}

/// Le disque de Windows, sinon le premier.
fn system_disk(d: &Data) -> Option<&Disk> {
    let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_uppercase();
    d.disks.iter().find(|x| x.root.to_uppercase().starts_with(&sys)).or(d.disks.first())
}

/// Ouvre une page des Paramètres, un programme ou un dossier.
fn shell(target: &str) {
    unsafe { windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), &windows::core::HSTRING::from(target), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL); }
}

/// Images perso rangées à côté des réglages, dans l'ordre des widgets.
fn load_icons() -> Vec<Option<Vec<u8>>> {
    let dir = crate::config::dir();
    crate::config::KINDS.iter().map(|k| k.0.slot().and_then(|_| files::icon_file(&dir, k.1)).and_then(|p| files::image(&p))).collect()
}

impl Strip {
    fn usable(&self) -> bool { !self.bar.covered && self.w as f32 > 50.0 * self.scale }
    /// Barre rentrée : on ne reste que si la souris est encore dessus ou qu'un de nos panneaux en part.
    fn wanted(&self, panel: Option<isize>, c: POINT) -> bool {
        if !self.usable() { return false; }
        if !self.bar.tucked || panel == Some(self.bar.hwnd) { return true; }
        let r = self.bar.rect;
        let seen = unsafe { IsWindowVisible(self.hwnd).as_bool() };
        seen && c.x >= self.x && c.x < self.x + self.w && c.y >= r.top && c.y < r.bottom
    }
}

fn cursor() -> POINT { let mut c = POINT::default(); unsafe { let _ = GetCursorPos(&mut c); } c }

fn hit(list: &[Hit], x: f32, y: f32) -> Option<(Act, f32)> { list.iter().find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h).map(|h| (h.act.clone(), h.x)) }
fn xy(l: LPARAM) -> (f32, f32) { ((l.0 & 0xffff) as u16 as i16 as f32, ((l.0 >> 16) & 0xffff) as u16 as i16 as f32) }
fn track(h: HWND) { unsafe { let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 }); } }

thread_local! { static CREATED: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }; }

unsafe extern "system" fn center_proc(h: HWND, m: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_DATA => { with(|u| u.on_data()); }
        WM_VIZ => { with(|u| u.draw_viz()); }
        WM_BARS => { if !with(|u| u.rebuild()) { let _ = PostMessageW(Some(h), WM_BARS, wp, l); } }
        // Seul le panneau qui le demande se ferme : un autre a pu prendre sa place entre-temps.
        WM_SHUT => { with(|u| if u.panel.as_ref().is_some_and(|p| p.hwnd.0 as usize == wp.0) { u.close_panel(); }); }
        WM_SETTINGS => {
            with(|u| {
                let b = u.s.lock().bars.iter().find(|b| b.main).copied();
                if let Some(b) = b { u.act(Act::Settings, b, 180.0); }
            });
        }
        WM_QUIT_APP => { with(|u| { u.close_settings(); u.close_panel(); }); PostQuitMessage(0); }
        WM_TIMER if wp.0 == 2 => { with(|u| u.tick()); }
        // Verrouillage : l'image est refaite avec les mesures du moment.
        WM_WTSSESSION_CHANGE if wp.0 == 7 => { with(|u| if u.cfg.lock.on { u.lock_now(); }); }
        WM_LOCKED => { with(|u| u.draw_win()); }
        // La fenêtre de choix tourne hors de l'interface : elle fait passer d'autres messages pendant qu'elle est ouverte.
        WM_PICK => {
            let owner = FindWindowW(w!("FantomeReglages"), None).unwrap_or_default();
            let json = ("Réglages de Fantôme", "*.json");
            let path = match wp.0 {
                1 => files::pick(owner, Some("Fantome-reglages.json"), &[json]),
                2 => files::pick(owner, None, &[json]),
                _ => files::pick(owner, None, &[("Images", "*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.ico;*.webp;*.tif;*.tiff;*.heic")]),
            };
            if let Some(p) = path { if !with(|u| u.picked(wp.0, &p)) { crate::log("choix de fichier perdu : interface occupée"); } }
        }
        WM_TIMER => {
            with(|u| {
                // Windows refuse le module : on le dit tout de suite, avec de quoi régler ça.
                if !u.warned && u.clear.as_ref().is_some_and(|l| l.refused()) {
                    u.warned = true;
                    u.tab = Tab::Bar;
                    let b = u.s.lock().bars.iter().find(|b| b.main).copied();
                    if let Some(b) = b { u.open_settings(b); }
                }
                u.keep_above();
                u.lock_tick();
                u.tuck_sync();
                u.bar_backs();
                u.draw_strips();
                if u.drag.is_none() && u.panel.as_ref().is_some_and(|p| p.page == Kind::Musique) { u.draw_panel(); }
            });
        }
        // L'Explorateur vient de redémarrer : sa nouvelle barre a de nouveau son fond.
        _ if m == CREATED.with(|c| *c) => { if !with(|u| u.restarted()) { let _ = PostMessageW(Some(h), m, wp, l); } }
        _ => return DefWindowProcW(h, m, wp, l),
    }
    LRESULT(0)
}

unsafe extern "system" fn strip_proc(h: HWND, m: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEMOVE | WM_MOUSELEAVE => {
            if m == WM_MOUSEMOVE { track(h); }
            with(|u| {
                let Some(i) = u.strips.iter().position(|s| s.hwnd == h) else { return };
                let (x, y) = xy(l);
                let k = u.strips[i].scale;
                let now = if m == WM_MOUSEMOVE { hit(&u.strips[i].hits, x / k, y / k).map(|a| a.0) } else { None };
                let over = if m == WM_MOUSEMOVE { u.strips[i].zones.iter().find(|z| x / k >= z.1 && x / k < z.1 + z.2).map(|z| z.0) } else { None };
                if over != u.strips[i].over { u.strips[i].over = over; u.wake(); }
                if now != u.strips[i].hover { u.strips[i].hover = now; u.draw_strips(); }
                if m == WM_MOUSELEAVE && u.strips[i].bar.tucked { u.tuck_sync(); }
            });
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            with(|u| {
                let Some(st) = u.strips.iter().find(|s| s.hwnd == h) else { return };
                let ((x, y), k) = (xy(l), st.scale);
                if let Some((a, _)) = hit(&st.hits, x / k, y / k) {
                    let mid = st.zones.iter().find(|z| x / k >= z.1 && x / k < z.1 + z.2).map(|z| z.1 + z.2 / 2.0).unwrap_or(x / k);
                    let (bar, anchor) = (st.bar, (st.x - st.bar.rect.left) as f32 / k + mid);
                    u.act(if m == WM_LBUTTONUP { a } else { Act::Settings }, bar, anchor);
                }
            });
        }
        WM_MOUSEWHEEL => {
            with(|u| {
                let Some(st) = u.strips.iter().find(|s| s.hwnd == h) else { return };
                // La position de la molette est donnée en coordonnées d'écran.
                let x = (xy(l).0 - st.x as f32) / st.scale;
                let up = ((wp.0 >> 16) as u16 as i16) > 0;
                match hit(&st.hits, x, 10.0) {
                    Some((Act::Panel(Kind::Musique) | Act::Toggle | Act::Next | Act::Prev, _)) => { let _ = u.tx.send(Cmd::Volume(if up { 4 } else { -4 })); }
                    Some((Act::Panel(Kind::Son), _)) => u.step_volume(up),
                    _ => {}
                }
            });
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        _ => return DefWindowProcW(h, m, wp, l),
    }
    LRESULT(0)
}

unsafe extern "system" fn panel_proc(h: HWND, m: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
    // Différé : ce message arrive souvent pendant que l'interface travaille déjà.
    let shut = || if let Ok(c) = FindWindowW(w!("FantomeCentre"), None) { let _ = PostMessageW(Some(c), WM_SHUT, WPARAM(h.0 as usize), LPARAM(0)); };
    match m {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let ok = with(|u| if let Some(d) = u.panel.as_ref().and_then(|p| p.dib.as_ref()) { let _ = BitBlt(dc, 0, 0, d.w, d.h, Some(d.dc), 0, 0, SRCCOPY); });
            let _ = EndPaint(h, &ps);
            if !ok { let _ = InvalidateRect(Some(h), None, false); }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_ACTIVATE => if wp.0 & 0xffff == WA_INACTIVE as usize { shut() },
        WM_KEYDOWN => if wp.0 == VK_ESCAPE.0 as usize { shut() },
        WM_MOUSEMOVE | WM_MOUSELEAVE => {
            if m == WM_MOUSEMOVE { track(h); }
            with(|u| {
                let (x, y) = xy(l);
                if m == WM_MOUSEMOVE && u.drag.is_some() { let k = u.panel.as_ref().map(|p| p.scale).unwrap_or(1.0); u.slide(x / k, false); return; }
                let Some(p) = u.panel.as_mut() else { return };
                let now = if m == WM_MOUSEMOVE { hit(&p.hits, x / p.scale, y / p.scale).map(|a| a.0) } else { None };
                if now != p.hover {
                    // La souris a quitté le bouton « Fermer » : la demande est oubliée.
                    if !matches!(&now, Some(Act::Kill(k)) if u.sure.as_ref() == Some(k)) { u.sure = None; }
                    p.hover = now; u.draw_panel();
                }
            });
        }
        // Un panneau ouvert au survol ne prend pas la main à l'appli en cours, même quand on clique dedans.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEWHEEL => {
            with(|u| {
                let up = ((wp.0 >> 16) as u16 as i16) > 0;
                match u.panel.as_ref().map(|p| p.page) {
                    Some(Kind::Musique) => { let _ = u.tx.send(Cmd::Volume(if up { 4 } else { -4 })); }
                    Some(Kind::Son) => u.step_volume(up),
                    _ => {}
                }
            });
        }
        WM_LBUTTONDOWN => {
            with(|u| {
                let Some(p) = u.panel.as_ref() else { return };
                let ((x, y), k) = (xy(l), p.scale);
                let (x, y) = (x / k, y / k);
                let Some(t) = p.hits.iter().find(|t| matches!(t.act, Act::Seek | Act::Level | Act::Pc) && x >= t.x - 6.0 && x < t.x + t.w + 6.0 && y >= t.y && y < t.y + t.h) else { return };
                u.drag = Some(Drag { act: t.act.clone(), x: t.x, w: t.w, v: 0.0 });
                SetCapture(h);
                u.slide(x, false);
            });
        }
        // Glissière interrompue (Alt+Tab, autre fenêtre devant) : on la lâche.
        WM_CAPTURECHANGED => { with(|u| if u.drag.take().is_some() { u.draw_panel(); }); }
        WM_LBUTTONUP => {
            let mut held = false;
            with(|u| if u.drag.is_some() { held = true; let k = u.panel.as_ref().map(|p| p.scale).unwrap_or(1.0); u.slide(xy(l).0 / k, true); });
            if held { let _ = ReleaseCapture(); return LRESULT(0); }
            with(|u| {
                let Some(p) = u.panel.as_ref() else { return };
                let (x, y) = xy(l);
                if let Some((a, _)) = hit(&p.hits, x / p.scale, y / p.scale) { let (bar, at) = (p.bar, p.anchor); u.act(a, bar, at); }
            });
        }
        _ => return DefWindowProcW(h, m, wp, l),
    }
    LRESULT(0)
}

// ------------------------------------------------------------------ aperçu hors barre

/// Mode caché `--apercu <dossier>` : dessine widgets, panneaux et réglages dans des images, sans toucher à la barre
/// ni à l'Explorateur. Sert à vérifier l'affichage pendant que la vraie appli tourne.
pub fn preview(out: &std::path::Path) -> Result<()> {
    let _ = std::fs::create_dir_all(out);
    let s = Shared::new();
    let mut cfg = Config::load();
    for w in &mut cfg.widgets { w.on = true; }
    { let mut d = s.lock(); d.city = Some(cfg.city.clone()); d.fahrenheit = cfg.fahrenheit; }
    let (tx, _rx) = std::sync::mpsc::channel();
    let mut ui = Ui { s: s.clone(), cfg, p: Painter::new()?, tx, strips: vec![], panel: None, win: None, tab: Tab::Look, drag: None, aim: None, away: None, ticking: false, last: Instant::now(), edit: None, city_bad: false, city_busy: false, playing: false, auto: false, clear: None, falls: vec![], shell: 0, sure: None, slot: 0, icons: load_icons(), note: None, warned: false, backs: vec![], lock_due: None, lock_thumb: None, lock_dims: vec![], lock_sel: None };
    if let Some(px) = std::env::var_os("FANTOME_IMAGE").and_then(|p| files::image(std::path::Path::new(&p))) { ui.icons[Kind::Jeu as usize] = Some(px); }
    sensors::start(s.clone());
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(250));
        let d = s.lock();
        if d.weather.is_some() && !d.disks.is_empty() && d.hist.cpu.len() > 3 { break; }
    }
    std::thread::sleep(Duration::from_secs(4));
    ui.shots(out);
    Ok(())
}

impl Ui {
    fn shots(&mut self, out: &std::path::Path) {
        let k = 1.25;
        for style in 0..5u8 {
            self.cfg.look.style = style;
            let shared = self.s.clone();
            let d = shared.lock();
            let list: Vec<Kind> = crate::config::KINDS.iter().map(|k| k.0).filter(|k| *k != Kind::Musique && self.alive(*k, &d)).collect();
            let total: f32 = list.iter().map(|x| self.width(*x, false, 60.0, &d) + 6.0).sum::<f32>() + 14.0;
            let Ok(mut dib) = Dib::new((total * k) as i32, (48.0 * k) as i32) else { continue };
            if self.p.begin(&dib, k).is_ok() {
                self.dress();
                let mut x = 8.0;
                for kind in &list { let w = self.width(*kind, false, 60.0, &d); self.draw_widget(*kind, x, w, false, &d, None, None, 0.0, &mut vec![]); x += w + 6.0; }
                self.plain();
                self.p.end();
            }
            drop(d);
            write_bmp(&mut dib, &out.join(format!("barre-{style}.bmp")), [60, 50, 40]);
        }
        self.cfg.look.style = 0;
        let bar = Bar { hwnd: 0, rect: RECT::default(), dpi: 120, main: true, left: (0, 0), right: (0, 0), covered: false, tucked: false };
        let panel = |u: &mut Ui, page: Kind, name: String| {
            let mut pn = Panel { hwnd: HWND::default(), page, bar, anchor: 0.0, scale: k, dib: None, hits: vec![], hover: None, x: 0.0, to: (0, 0), slide: 1.0, at: (0, 0) };
            let w = if page == Kind::Musique { 348.0 } else { 316.0 };
            let mut h = 100.0;
            if let Ok(tmp) = Dib::new(1, 1) { if u.p.begin(&tmp, 1.0).is_ok() { h = u.page(&mut pn, w, 100.0) + 16.0; u.p.end(); } }
            let Ok(mut dib) = Dib::new((w * k) as i32, (h * k) as i32) else { return };
            if u.p.begin(&dib, k).is_ok() { u.page(&mut pn, w, h); u.p.end(); }
            write_bmp(&mut dib, &out.join(name), [70, 56, 44]);
        };
        for (kind, id, _) in crate::config::KINDS { panel(self, kind, format!("panneau-{id}.bmp")); }
        for (back, corner) in [(1, 0), (2, 1)] {
            self.cfg.menu.back = back;
            self.cfg.menu.corner = corner;
            panel(self, Kind::Cpu, format!("panneau-cpu-fond{back}.bmp"));
        }
        self.cfg.menu = Default::default();
        self.cfg.lock.on = true;
        self.cfg.lock.items = vec![
            crate::config::LockItem { kind: Kind::Meteo, x: 0.03, y: 0.3, size: 1, form: 2 },
            crate::config::LockItem { kind: Kind::Musique, x: 0.7, y: 0.62, size: 1, form: 1 },
            crate::config::LockItem { kind: Kind::Ram, x: 0.7, y: 0.4, size: 1, form: 1 },
            crate::config::LockItem { kind: Kind::Cpu, x: 0.84, y: 0.4, size: 1, form: 1 },
            crate::config::LockItem { kind: Kind::Gpu, x: 0.4, y: 0.86, size: 0, form: 0 },
        ];
        self.lock_sel = Some(2);
        if let Some(mut s) = self.lock_compose(1920, 1080, true) {
            if let Ok(mut dib) = Dib::new(1920, 1080) { dib.pixels().copy_from_slice(&s.px); write_bmp(&mut dib, &out.join("verrouillage.bmp"), [0, 0, 0]); }
            s.px.clear();
        }
        self.lock_preview();
        self.shot_settings(out);
    }
}

/// Image 24 bits posée sur un fond uni (l'alpha des panneaux laisse voir ce fond).
fn write_bmp(d: &mut Dib, path: &std::path::Path, bg: [u8; 3]) {
    let (w, h) = (d.w as usize, d.h as usize);
    let row = (w * 3 + 3) & !3;
    let mut b: Vec<u8> = Vec::with_capacity(54 + row * h);
    b.extend(b"BM");
    b.extend(((54 + row * h) as u32).to_le_bytes());
    b.extend([0u8; 4]);
    b.extend(54u32.to_le_bytes());
    b.extend(40u32.to_le_bytes());
    b.extend((w as i32).to_le_bytes());
    b.extend((-(h as i32)).to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(24u16.to_le_bytes());
    b.extend([0u8; 24]);
    let px = d.pixels();
    for y in 0..h {
        for x in 0..w {
            let p = px[y * w + x];
            let a = (p >> 24) as f32 / 255.0;
            for (i, c) in [p & 255, p >> 8 & 255, p >> 16 & 255].into_iter().enumerate() { b.push((c as f32 + bg[i] as f32 * (1.0 - a)).min(255.0) as u8); }
        }
        b.resize(54 + row * (y + 1), 0);
    }
    let _ = std::fs::write(path, b);
}
