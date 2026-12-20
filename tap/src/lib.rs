//! Chargée dans l'Explorateur Windows. Elle fait deux choses : mettre à zéro l'opacité du fond de la barre
//! des tâches et animer au survol ses icônes, Rechercher et la zone système. Tout est remis en place dès que Fantôme se ferme (ou plante).
//! Aucun accès réseau, aucun fichier écrit en dehors du journal fourni par l'appli.
#![allow(non_snake_case)]

mod dock;

use std::collections::HashMap;
use std::ffi::c_void;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{implement, interface, Interface, Ref, Result, BOOL, BSTR, GUID, HRESULT, IUnknown, IUnknown_Vtbl};
use windows::UI::Core::{CoreDispatcher, CoreDispatcherPriority, DispatchedHandler};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, IClassFactory, IClassFactory_Impl, COINIT_MULTITHREADED};
use windows::Win32::System::Ole::{IObjectWithSite, IObjectWithSite_Impl};
use windows::Win32::System::Memory::{CreateFileMappingW, MapViewOfFile, FILE_MAP_ALL_ACCESS, PAGE_READWRITE};
use windows::Win32::System::Threading::{SetEvent, EVENT_MODIFY_STATE, CreateEventW, GetCurrentProcessId, OpenEventW, OpenProcess, WaitForMultipleObjects, WaitForSingleObject, PROCESS_SYNCHRONIZE, SYNCHRONIZATION_SYNCHRONIZE};
use windows::core::HSTRING;

const CLSID_TAP: GUID = GUID::from_u128(0x6b1f0c0e_5d0f_4c57_9a52_2f4e1f7a9d31);

pub type Handle = u64;

#[repr(C)]
pub struct Relation { parent: Handle, child: Handle, index: u32 }

#[repr(C)]
pub struct SourceInfo { file: ManuallyDrop<BSTR>, line: u32, column: u32, pos: u32, hash: ManuallyDrop<BSTR> }

#[repr(C)]
pub struct Element { handle: Handle, src: SourceInfo, ty: ManuallyDrop<BSTR>, name: ManuallyDrop<BSTR>, children: u32 }

#[repr(C)]
pub struct PropValue {
    index: u32, ty: ManuallyDrop<BSTR>, declaring: ManuallyDrop<BSTR>, value_type: ManuallyDrop<BSTR>, item_type: ManuallyDrop<BSTR>,
    value: ManuallyDrop<BSTR>, overridden: BOOL, bits: i64, name: ManuallyDrop<BSTR>, chain: u32,
}

#[interface("AA7A8931-80E4-4FEC-8F3B-553F87B4966E")]
unsafe trait ITreeCallback: IUnknown {
    fn OnVisualTreeChange(&self, relation: Relation, element: Element, mutation: i32) -> HRESULT;
}

#[interface("BAD9EB88-AE77-4397-B948-5FA2DB0A19EA")]
unsafe trait ITreeCallback2: ITreeCallback {
    fn OnElementStateChanged(&self, h: Handle, state: i32, context: *const u16) -> HRESULT;
}

#[interface("A593B11A-D17F-48BB-8F66-83910731C8A5")]
unsafe trait ITree: IUnknown {
    fn Advise(&self, cb: *mut c_void) -> HRESULT;
    fn Unadvise(&self, cb: *mut c_void) -> HRESULT;
    fn GetEnums(&self, n: *mut u32, p: *mut *mut c_void) -> HRESULT;
    fn CreateInstance(&self, ty: ManuallyDrop<BSTR>, value: ManuallyDrop<BSTR>, out: *mut Handle) -> HRESULT;
    fn GetChain(&self, h: Handle, ns: *mut u32, s: *mut *mut c_void, np: *mut u32, p: *mut *mut PropValue) -> HRESULT;
    fn SetProperty(&self, h: Handle, value: Handle, index: u32) -> HRESULT;
    fn ClearProperty(&self, h: Handle, index: u32) -> HRESULT;
}

