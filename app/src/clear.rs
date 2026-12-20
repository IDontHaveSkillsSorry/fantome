//! Demande à l'Explorateur de charger `fantome_tap.dll`, qui efface le fond de la vraie barre et l'anime au survol.
use crate::config::Config;
use windows::core::{s, w, GUID, HRESULT, HSTRING, PCWSTR};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, WIN32_ERROR};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};

const CLSID_TAP: GUID = GUID::from_u128(0x6b1f0c0e_5d0f_4c57_9a52_2f4e1f7a9d31);
type Init = unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, GUID, PCWSTR) -> HRESULT;

/// Processus qui affiche la barre (0 : pas encore là).
pub fn explorer_pid() -> u32 {
    unsafe {
        let mut pid = 0;
        let tray = FindWindowW(w!("Shell_TrayWnd"), None).unwrap_or(HWND::default());
        GetWindowThreadProcessId(tray, Some(&mut pid));
        pid
    }
}

/// Bloquant (jusqu'à quelques secondes) : à appeler hors du fil de l'interface.
fn clear_taskbar(dll: &std::path::Path, log: &std::path::Path, name: &str) -> Result<(), String> {
    unsafe {
        let xaml = LoadLibraryExW(w!("Windows.UI.Xaml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|e| e.to_string())?;
        let init: Init = std::mem::transmute(GetProcAddress(xaml, s!("InitializeXamlDiagnosticsEx")).ok_or("fonction absente")?);
        // Essais : un autre programme visé à la place de l'Explorateur.
        let pid = std::env::var("FANTOME_CIBLE").ok().and_then(|v| v.parse().ok()).unwrap_or_else(explorer_pid);
        if pid == 0 { return Err("barre introuvable".into()); }
        let dll = HSTRING::from(dll.as_os_str());
        let text = format!("{}|{name}|{}", std::process::id(), log.display());
        // Un module déjà dans cet Explorateur : on se présente à lui, s'il est à jour.
        if stale(pid) {
            crate::log("module de la barre : une ancienne version est en place, il faut redémarrer l'Explorateur");
            if let Ok(e) = windows::Win32::System::Threading::OpenEventW(windows::Win32::System::Threading::EVENT_MODIFY_STATE, false, &HSTRING::from(format!("{name}-refus"))) { let _ = SetEvent(e); let _ = CloseHandle(e); }
            return Ok(());
        }
        if knock(pid, &text) { crate::log("module de la barre : déjà là, repris"); return Ok(()); }
        let data = HSTRING::from(text);
        let mut last = HRESULT(0);
        // Chaque nom ne sert qu'une fois par processus visé : on prend le premier libre.
        for i in 1..=200 {
            let link = HSTRING::from(format!("VisualDiagConnection{i}"));
            last = init(PCWSTR(link.as_ptr()), pid, PCWSTR::null(), PCWSTR(dll.as_ptr()), CLSID_TAP, PCWSTR(data.as_ptr()));
            if last.is_ok() { return Ok(()); }
            if last != WIN32_ERROR(1168).to_hresult() { break; } // ERROR_NOT_FOUND
        }
        Err(format!("{last:?}"))
    }
}

/// Passe ses coordonnées au module resté dans l'Explorateur. Faux s'il n'y en a pas (ou une version sans porte).
/// Version du module attendue (voir `MODULE_VERSION` dans le module).
const MODULE_VERSION: u32 = 2;
/// Un module avec une porte est là, mais d'une version plus ancienne.
unsafe fn stale(pid: u32) -> bool {
    use windows::Win32::System::Memory::{OpenFileMappingW, FILE_MAP_READ};
    use windows::Win32::System::Threading::{OpenEventW, SYNCHRONIZATION_SYNCHRONIZE};
    let Ok(map) = OpenFileMappingW(FILE_MAP_READ.0, false, &HSTRING::from(format!("Local\\FantomeTap-{pid}-session"))) else { return false };
    let _ = CloseHandle(map);
    match OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(format!("Local\\FantomeTap-{pid}-v{MODULE_VERSION}"))) {
        Ok(e) => { let _ = CloseHandle(e); false }
        Err(_) => true,
    }
}

unsafe fn knock(pid: u32, data: &str) -> bool {
    use windows::Win32::System::Memory::{MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_WRITE};
    use windows::Win32::System::Threading::{OpenEventW, EVENT_MODIFY_STATE};
    let Ok(map) = OpenFileMappingW(FILE_MAP_WRITE.0, false, &HSTRING::from(format!("Local\\FantomeTap-{pid}-session"))) else { return false };
    let view = MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, 2048);
    let ok = !view.Value.is_null();
    if ok {
        let w: Vec<u16> = data.encode_utf16().take(1023).chain([0]).collect();
        std::ptr::copy_nonoverlapping(w.as_ptr(), view.Value as *mut u16, w.len());
        let _ = UnmapViewOfFile(view);
    }
    let _ = CloseHandle(map);
    if !ok { return false; }
    let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(format!("Local\\FantomeTap-{pid}-appel"))) else { return false };
    let r = SetEvent(e).is_ok();
    let _ = CloseHandle(e);
    r
}

