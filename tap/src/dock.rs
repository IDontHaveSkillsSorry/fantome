//! Effet de survol de la vraie barre : ce qui est sous la souris grossit et s'avance, ses voisins un peu moins.
//! Icônes, Rechercher, zone système et horloge. Tout se passe sur le fil d'affichage de la barre ; rien ne tourne au repos.
//!
//! On passe par `RenderTransform` et surtout pas par `UIElement.Scale` / `Translation` : la barre anime ses propres
//! icônes avec `ElementCompositionPreview.GetElementVisual`, et Windows interdit de mélanger les deux sur un même élément.
//! Le premier arrivé gagne, l'autre reçoit une erreur ; quand c'est l'Explorateur, il s'arrête net (0xc000027b).
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use windows::core::{implement, interface, Interface, GUID, HRESULT, HSTRING, IInspectable, IUnknown, IUnknown_Vtbl};
use windows::Win32::Foundation::{POINT, S_OK};
use windows::Win32::System::WinRT::{RoActivateInstance, RoGetActivationFactory};
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetClassNameW, GetCursorPos, WindowFromPoint, GA_ROOT};

use crate::{Handle, IDiag, Log};

const ELEMENT: GUID = GUID::from_u128(0x676d0be9_b65c_41c6_ba40_58cf87f201c1);
const TRANSFORM: GUID = GUID::from_u128(0xc8a4385b_f24a_4701_a265_a78846f142b9);
const TARGET: GUID = GUID::from_u128(0x2b1af03d_1ed2_4b59_bd00_7594ee92832b);

/// Vitesse de l'animation : 95 % du chemin en 3/SPEED secondes, soit 170 ms.
const SPEED: f32 = 18.0;
/// Distance, en largeurs d'élément, où l'effet s'éteint.
const REACH: f32 = 1.75;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct V2 { x: f32, y: f32 }
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct R4 { x: f32, y: f32, w: f32, h: f32 }

type Raw = *mut c_void;
type Get<T> = unsafe extern "system" fn(Raw, *mut T) -> HRESULT;
type Put<T> = unsafe extern "system" fn(Raw, T) -> HRESULT;

