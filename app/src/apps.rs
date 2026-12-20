//! Applis ouvertes, mémoire prise, et mode jeu (fermer puis rouvrir).
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::state::{App, S, WM_DATA};
use windows::core::{w, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{SHGetFileInfoW, ShellExecuteW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Icône d'un programme, 32 × 32, BGRA.
fn icon_of(path: &str) -> Option<Arc<Vec<u8>>> {
    unsafe {
        let mut i = SHFILEINFOW::default();
        if SHGetFileInfoW(&HSTRING::from(path), Default::default(), Some(&mut i), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON) == 0 || i.hIcon.is_invalid() { return None; }
        let mut d = crate::draw::Dib::new(32, 32).ok()?;
        d.pixels().fill(0);
        let ok = DrawIconEx(d.dc, 0, 0, i.hIcon, 32, 32, 0, None, DI_NORMAL).is_ok();
        let _ = DestroyIcon(i.hIcon);
        let mut px: Vec<u8> = d.pixels().iter().flat_map(|p| p.to_le_bytes()).collect();
        // Vieilles icônes sans transparence : tout ce qui est dessiné devient opaque.
        if px.chunks_exact(4).all(|p| p[3] == 0) { for p in px.chunks_exact_mut(4) { if p[0] | p[1] | p[2] != 0 { p[3] = 255; } } }
        ok.then(|| Arc::new(px))
    }
}

/// Spotify est-il ouvert ?
pub fn spotify() -> Option<HWND> {
    let pids: Vec<u32> = processes().into_iter().filter(|p| p.key == "spotify.exe").map(|p| p.pid).collect();
    if pids.is_empty() { return None; }
    windows_of(&pids).into_iter().next()
}

/// Met devant la fenêtre de l'appli dont l'identifiant Windows est `id`.
pub fn bring(id: &str) {
    let low = id.to_lowercase();
    unsafe {
        if low.contains("spotify") { ShellExecuteW(None, w!("open"), w!("spotify:"), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL); return; }
        let pids: Vec<u32> = processes().into_iter().filter(|p| { let s = p.key.trim_end_matches(".exe"); s.len() > 2 && low.contains(s) }).map(|p| p.pid).collect();
        if let Some(h) = windows_of(&pids).first() {
            if IsIconic(*h).as_bool() { let _ = ShowWindow(*h, SW_RESTORE); }
            let _ = SetForegroundWindow(*h);
        }
    }
}

struct Proc { pid: u32, parent: u32, key: String, bytes: u64 }

fn processes() -> Vec<Proc> {
    unsafe {
        let mut buf: Vec<u64> = vec![0; 1 << 16];
        loop {
            let mut need = 0;
            let st = NtQuerySystemInformation(SYSTEM_INFORMATION_CLASS(5), buf.as_mut_ptr() as _, (buf.len() * 8) as u32, &mut need);
            if st.is_ok() { break; }
            if st != STATUS_INFO_LENGTH_MISMATCH { return vec![]; }
            buf.resize(need as usize / 8 + 8192, 0);
        }
        let (mut out, mut p) = (vec![], buf.as_ptr() as *const u8);
        loop {
            let len = *(p.add(56) as *const u16) as usize / 2;
            let name = *(p.add(64) as *const *const u16);
            if !name.is_null() && len > 0 {
                out.push(Proc {
                    bytes: *(p.add(8) as *const u64),
                    key: String::from_utf16_lossy(std::slice::from_raw_parts(name, len)).to_lowercase(),
                    pid: *(p.add(80) as *const usize) as u32,
                    parent: *(p.add(88) as *const usize) as u32,
                });
            }
            let next = *(p as *const u32);
            if next == 0 { break; }
            p = p.add(next as usize);
        }
        out
    }
}

struct Open(HANDLE);
impl Drop for Open { fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } } }
fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<Open> { unsafe { OpenProcess(access, false, pid).ok().map(Open) } }

pub fn path_of(pid: u32) -> Option<String> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let (mut b, mut n) = ([0u16; 1024], 1024u32);
    unsafe { QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).ok()?; }
    Some(String::from_utf16_lossy(&b[..n as usize]))
}

/// Dossiers d'installation des jeux : on ne propose jamais de fermer ce à quoi tu joues.
const GAMES: [&str; 6] = ["\\steamapps\\common\\", "\\epic games\\", "\\riot games\\", "\\xboxgames\\", "\\gog galaxy\\games\\", "\\roblox\\versions\\"];
/// Morceaux d'autres applis : les fermer seuls casse l'appli qui s'en sert.
const PARTS: [&str; 2] = ["msedgewebview2.exe", "steamwebhelper.exe"];