/// Tant que ce lien existe, le module agit sur la barre. Il n'est chargé qu'une fois ; les options passent par deux événements.
/// `tune` : effet « icône seule », « saut », puis force « discret », « fort ».
pub struct Link { stop: HANDLE, clear: HANDLE, dock: HANDLE, tune: [HANDLE; 4], refused: HANDLE, alive: Arc<AtomicBool> }
impl Link {
    /// Windows a refusé le module : un plus ancien est resté dans l'Explorateur.
    pub fn refused(&self) -> bool { unsafe { windows::Win32::System::Threading::WaitForSingleObject(self.refused, 0) == windows::Win32::Foundation::WAIT_OBJECT_0 } }
    pub fn set(&self, c: &Config) {
        let [seul, saut, doux, fort] = self.tune;
        for (e, on) in [(self.clear, c.clear), (self.dock, c.dock), (seul, c.effect == 1), (saut, c.effect == 2), (doux, c.force == 0), (fort, c.force == 2)] { unsafe { let _ = if on { SetEvent(e) } else { ResetEvent(e) }; } }
    }
}
impl Drop for Link {
    fn drop(&mut self) { self.alive.store(false, Ordering::Relaxed); unsafe { let _ = SetEvent(self.stop); for h in [self.stop, self.clear, self.dock, self.refused].into_iter().chain(self.tune) { let _ = CloseHandle(h); } } }
}

/// Le module le plus récent : l'Explorateur garde l'ancien ouvert, une mise à jour change donc de nom.
fn module() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("FANTOME_MODULE") { return Some(p.into()); }
    let mut v: Vec<_> = std::fs::read_dir(crate::config::dir()).ok()?.flatten().filter(|e| {
        let n = e.file_name().to_string_lossy().to_lowercase();
        n.starts_with("fantome_tap") && n.ends_with(".dll")
    }).collect();
    v.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
    v.pop().map(|e| e.path())
}

/// `wait` : laisse l'Explorateur finir de démarrer avant de le toucher.
pub fn start(c: &Config, wait: bool) -> Link {
    static N: AtomicU32 = AtomicU32::new(0);
    let name = format!("Local\\Fantome-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
    let event = |end: &str| unsafe { CreateEventW(None, true, false, &HSTRING::from(format!("{name}{end}"))) }.unwrap_or_default();
    let link = Link { stop: event(""), clear: event("-fond"), dock: event("-survol"), tune: ["-seul", "-saut", "-doux", "-fort"].map(event), refused: event("-refus"), alive: Arc::new(AtomicBool::new(true)) };
    let alive = link.alive.clone();
    link.set(c);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(if wait { 3000 } else { 300 }));
        // Au démarrage de Windows, la barre n'est pas toujours prête : on insiste pendant deux minutes.
        for n in 0..40 {
            if !alive.load(Ordering::Relaxed) { return; }
            let r = match module() { Some(d) => clear_taskbar(&d, &crate::log_path(), &name), None => Err("fantome_tap.dll absent".into()) };
            if r.is_ok() || n == 0 { crate::log(&format!("module de la barre : {r:?}")); }
            if r.is_ok() { return; }
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        crate::log("module de la barre : abandon");
    });
    link
}