#[interface("18C9E2B6-3F43-4116-9F2B-FF935D7770D2")]
pub unsafe trait IDiag: IUnknown {
    fn GetDispatcher(&self, p: *mut *mut c_void) -> HRESULT;
    fn GetUiLayer(&self, p: *mut *mut c_void) -> HRESULT;
    fn GetApplication(&self, p: *mut *mut c_void) -> HRESULT;
    fn FromHandle(&self, h: Handle, p: *mut *mut c_void) -> HRESULT;
    fn ToHandle(&self, p: *mut c_void, h: *mut Handle) -> HRESULT;
    fn HitTest(&self, r: RECT, n: *mut u32, p: *mut *mut Handle) -> HRESULT;
    fn RegisterInstance(&self, p: *mut c_void, h: *mut Handle) -> HRESULT;
    fn GetInitializationData(&self, p: *mut BSTR) -> HRESULT;
}

enum Change { Added { h: Handle, parent: Handle, ty: String, name: String }, Removed(Handle) }
type Queue = Arc<Mutex<Vec<Change>>>;

#[implement(ITreeCallback2, ITreeCallback)]
struct Callback { queue: Queue }

impl ITreeCallback_Impl for Callback_Impl {
    unsafe fn OnVisualTreeChange(&self, r: Relation, e: Element, mutation: i32) -> HRESULT {
        // 1 = retiré ; pour un retrait, seul le lien est fiable.
        if let Ok(mut q) = self.queue.lock() {
            q.push(if mutation == 1 { Change::Removed(r.child) } else { Change::Added { h: e.handle, parent: r.parent, ty: e.ty.to_string(), name: e.name.to_string() } });
        }
        S_OK
    }
}

impl ITreeCallback2_Impl for Callback_Impl {
    unsafe fn OnElementStateChanged(&self, _: Handle, _: i32, _: *const u16) -> HRESULT { S_OK }
}

#[derive(Clone)]
pub struct Log(Option<String>);
impl Log {
    pub fn line(&self, s: &str) {
        if let Some(p) = &self.0 {
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) { let _ = writeln!(f, "[barre] {s}"); }
        }
    }
}

unsafe fn opacity_index(tree: &ITree, h: Handle, log: &Log) -> Option<(u32, String)> {
    let (mut ns, mut np) = (0u32, 0u32);
    let (mut s, mut p) = (std::ptr::null_mut(), std::ptr::null_mut::<PropValue>());
    let hr = tree.GetChain(h, &mut ns, &mut s, &mut np, &mut p);
    if hr.is_err() || p.is_null() { log.line(&format!("propriétés de {h} : {hr:?}")); return None; }
    let found = (0..np as usize).map(|i| &*p.add(i)).find(|v| v.name.to_string() == "Opacity").map(|v| (v.index, v.value.to_string()));
    windows::Win32::System::Com::CoTaskMemFree(Some(p as _));
    windows::Win32::System::Com::CoTaskMemFree(Some(s as _));
    found
}

#[derive(Default)]
struct State { all: Vec<(Handle, String)>, todo: Vec<(Handle, String, Instant)>, done: Vec<(Handle, u32)> }

/// Un fond trouvé est-il celui de la barre ? Les aperçus des fenêtres et les menus de l'Explorateur
/// ont des fonds du même nom : eux doivent rester opaques. `None` : ses parents ne sont pas encore tous connus.
fn bar_background(nodes: &HashMap<Handle, (Handle, String, String)>, h: Handle) -> (Option<bool>, String) {
    let mut chain = vec![];
    let mut at = h;
    let mut whole = false;
    for _ in 0..60 {
        let Some((parent, ty, _)) = nodes.get(&at) else { whole = at == 0; break };
        chain.push(ty.as_str());
        if *parent == 0 { whole = true; break; }
        at = *parent;
    }
    let text = chain.iter().take(14).copied().collect::<Vec<_>>().join(" < ");
    let other = chain.iter().any(|t| t.contains("Thumbnail") || t.contains("Flyout") || t.contains("Preview") || t.contains("Popup") || t.contains("Menu"));
    let bar = chain.iter().any(|t| *t == "Taskbar.TaskbarBackground" || *t == "Taskbar.TaskbarFrame");
    let verdict = if other { Some(false) } else if bar { Some(true) } else if whole { Some(false) } else { None };
    (verdict, text)
}