/// Nom lisible tiré du fichier (« Google Chrome »), sinon nom du programme.
fn nice(key: &str, path: Option<&str>) -> String {
    let stem = key.trim_end_matches(".exe");
    let plain = || { let mut c = stem.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() };
    let known = match stem {
        "dwm" => "Affichage de Windows", "svchost" => "Services Windows", "explorer" => "Explorateur Windows",
        "msmpeng" => "Antivirus Defender", "memory compression" => "Mémoire compressée", "msedgewebview2" => "Edge WebView2",
        "system" => "Système", "steam" => "Steam", "searchhost" => "Recherche Windows", _ => "",
    };
    if !known.is_empty() { return known.into(); }
    let described = path.and_then(|p| unsafe {
        let p = HSTRING::from(p);
        let n = GetFileVersionInfoSizeW(&p, None);
        if n == 0 { return None; }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&p, None, n, b.as_mut_ptr() as _).ok()?;
        let (mut v, mut l) = (std::ptr::null_mut(), 0);
        if !VerQueryValueW(b.as_ptr() as _, w!("\\VarFileInfo\\Translation"), &mut v, &mut l).as_bool() || l < 4 { return None; }
        let t = *(v as *const [u16; 2]);
        let q = HSTRING::from(format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", t[0], t[1]));
        if !VerQueryValueW(b.as_ptr() as _, &q, &mut v, &mut l).as_bool() || l < 2 { return None; }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(v as *const u16, l as usize - 1));
        Some(s.trim_end_matches('\0').trim().to_string())
    });
    match described { Some(d) if !d.is_empty() && d.chars().count() <= 28 && !d.to_lowercase().ends_with(".exe") => d, _ => plain() }
}

fn session(pid: u32) -> u32 { let mut s = u32::MAX; unsafe { let _ = ProcessIdToSessionId(pid, &mut s); } s }

/// Les plus gros d'abord, processus d'une même appli additionnés.
pub fn list() -> Vec<App> {
    type Known = (String, bool, Option<Arc<Vec<u8>>>);
    static CACHE: Mutex<Option<HashMap<String, Known>>> = Mutex::new(None);
    let mut sum: HashMap<String, (u64, u32)> = HashMap::new();
    for mut p in processes() {
        // Steam dessine ses pages dans un second programme : un seul total pour les deux.
        let part = p.key == "steamwebhelper.exe";
        if part { p.key = "steam.exe".into(); }
        let e = sum.entry(p.key).or_insert((0, p.pid));
        e.0 += p.bytes;
        if !part && e.1 != p.pid && path_of(e.1).is_none_or(|x| x.to_lowercase().ends_with("steamwebhelper.exe")) { e.1 = p.pid; }
    }
    let mut v: Vec<_> = sum.into_iter().collect();
    v.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
    v.truncate(24);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    let me = session(std::process::id());
    v.into_iter().map(|(key, (bytes, pid))| {
        let (name, closable, icon) = cache.entry(key.clone()).or_insert_with(|| {
            let path = path_of(pid);
            let low = path.as_deref().unwrap_or("").to_lowercase();
            let ours = key != "fantome.exe" && !low.is_empty() && !low.starts_with("c:\\windows\\") && !PARTS.contains(&key.as_str()) && !GAMES.iter().any(|g| low.contains(g)) && session(pid) == me && open(pid, PROCESS_TERMINATE).is_some();
            (nice(&key, path.as_deref()), ours, path.as_deref().and_then(icon_of))
        }).clone();
        App { key, name, bytes, closable, icon }
    }).collect()
}

fn windows_of(pids: &[u32]) -> Vec<HWND> {
    struct Ctx<'a>(&'a [u32], Vec<HWND>);
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let c = &mut *(l.0 as *mut Ctx);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if c.0.contains(&pid) && IsWindowVisible(h).as_bool() {
            // Une fenêtre rattachée à une autre compte aussi, sauf si sa fenêtre mère est déjà comptée.
            let child = GetWindow(h, GW_OWNER).is_ok_and(|o| IsWindowVisible(o).as_bool());
            let (mut hidden, mut r) = (0u32, RECT::default());
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut hidden as *mut _ as _, 4);
            let _ = GetWindowRect(h, &mut r);
            if !child && hidden == 0 && r.right - r.left > 40 && r.bottom - r.top > 20 { c.1.push(h); }
        }
        true.into()
    }
    let mut c = Ctx(pids, vec![]);
    unsafe { let _ = EnumWindows(Some(each), LPARAM(&mut c as *mut _ as isize)); }
    c.1
}

static REOPEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn relaunch_target(pid: u32) -> Option<String> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let (mut b, mut n) = ([0u16; 512], 512u32);
    if unsafe { GetApplicationUserModelId(h.0, &mut n, Some(PWSTR(b.as_mut_ptr()))) } == ERROR_SUCCESS && n > 1 {
        return Some(format!("shell:AppsFolder\\{}", String::from_utf16_lossy(&b[..n as usize - 1])));
    }
    path_of(pid)
}

/// Demande poliment la fermeture. Une appli qui garde une fenêtre ouverte (document non enregistré…)
/// n'est jamais forcée ; celles qui ne laissent qu'un reste en arrière-plan sont terminées.
pub fn close(s: S, keys: Vec<String>) {
    s.lock().game_busy = true;
    std::thread::spawn(move || {
        let me = session(std::process::id());
        let before = s.lock().ram.0;
        let mut kept = vec![];
        let mut targets = vec![];
        for key in &keys {
            let procs: Vec<Proc> = processes().into_iter().filter(|p| &p.key == key && session(p.pid) == me).collect();
            let pids: Vec<u32> = procs.iter().map(|p| p.pid).collect();
            if pids.is_empty() { continue; }
            let root = procs.iter().find(|p| !pids.contains(&p.parent)).map(|p| p.pid).unwrap_or(pids[0]);
            let again = relaunch_target(root);
            for h in windows_of(&pids) { unsafe { let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)); } }
            targets.push((key.clone(), again));
        }
        let end = Instant::now() + Duration::from_secs(6);
        let alive = |key: &str| -> Vec<u32> { processes().into_iter().filter(|p| p.key == key && session(p.pid) == me).map(|p| p.pid).collect() };
        while Instant::now() < end && targets.iter().any(|t| !windows_of(&alive(&t.0)).is_empty()) { std::thread::sleep(Duration::from_millis(250)); }
        for (key, again) in targets {
            let pids = alive(&key);
            if !windows_of(&pids).is_empty() { kept.push(nice(&key, pids.first().and_then(|p| path_of(*p)).as_deref())); continue; }
            for p in pids { if let Some(h) = open(p, PROCESS_TERMINATE) { unsafe { let _ = TerminateProcess(h.0, 0); } } }
            if let (Some(a), Ok(mut r)) = (again, REOPEN.lock()) { if !r.contains(&a) { r.push(a); } }
        }
        std::thread::sleep(Duration::from_millis(1800));
        let mut d = s.lock();
        let freed = before.saturating_sub(d.ram.0) as f64 / (1u64 << 30) as f64;
        d.game_busy = false;
        d.game_note = if !kept.is_empty() { if kept.len() == 1 { "1 appli encore ouverte".to_string() } else { format!("{} applis encore ouvertes", kept.len()) } } else { format!("{} Go libérés", format!("{freed:.1}").replace('.', ",")) };
        drop(d);
        s.post(WM_DATA);
    });
}

/// Ferme une appli depuis le panneau Mémoire, avec la même politesse.
pub fn quit(s: S, key: String) {
    s.lock().closing.push(key.clone());
    std::thread::spawn(move || {
        let me = session(std::process::id());
        let alive = || -> Vec<u32> { processes().into_iter().filter(|p| p.key == key && session(p.pid) == me).map(|p| p.pid).collect() };
        for h in windows_of(&alive()) { unsafe { let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)); } }
        let end = Instant::now() + Duration::from_secs(6);
        while Instant::now() < end && !windows_of(&alive()).is_empty() { std::thread::sleep(Duration::from_millis(200)); }
        let pids = alive();
        if windows_of(&pids).is_empty() { for p in pids { if let Some(h) = open(p, PROCESS_TERMINATE) { unsafe { let _ = TerminateProcess(h.0, 0); } } } }
        std::thread::sleep(Duration::from_millis(500));
        let fresh = list();
        let mut d = s.lock();
        d.closing.retain(|k| *k != key);
        d.apps = fresh;
        drop(d);
        s.post(WM_DATA);
    });
}

pub fn reopen() {
    let list = REOPEN.lock().map(|mut r| std::mem::take(&mut *r)).unwrap_or_default();
    for t in list {
        let dir = std::path::Path::new(&t).parent().filter(|_| !t.starts_with("shell:")).map(|p| HSTRING::from(p.as_os_str())).unwrap_or_default();
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(&t), PCWSTR::null(), &dir, SW_SHOWMINNOACTIVE); }
    }
}