/// Méthode n° `i` d'une interface WinRT (après les 6 communes). L'ordre vient des en-têtes du SDK Windows.
unsafe fn slot<F: Copy>(p: &IUnknown, i: usize) -> F {
    let table = *(p.as_raw() as *const *const usize);
    std::mem::transmute_copy::<usize, F>(&*table.add(6 + i))
}
unsafe fn get<T: Default>(p: &IUnknown, i: usize) -> Option<T> { let mut v = T::default(); slot::<Get<T>>(p, i)(p.as_raw(), &mut v).is_ok().then_some(v) }
unsafe fn put<T>(p: &IUnknown, i: usize, v: T) -> HRESULT { slot::<Put<T>>(p, i)(p.as_raw(), v) }
unsafe fn as_(p: &IUnknown, id: &GUID) -> Option<IUnknown> {
    let mut o: Raw = std::ptr::null_mut();
    (p.query(id, &mut o).is_ok() && !o.is_null()).then(|| IUnknown::from_raw(o))
}
unsafe fn element(diag: &IDiag, h: Handle) -> Option<IUnknown> {
    let mut o: Raw = std::ptr::null_mut();
    if diag.FromHandle(h, &mut o).is_err() || o.is_null() { return None; }
    as_(&IUnknown::from_raw(o), &ELEMENT)
}
/// Rectangle d'un élément dans sa barre (sans les effets posés sur ses enfants).
unsafe fn bounds(e: &IUnknown) -> Option<R4> {
    let size: V2 = get(e, 17)?;
    let mut t: Raw = std::ptr::null_mut();
    let to: unsafe extern "system" fn(Raw, Raw, *mut Raw) -> HRESULT = slot(e, 92);
    if to(e.as_raw(), std::ptr::null_mut(), &mut t).is_err() || t.is_null() { return None; }
    let t = IUnknown::from_raw(t);
    let mut out = R4::default();
    let f: unsafe extern "system" fn(Raw, R4, *mut R4) -> HRESULT = slot(&t, 3);
    f(t.as_raw(), R4 { x: 0.0, y: 0.0, w: size.x, h: size.y }, &mut out).is_ok().then_some(out)
}
#[interface("e4385929-c004-4bcf-8970-359486e39f88")]
unsafe trait IPointerHandler: IUnknown {
    fn Invoke(&self, sender: *mut c_void, args: *mut c_void) -> HRESULT;
}
#[implement(IPointerHandler)]
struct Handler { id: u64, frame: Handle, leave: bool }
impl IPointerHandler_Impl for Handler_Impl {
    unsafe fn Invoke(&self, _: *mut c_void, args: *mut c_void) -> HRESULT {
        if self.leave { hover(self.id, self.frame, None); return S_OK; }
        if args.is_null() { return S_OK; }
        let mut p: Raw = std::ptr::null_mut();
        if let Some(args) = IUnknown::from_raw_borrowed(&args) {
            let at: unsafe extern "system" fn(Raw, Raw, *mut Raw) -> HRESULT = slot(args, 4);
            if at(args.as_raw(), std::ptr::null_mut(), &mut p).is_ok() && !p.is_null() {
                let p = windows::UI::Input::PointerPoint::from_raw(p);
                if let Ok(pos) = p.Position() { hover(self.id, self.frame, Some(pos.X)); }
            }
        }
        S_OK
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind { App, Badge, Tray }
/// `place` : le bouton, qui ne bouge pas. `el` : ce qui grossit. `now` va vers `goal`, de 0 à 1.
struct Icon { h: Handle, frame: Handle, button: Handle, kind: Kind, place: IUnknown, el: IUnknown, fx: Option<(IUnknown, Raw)>, now: f32, goal: f32, grow: f32, lift: f32, bad: bool }
/// Les éléments de la barre qu'on anime.
pub fn kind(ty: &str, name: &str) -> Option<Kind> {
    match (ty, name) {
        ("SystemTray.IconView" | "SystemTray.ChevronIconView", _) => Some(Kind::Tray),
        (_, "Icon") => Some(Kind::App),
        (_, "OverlayIcon") => Some(Kind::Badge),
        _ => None,
    }
}
struct Frame { h: Handle, el: IUnknown, moved: i64, left: i64 }
struct Dock { icons: Vec<Icon>, frames: Vec<Frame>, log: Log, on: bool, beat: Option<i64>, last: Instant, mouse: Option<(Handle, Option<f32>)>, /** Seule l'icône visée bouge ; elle saute au lieu de grossir ; force. */ alone: bool, jump: bool, force: f32 }

thread_local! { static DOCKS: RefCell<HashMap<u64, Dock>> = RefCell::default(); }
/// Sans jamais paniquer : une panique ici arrêterait l'Explorateur.
fn docks<T: Default>(f: impl FnOnce(&RefCell<HashMap<u64, Dock>>) -> T) -> T { DOCKS.try_with(f).unwrap_or_default() }

pub struct Found { pub icon: Handle, pub button: Handle, pub frame: Handle, pub kind: Kind }

/// Nouvelles icônes repérées dans la barre.
pub unsafe fn add(id: u64, diag: &IDiag, found: &[Found], log: &Log) {
    docks(|d| {
        let Ok(mut d) = d.try_borrow_mut() else { return };
        let d = d.entry(id).or_insert_with(|| Dock { icons: vec![], frames: vec![], log: log.clone(), on: true, beat: None, last: Instant::now(), mouse: None, alone: false, jump: false, force: 1.0 });
        for f in found {
            if d.icons.iter().any(|i| i.h == f.icon) { continue; }
            let (Some(el), Some(place)) = (element(diag, f.icon), element(diag, f.button)) else { continue };
            d.icons.push(Icon { h: f.icon, frame: f.frame, button: f.button, kind: f.kind, place, el, fx: None, now: 0.0, goal: 0.0, grow: 0.0, lift: 0.0, bad: false });
            if d.frames.iter().any(|x| x.h == f.frame) { continue; }
            let Some(el) = element(diag, f.frame) else { continue };
            let listen = |i: usize, leave: bool| -> i64 {
                let h: IPointerHandler = Handler { id, frame: f.frame, leave }.into();
                let mut token = 0i64;
                let f: unsafe extern "system" fn(Raw, Raw, *mut i64) -> HRESULT = slot(&el, i);
                let hr = f(el.as_raw(), h.as_raw(), &mut token);
                log.line(&format!("survol ({}) : {hr:?}", if leave { "sortie" } else { "mouvement" }));
                token
            };
            let (moved, left) = (listen(53, false), listen(59, true));
            d.frames.push(Frame { h: f.frame, el, moved, left });
        }
    });
}

unsafe fn restore(icons: &[Icon]) {
    for i in icons {
        if let Some((_, before)) = &i.fx {
            let _ = put::<Raw>(&i.el, 8, *before);
            if !before.is_null() { drop(IUnknown::from_raw(*before)); }
        }
    }
}

pub unsafe fn remove(id: u64, gone: &[Handle]) {
    docks(|d| if let Ok(mut d) = d.try_borrow_mut() { if let Some(d) = d.get_mut(&id) {
        // Windows recycle ses boutons : on lui rend l'élément comme il était, sinon il reviendrait déjà transformé.
        let (out, keep) = std::mem::take(&mut d.icons).into_iter().partition(|i| gone.contains(&i.h));
        d.icons = keep;
        restore(&out);
        d.frames.retain(|f| !gone.contains(&f.h));
    } });
}

/// Remet tout comme avant.
pub unsafe fn stop(id: u64) {
    let dock = docks(|d| d.try_borrow_mut().ok().and_then(|mut d| d.remove(&id)));
    let Some(d) = dock else { return };
    if let Some(t) = d.beat { quiet(t); }
    for f in &d.frames { let _ = put::<i64>(&f.el, 54, f.moved); let _ = put::<i64>(&f.el, 60, f.left); }
    restore(&d.icons);
}

/// Active ou coupe l'effet sans rien décharger.
pub unsafe fn enable(id: u64, on: bool) {
    docks(|d| if let Ok(mut d) = d.try_borrow_mut() { if let Some(d) = d.get_mut(&id) {
        d.on = on;
        if !on { for i in &mut d.icons { i.goal = 0.0; } beat(id, d); }
    } });
}

/// Façon de bouger : [icône seule, saut, discret, fort].
pub unsafe fn tune(id: u64, m: [bool; 4]) {
    docks(|d| if let Ok(mut d) = d.try_borrow_mut() { if let Some(d) = d.get_mut(&id) {
        (d.alone, d.jump) = (m[0], m[1]);
        d.force = if m[2] { 0.5 } else if m[3] { 1.4 } else { 1.0 };
    } });
}

/// Appelle `step` à chaque image, tant que quelque chose bouge.
unsafe fn beat(id: u64, d: &mut Dock) {
    if d.beat.is_some() { return; }
    let Some(target) = target() else { return };
    let h = windows::Foundation::EventHandler::<IInspectable>::new(move |_, _| { step(id); Ok(()) });
    let mut token = 0i64;
    let f: unsafe extern "system" fn(Raw, Raw, *mut i64) -> HRESULT = slot(&target, 0);
    if f(target.as_raw(), h.as_raw(), &mut token).is_ok() { d.beat = Some(token); d.last = Instant::now(); }
}
unsafe fn quiet(token: i64) { if let Some(t) = target() { let _ = put::<i64>(&t, 1, token); } }
unsafe fn target() -> Option<IUnknown> {
    let mut o: Raw = std::ptr::null_mut();
    let any: windows::Win32::System::WinRT::IActivationFactory = RoGetActivationFactory(&HSTRING::from("Windows.UI.Xaml.Media.CompositionTarget")).ok()?;
    (any.query(&TARGET, &mut o).is_ok() && !o.is_null()).then(|| IUnknown::from_raw(o))
}

/// Retient où est la souris (None : partie). Le calcul attend l'image suivante : une souris de jeu bouge 1000 fois par seconde.
unsafe fn hover(id: u64, frame: Handle, x: Option<f32>) {
    docks(|d| {
        let Ok(mut d) = d.try_borrow_mut() else { return };
        let Some(d) = d.get_mut(&id) else { return };
        if let Some((f, None)) = d.mouse { if f != frame { aim(d, f, None); } }
        d.mouse = Some((frame, x));
        beat(id, d);
    });
}

/// Décide de la taille visée pour chaque élément d'une barre.
unsafe fn aim(d: &mut Dock, frame: Handle, x: Option<f32>) {
    let x = x.filter(|_| d.on);
    for i in d.icons.iter_mut().filter(|i| i.frame == frame && !i.bad) {
        i.goal = 0.0;
        let (Some(x), Some(b)) = (x, bounds(&i.place)) else { continue };
        if b.w < 2.0 { continue; }
        // Un élément large (champ de recherche, horloge) compte en entier, et grossit moins : il prend déjà de la place.
        let size = if i.kind == Kind::Tray { b.w.clamp(20.0, 44.0) } else { 44.0 };
        let far = ((x - (b.x + b.w / 2.0)).abs() - (b.w - size).max(0.0) / 2.0).max(0.0) / size;
        // Seule ou en saut : pas d'effet sur les voisines.
        if d.alone || d.jump { if x >= b.x && x < b.x + b.w { i.goal = 1.0; } }
        else if far < REACH { i.goal = (1.0 + (std::f32::consts::PI * far / REACH).cos()) / 2.0; }
        (i.grow, i.lift) = match i.kind {
            Kind::Tray if b.w > 56.0 => (0.12, 1.0),
            Kind::Tray => (0.26, 2.0),
            _ if b.w > 60.0 => (0.14, 2.0),
            _ => (0.36, 4.0),
        };
        if d.jump { (i.grow, i.lift) = (0.0, i.lift * 2.0); }
        i.grow *= d.force;
        i.lift *= d.force;
    }
    // Centre de chaque élément qui se met en mouvement ; une pastille tourne autour du centre de son icône.
    let at: Vec<Option<V2>> = d.icons.iter().map(|i| {
        if i.goal == 0.0 || i.now != 0.0 || i.bad { return None; }
        let b = bounds(&i.el)?;
        let c = if i.kind == Kind::Badge { d.icons.iter().find(|o| o.button == i.button && o.kind == Kind::App && o.now == 0.0).and_then(|o| bounds(&o.el)).unwrap_or(b) } else { b };
        // L'horloge touche le bord de l'écran : elle grandit vers la gauche.
        let side = if i.kind == Kind::Tray && b.w > 56.0 { 1.0 } else { 0.5 };
        Some(V2 { x: c.x + c.w * side - b.x, y: c.y + c.h / 2.0 - b.y })
    }).collect();
    let log = d.log.clone();
    for (i, c) in d.icons.iter_mut().zip(at) {
        let Some(c) = c else { continue };
        if i.fx.is_none() {
            let Some(t) = RoActivateInstance(&HSTRING::from("Windows.UI.Xaml.Media.CompositeTransform")).ok().and_then(|t| as_(&t.into(), &TRANSFORM)) else { i.bad = true; continue };
            let mut before: Raw = std::ptr::null_mut();
            let _ = slot::<Get<Raw>>(&i.el, 7)(i.el.as_raw(), &mut before);
            // Par défaut, Windows donne une matrice neutre ; toute autre transformation appartient à la barre.
            if let Some(b) = IUnknown::from_raw_borrowed(&before) {
                let class = b.cast::<IInspectable>().and_then(|b| b.GetRuntimeClassName()).map(|c| c.to_string()).unwrap_or_default();
                if class != "Windows.UI.Xaml.Media.MatrixTransform" { log.line(&format!("déjà transformé, laissé tranquille : {class}")); drop(IUnknown::from_raw(before)); i.bad = true; continue; }
            }
            let hr = put::<Raw>(&i.el, 8, t.as_raw());
            if hr.is_err() { log.line(&format!("élément non animé : {hr:?}")); i.bad = true; continue; }
            i.fx = Some((t, before));
        }
        if let Some((t, _)) = &i.fx { let _ = put::<f64>(t, 1, c.x as f64); let _ = put::<f64>(t, 3, c.y as f64); }
    }
    RAISED.store(d.icons.iter().any(|i| i.goal > 0.0), Ordering::Relaxed);
}

/// Une image de l'animation.
unsafe fn step(id: u64) {
    docks(|d| {
        let Ok(mut d) = d.try_borrow_mut() else { return };
        let Some(d) = d.get_mut(&id) else { return };
        let dt = d.last.elapsed().as_secs_f32().min(0.05);
        d.last = Instant::now();
        let ease = 1.0 - (-dt * SPEED).exp();
        if let Some((f, x)) = d.mouse.take() { aim(d, f, x); }
        let mut moving = false;
        for i in d.icons.iter_mut().filter(|i| !i.bad && i.now != i.goal) {
            i.now += (i.goal - i.now) * ease;
            if (i.now - i.goal).abs() < 0.004 { i.now = i.goal; } else { moving = true; }
            let Some((t, _)) = &i.fx else { i.now = i.goal; continue };
            let s = (1.0 + i.grow * i.now) as f64;
            let _ = put::<f64>(t, 5, s);
            let _ = put::<f64>(t, 7, s);
            let _ = put::<f64>(t, 17, (-i.lift * i.now) as f64);
        }
        if !moving { if let Some(t) = d.beat.take() { quiet(t); } }
    });
}

/// Un élément est agrandi en ce moment.
pub static RAISED: AtomicBool = AtomicBool::new(false);

/// Filet de sécurité : la souris a quitté la barre sans que Windows le dise.
pub unsafe fn settle(id: u64) {
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    let mut b = [0u16; 64];
    let n = GetClassNameW(GetAncestor(WindowFromPoint(p), GA_ROOT), &mut b) as usize;
    let class = String::from_utf16_lossy(b.get(..n).unwrap_or(&[]));
    if class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd" { return; }
    let up: Vec<Handle> = docks(|d| d.try_borrow().ok().and_then(|d| d.get(&id).map(|d| d.icons.iter().filter(|i| i.goal > 0.0).map(|i| i.frame).collect())).unwrap_or_default());
    for f in up { hover(id, f, None); }
}