unsafe fn apply(tree: &ITree, state: &Mutex<State>, log: &Log) {
    let Ok(mut st) = state.lock() else { return };
    for (h, what, since) in std::mem::take(&mut st.todo) {
        if st.done.iter().any(|d| d.0 == h) { continue; }
        let mut ok = false;
        if let Some((index, before)) = opacity_index(tree, h, log) {
            let mut zero: Handle = 0;
            let a = tree.CreateInstance(ManuallyDrop::new(BSTR::from("Double")), ManuallyDrop::new(BSTR::from("0")), &mut zero);
            let b = if a.is_ok() { tree.SetProperty(h, zero, index) } else { a };
            log.line(&format!("{what} : opacité {before} -> 0 : {b:?}"));
            if b.is_ok() { st.done.push((h, index)); ok = true; }
        }
        if !ok && since.elapsed() < Duration::from_secs(5) { st.todo.push((h, what, since)); }
    }
}

/// Exécute `f` sur le fil d'affichage de la barre (le seul qui ait le droit d'y toucher) et attend, 3 s au plus.
unsafe fn on_ui<F: Fn() + 'static>(ui: &CoreDispatcher, f: F) {
    struct Any<T>(T);
    unsafe impl<T> Send for Any<T> {}
    let f = Any(f);
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let handler = DispatchedHandler::new(move || { let f = &f; (f.0)(); let _ = tx.send(()); Ok(()) });
    if ui.RunAsync(CoreDispatcherPriority::Normal, &handler).is_ok() { let _ = rx.recv_timeout(Duration::from_secs(3)); }
}

struct Sent(*mut c_void);
unsafe impl Send for Sent {}

/// Hors du fil de la barre : s'abonner depuis ce fil peut le bloquer.
unsafe fn run(site: Sent) {
    let site = IUnknown::from_raw(site.0);
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let _ = work(&site);
    drop(site);
    CoUninitialize();
}

/// Une appli Fantôme branchée sur le module : ses événements d'options et son journal.
struct Session { app: HANDLE, stop: HANDLE, clear: HANDLE, dock: HANDLE, tune: [Option<HANDLE>; 4], log: Log, id: u64, name: String }

impl Session {
    /// `data` : « identifiant de l'appli | événement d'arrêt | journal ». Deux événements voisins, « -fond » et « -survol »,
    /// restent levés tant que l'option est active : changer un réglage ne recharge donc rien dans l'Explorateur.
    unsafe fn open(data: &str) -> Option<Session> {
        static RUN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let mut part = data.splitn(3, '|');
        let (pid, name, path) = (part.next().unwrap_or(""), part.next().unwrap_or(""), part.next().unwrap_or(""));
        let log = Log((!path.is_empty()).then(|| path.to_string()));
        let Ok(app) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid.trim().parse().unwrap_or(0)) else { log.line("appli introuvable"); return None };
        let open = |end: &str| OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(format!("{name}{end}")));
        let (Ok(stop), Ok(clear), Ok(dock)) = (open(""), open("-fond"), open("-survol")) else { log.line("liaison impossible"); let _ = CloseHandle(app); return None };
        // Façon de bouger : une appli plus ancienne ne les crée pas, on garde alors l'effet d'origine.
        let tune = ["-seul", "-saut", "-doux", "-fort"].map(|e| open(e).ok());
        Some(Session { app, stop, clear, dock, tune, log, id: RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed), name: name.to_string() })
    }
    unsafe fn close(&self) { for h in [self.app, self.stop, self.clear, self.dock].into_iter().chain(self.tune.into_iter().flatten()) { let _ = CloseHandle(h); } }
}

