//! Repère les barres des tâches et la place libre de chaque côté des icônes.
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::state::{Bar, S, WM_BARS};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn trays() -> Vec<(HWND, bool)> {
    let mut v = vec![];
    unsafe {
        if let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), None) { v.push((h, true)); }
        let mut prev = None;
        while let Ok(h) = FindWindowExW(None, prev, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) { v.push((h, false)); prev = Some(h); }
    }
    v
}

pub fn class_of(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n])
}

/// Place de la barre une fois sortie, et si elle est rentrée (masquage automatique de Windows).
pub fn read(h: HWND) -> (RECT, bool) {
    let mut r = RECT::default();
    unsafe { let _ = GetWindowRect(h, &mut r); }
    let m = monitor(h);
    let tall = r.bottom - r.top;
    let tucked = tall >= 20 && r.top >= m.bottom - 4;
    if tucked { r.top = m.bottom - tall; r.bottom = m.bottom; }
    (r, tucked)
}

fn appbar(msg: u32, state: isize) -> usize {
    let Ok(h) = (unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }) else { return 0 };
    let mut d = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: h, lParam: LPARAM(state), ..Default::default() };
    unsafe { SHAppBarMessage(msg, &mut d) }
}
/// Réglage de Windows « Masquer automatiquement la barre des tâches » (vaut pour toutes les barres).
pub fn autohide() -> bool { appbar(ABM_GETSTATE, 0) as u32 & ABS_AUTOHIDE != 0 }
pub fn set_autohide(on: bool) { appbar(ABM_SETSTATE, if on { ABS_AUTOHIDE as isize } else { 0 }); }

fn monitor(h: HWND) -> RECT {
    let mut m = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m); }
    m.rcMonitor
}

/// Écrans couverts par une fenêtre plein écran (jeu, vidéo).
fn covered() -> Vec<RECT> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let out = &mut *(l.0 as *mut Vec<(RECT, bool)>);
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() { return true.into(); }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let class = class_of(h);
        if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "XamlExplorerHostIslandWindow" | "FantomeBarre" | "FantomePanneau") { return true.into(); }
        // Calques transparents d'applis (superposition NVIDIA, Discord…) : ils ne cachent rien.
        if ex & (WS_EX_TRANSPARENT.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 { return true.into(); }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
        if cloaked != 0 { return true.into(); }
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        let m = monitor(h);
        // La première fenêtre ordinaire rencontrée sur un écran est celle du dessus.
        if r.right - r.left < 200 || r.bottom - r.top < 120 || out.iter().any(|o| o.0 == m) { return true.into(); }
        let style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
        // Une fenêtre agrandie déborde un peu de l'écran quand la barre se masque toute seule : ce n'est pas du plein écran.
        let full = r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom && !(style & WS_CAPTION.0 == WS_CAPTION.0 && IsZoomed(h).as_bool());
        // Petite fenêtre « toujours devant » (vidéo flottante, Gestionnaire des tâches) : ce qu'il y a dessous décide.
        if !full && ex & WS_EX_TOPMOST.0 != 0 { return true.into(); }
        out.push((m, full));
        true.into()
    }
    let mut v: Vec<(RECT, bool)> = vec![];
    unsafe { let _ = EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize)); }
    v.into_iter().filter(|x| x.1).map(|x| x.0).collect()
}

struct Finder { uia: IUIAutomation, cond: IUIAutomationCondition, cache: IUIAutomationCacheRequest }

impl Finder {
    fn new() -> windows::core::Result<Self> {
        unsafe {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let cond = uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::Win32::System::Variant::VARIANT::from(UIA_ButtonControlTypeId.0))?;
            let cache = uia.CreateCacheRequest()?;
            cache.AddProperty(UIA_BoundingRectanglePropertyId)?;
            cache.AddProperty(UIA_ClassNamePropertyId)?;
            cache.AddProperty(UIA_AutomationIdPropertyId)?;
            Ok(Self { uia, cond, cache })
        }
    }

    /// Zones libres : avant la première icône, et entre la dernière icône et la zone de l'heure.
    fn gaps(&self, h: HWND, bar: &RECT) -> Option<((i32, i32), (i32, i32))> {
        unsafe {
            let all = self.uia.ElementFromHandle(h).ok()?.FindAllBuildCache(TreeScope_Descendants, &self.cond, &self.cache).ok()?;
            let (mut start, mut a, mut b, mut tray) = (bar.left, i32::MAX, i32::MIN, bar.right);
            for i in 0..all.Length().ok()? {
                let e = all.GetElement(i).ok()?;
                let r = e.CachedBoundingRectangle().ok()?;
                if r.right - r.left < 4 { continue; }
                if e.CachedClassName().map(|c| c.to_string().starts_with("SystemTray.")).unwrap_or(false) { tray = tray.min(r.left); }
                else if e.CachedAutomationId().map(|c| c.to_string() == "WidgetsButton").unwrap_or(false) && r.left < bar.left + 40 { start = start.max(r.right); }
                else { a = a.min(r.left); b = b.max(r.right); }
            }
            if a == i32::MAX { return None; }
            Some(((start, a), (b, tray)))
        }
    }
}

pub fn start(s: S) {
    std::thread::spawn(move || {
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        let Ok(finder) = Finder::new() else { return };
        let mut seen: Vec<Bar> = vec![];
        let mut last_fg = HWND::default();
        let mut until_scan = 0u32;
        loop {
            let cov = covered();
            let fg = unsafe { GetForegroundWindow() };
            // Ouvrir ou fermer une appli déplace les icônes : on regarde de près juste après.
            if fg != last_fg { last_fg = fg; until_scan = until_scan.min(1); }
            let scan = until_scan == 0;
            until_scan = if scan { 8 } else { until_scan - 1 };
            let mut now = vec![];
            for (h, main) in trays() {
                let (r, tucked) = read(h);
                let m = monitor(h);
                let old = seen.iter().find(|b| b.hwnd == h.0 as isize && b.rect == r);
                let hidden = cov.contains(&m) || unsafe { !IsWindowVisible(h).as_bool() } || r.bottom - r.top < 20;
                let gaps = if hidden || (old.is_some() && !scan) { old.map(|o| (o.left, o.right)) } else { finder.gaps(h, &r).or(old.map(|o| (o.left, o.right))) };
                let (left, right) = gaps.unwrap_or(((0, 0), (0, 0)));
                now.push(Bar { hwnd: h.0 as isize, rect: r, dpi: unsafe { GetDpiForWindow(h) }.max(96), main, left, right, covered: hidden, tucked });
            }
            s.quiet.store(!cov.is_empty(), Ordering::Relaxed);
            if now != seen { seen = now.clone(); s.lock().bars = now; s.post(WM_BARS); }
            std::thread::sleep(Duration::from_millis(if s.is_quiet() { 1000 } else { 350 }));
        }
    });
}
