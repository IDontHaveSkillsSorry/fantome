#![windows_subsystem = "windows"]
mod apps;
mod bars;
mod clear;
mod config;
mod draw;
mod files;
mod media;
mod sensors;
mod setup;
mod state;
mod ui;

use windows::core::{w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Diagnostics::Debug::{SetUnhandledExceptionFilter, EXCEPTION_POINTERS};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Journal court, à côté de l'appli : effacé à chaque démarrage.
pub fn log_path() -> std::path::PathBuf { config::dir().join("fantome.log") }
pub fn log(s: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log_path()) { let _ = writeln!(f, "[appli] {s}"); }
}

/// Note l'endroit d'un plantage : Atlas OS coupe les rapports d'erreur de Windows.
unsafe extern "system" fn crashed(i: *const EXCEPTION_POINTERS) -> i32 {
    let r = &*(*i).ExceptionRecord;
    let base = GetModuleHandleW(None).map(|m| m.0 as usize).unwrap_or(0);
    log(&format!("plantage 0x{:08X} à {:#x} (appli + {:#x})", r.ExceptionCode.0, r.ExceptionAddress as usize, (r.ExceptionAddress as usize).wrapping_sub(base)));
    0
}

fn main() -> Result<()> {
    // Lancé comme installateur, ou pour désinstaller : rien d'autre ne démarre.
    if setup::run() { return Ok(()); }
    // Essai du module sur un autre programme (`FANTOME_CIBLE`) : deux lancements de suite, comme une relance de l'appli.
    // `--essai-module [fois] [secondes]`.
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--essai-module") {
        unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); }
        let num = |k: usize, d: u64| args.get(i + k).and_then(|v| v.parse().ok()).unwrap_or(d);
        let cfg = config::Config::default();
        for n in 1..=num(1, 3) {
            log(&format!("essai {n}"));
            let l = clear::start(&cfg, false);
            std::thread::sleep(std::time::Duration::from_secs(num(2, 6)));
            log(&format!("refus signalé : {}", l.refused()));
            drop(l);
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
        return Ok(());
    }
    // Aperçu hors barre (vérification) : n'ouvre rien à l'écran.
    if let Some(out) = std::env::args().skip_while(|a| a != "--apercu").nth(1) {
        unsafe { let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); }
        return ui::preview(std::path::Path::new(&out));
    }
    unsafe {
        // Déjà lancée : on ouvre simplement ses réglages.
        let _m = CreateMutexW(None, false, w!("Local\\FantomeUneSeuleFois"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(w!("FantomeCentre"), None) { let _ = PostMessageW(Some(h), ui::WM_SETTINGS, WPARAM(0), LPARAM(0)); }
            return Ok(());
        }
        let _ = std::fs::remove_file(log_path());
        std::panic::set_hook(Box::new(|i| log(&format!("erreur : {i}"))));
        SetUnhandledExceptionFilter(Some(crashed));
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if let Err(e) = ui::start() { log(&format!("démarrage impossible : {e}")); return Err(e); }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() { let _ = TranslateMessage(&m); DispatchMessageW(&m); }
        log("quittée normalement");
        ui::stop();
    }
    Ok(())
}