/// La porte du module : une appli lancée plus tard (mise à jour, relance) s'y présente au lieu de charger un second module,
/// que Windows refuserait (un seul abonné à l'arbre de la barre par Explorateur).
/// Version du module : une appli plus récente qui ne la trouve pas demande un redémarrage de l'Explorateur
/// au lieu de se rebrancher sur un module dépassé. 2 : le fond n'est effacé que sur la barre (pas les aperçus).
const MODULE_VERSION: u32 = 2;
struct Door { call: HANDLE, view: *mut u16, _version: HANDLE }
const DOOR_CHARS: usize = 1024;

unsafe fn door() -> Option<Door> {
    let pid = GetCurrentProcessId();
    let call = CreateEventW(None, false, false, &HSTRING::from(format!("Local\\FantomeTap-{pid}-appel"))).ok()?;
    let map = CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, (DOOR_CHARS * 2) as u32, &HSTRING::from(format!("Local\\FantomeTap-{pid}-session"))).ok()?;
    let view = MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, DOOR_CHARS * 2);
    if view.Value.is_null() { return None; }
    let version = CreateEventW(None, true, true, &HSTRING::from(format!("Local\\FantomeTap-{pid}-v{MODULE_VERSION}"))).ok()?;
    Some(Door { call, view: view.Value as *mut u16, _version: version })
}
impl Door {
    unsafe fn read(&self) -> String {
        let s = std::slice::from_raw_parts(self.view, DOOR_CHARS);
        String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(DOOR_CHARS)])
    }
}

unsafe fn work(site: &IUnknown) -> Result<()> {
    let diag: IDiag = site.cast()?;
    let tree: ITree = site.cast()?;
    let mut data = BSTR::new();
    diag.GetInitializationData(&mut data).ok()?;
    let Some(first) = Session::open(&data.to_string()) else { return Ok(()) };
    let up = |e: HANDLE| WaitForSingleObject(e, 0) == WAIT_OBJECT_0;

    let queue: Queue = Default::default();
    let cb: ITreeCallback2 = Callback { queue: queue.clone() }.into();
    // Un seul abonné à la fois : si une version précédente se retire encore, on lui laisse quelques secondes.
    let mut hr = tree.Advise(cb.as_raw());
    for _ in 0..20 {
        if hr.is_ok() || WaitForMultipleObjects(&[first.app, first.stop], false, 500) != WAIT_TIMEOUT { break; }
        hr = tree.Advise(cb.as_raw());
    }
    first.log.line(&format!("abonnement {hr:?}"));
    if hr.is_err() {
        // Un module plus ancien, sans porte, tient la place : l'appli le dit et propose de redémarrer l'Explorateur.
        if let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(format!("{}-refus", first.name))) { let _ = SetEvent(e); let _ = CloseHandle(e); }
        first.close();
        return hr.ok();
    }

    let mut raw = std::ptr::null_mut();
    diag.GetDispatcher(&mut raw).ok()?;
    let ui: CoreDispatcher = windows::core::IInspectable::from_raw(raw).cast()?;
    // L'abonnement reste pour toute la vie de l'Explorateur ; les applis vont et viennent par la porte.
    let door = door();
    if door.is_none() { first.log.line("porte impossible : une relance de Fantôme demandera un redémarrage de l'Explorateur"); }

    let state: Arc<Mutex<State>> = Default::default();
    // Arbre de la barre (parent et type de chaque élément), pour retrouver le bouton d'une icône.
    let mut nodes: HashMap<Handle, (Handle, String, String)> = HashMap::new();
    let mut lost: Vec<(Handle, Instant)> = vec![];
    // Fonds trouvés, en attente de savoir s'ils sont ceux de la barre.
    let mut waiting: Vec<(Handle, String, Instant)> = vec![];
    let (mut clear_on, mut dock_on) = (false, true);
    let mut mode = [false; 4];
    let mut tick = 0u32;
    let mut session = Some(first);
    loop {
        let items = queue.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
        let mut gone = vec![];
        if let Ok(mut st) = state.lock() {
            for c in items {
                match c {
                    Change::Added { h, parent, ty, name } => {
                        if name == "BackgroundFill" || name == "BackgroundStroke" { waiting.push((h, format!("{ty} {name}"), Instant::now())); }
                        if session.is_some() && dock::kind(&ty, &name).is_some() { lost.push((h, Instant::now())); }
                        nodes.insert(h, (parent, ty, name));
                    }
                    Change::Removed(h) => { waiting.retain(|d| d.0 != h); st.all.retain(|d| d.0 != h); st.done.retain(|d| d.0 != h); st.todo.retain(|d| d.0 != h); lost.retain(|d| d.0 != h); nodes.remove(&h); gone.push(h); }
                }
            }
        }
        if !waiting.is_empty() {
            if let Ok(mut st) = state.lock() {
                waiting.retain(|(h, what, since)| {
                    let (verdict, chain) = bar_background(&nodes, *h);
                    let say = |t: String| if let Some(s) = &session { s.log.line(&t); };
                    match verdict {
                        Some(true) => {
                            if clear_on { st.todo.push((*h, what.clone(), Instant::now())); }
                            st.all.push((*h, what.clone()));
                            say(format!("fond de la barre : {chain}"));
                            false
                        }
                        Some(false) => { say(format!("fond laissé : {chain}")); false }
                        None if since.elapsed() > Duration::from_secs(3) => { say(format!("fond laissé (parents inconnus) : {chain}")); false }
                        None => true,
                    }
                });
            }
        }
        let mut pending = false;
        if let Some(s) = &session {
            let id = s.id;
            let mut back = vec![];
            let want = up(s.clear);
            if let Ok(mut st) = state.lock() {
                if want != clear_on {
                    clear_on = want;
                    if want { st.todo = st.all.iter().map(|(h, w)| (*h, w.clone(), Instant::now())).collect(); }
                    else { st.todo.clear(); back = std::mem::take(&mut st.done); }
                }
                pending = !st.todo.is_empty();
            }
            if pending {
                let (tree, state, log) = (tree.clone(), state.clone(), s.log.clone());
                on_ui(&ui, move || apply(&tree, &state, &log));
            }
            if !back.is_empty() {
                let tree = tree.clone();
                on_ui(&ui, move || for (h, index) in &back { let _ = tree.ClearProperty(*h, *index); });
            }
            if !gone.is_empty() { on_ui(&ui, move || dock::remove(id, &gone)); }
            let mut found = vec![];
            lost.retain(|(h, since)| {
                let Some((parent, ty, name)) = nodes.get(h) else { return false };
                let Some(kind) = dock::kind(ty, name) else { return false };
                // Le bouton qui porte l'élément : lui ne bouge pas, il sert de repère.
                let (mut at, mut frame) = (*parent, None);
                let mut button = (kind == dock::Kind::Tray).then_some(at);
                for _ in 0..40 {
                    let Some((parent, ty, _)) = nodes.get(&at) else { break };
                    if button.is_none() && ((ty.starts_with("Taskbar.") && ty.ends_with("Button")) || ty == "SearchUx.SearchUI.SearchIconButton") { button = Some(at); }
                    if ty == "Taskbar.TaskbarFrame" || ty == "SystemTray.SystemTrayFrame" { frame = Some(at); break; }
                    at = *parent;
                }
                match (button, frame) {
                    (Some(button), Some(frame)) => { found.push(dock::Found { icon: *h, button, frame, kind }); false }
                    _ => since.elapsed() < Duration::from_secs(5),
                }
            });
            let fresh = !found.is_empty();
            if fresh {
                s.log.line(&format!("{} éléments suivis", found.len()));
                let (diag, log) = (diag.clone(), s.log.clone());
                on_ui(&ui, move || { dock::add(id, &diag, &found, &log); dock::enable(id, dock_on); });
            }
            let now = s.tune.map(|e| e.is_some_and(up));
            if now != mode || fresh {
                mode = now;
                on_ui(&ui, move || dock::tune(id, now));
            }
            let want = up(s.dock);
            if want != dock_on { dock_on = want; on_ui(&ui, move || dock::enable(id, dock_on)); }
            tick += 1;
            if tick % 2 == 0 && dock::RAISED.load(std::sync::atomic::Ordering::Relaxed) { on_ui(&ui, move || dock::settle(id)); }
        }

        // Fin de l'appli, ou une autre qui se présente à la porte (elle prend la place).
        let mut waits = vec![];
        if let Some(s) = &session { waits.extend([s.app, s.stop]); }
        if let Some(d) = &door { waits.push(d.call); }
        if waits.is_empty() { break; }
        let r = WaitForMultipleObjects(&waits, false, if pending || !lost.is_empty() { 60 } else { 250 });
        if r == WAIT_TIMEOUT { continue; }
        let called = door.is_some() && (r.0 - WAIT_OBJECT_0.0) as usize == waits.len() - 1;
        if let Some(s) = session.take() {
            let (id, tree, state, log) = (s.id, tree.clone(), state.clone(), s.log.clone());
            on_ui(&ui, move || {
                dock::stop(id);
                if let Ok(mut st) = state.lock() {
                    for (h, index) in std::mem::take(&mut st.done) { let r = tree.ClearProperty(h, index); log.line(&format!("fond rendu : {r:?}")); }
                    st.todo.clear();
                }
            });
            s.log.line(&format!("fin : {} éléments connus, le module attend la prochaine appli", nodes.len()));
            s.close();
            (clear_on, dock_on, mode) = (false, true, [false; 4]);
            lost.clear();
        }
        if called {
            if let Some(s) = door.as_ref().and_then(|d| Session::open(&d.read())) {
                s.log.line(&format!("reprise par la porte : {} éléments connus", nodes.len()));
                // Les icônes déjà là sont reprises d'un coup.
                lost = nodes.iter().filter(|(_, (_, ty, name))| dock::kind(ty, name).is_some()).map(|(h, _)| (*h, Instant::now())).collect();
                session = Some(s);
            }
        }
    }
    // Jamais de désabonnement : il peut rester bloqué, et l'Explorateur refuse alors tout nouvel abonné jusqu'à son redémarrage.
    drop(cb);
    Ok(())
}

#[implement(IObjectWithSite)]
struct Site;

impl IObjectWithSite_Impl for Site_Impl {
    fn SetSite(&self, site: Ref<'_, IUnknown>) -> Result<()> {
        if let Some(site) = site.as_ref() {
            let raw = Sent(site.clone().into_raw());
            std::thread::spawn(move || unsafe { let raw = raw; run(raw) });
        }
        Ok(())
    }
    fn GetSite(&self, _: *const GUID, _: *mut *mut c_void) -> Result<()> { Err(E_NOTIMPL.into()) }
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<'_, IUnknown>, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        if !outer.is_null() { return Err(CLASS_E_NOAGGREGATION.into()); }
        let site: IObjectWithSite = Site.into();
        unsafe { site.query(iid, out).ok() }
    }
    fn LockServer(&self, _: BOOL) -> Result<()> { Ok(()) }
}

#[no_mangle]
unsafe extern "system" fn DllGetClassObject(clsid: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if clsid.is_null() || iid.is_null() || out.is_null() { return E_POINTER; }
    *out = std::ptr::null_mut();
    if *clsid != CLSID_TAP { return CLASS_E_CLASSNOTAVAILABLE; }
    let f: IClassFactory = Factory.into();
    f.query(iid, out)
}

/// Jamais déchargée pendant que l'Explorateur tourne : un fil pourrait encore s'en servir.
#[no_mangle]
extern "system" fn DllCanUnloadNow() -> HRESULT { S_FALSE }
