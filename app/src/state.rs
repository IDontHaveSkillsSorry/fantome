//! Ce que les fils de mesure partagent avec l'interface.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use crate::config::City;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_DATA: u32 = WM_APP + 1;
pub const WM_VIZ: u32 = WM_APP + 2;
pub const WM_BARS: u32 = WM_APP + 3;
pub const BANDS: usize = 64;

#[derive(Clone, Default, PartialEq)]
pub struct Gpu { pub name: String, pub load: u32, pub temp: Option<u32>, pub used: u64, pub total: u64 }
#[derive(Clone, Default, PartialEq)]
pub struct Net { pub name: String, pub ping: Option<u32>, pub down: f64, pub up: f64, /** Reçu et envoyé depuis le lancement. */ pub got: u64, pub sent: u64 }
#[derive(Clone, Default, PartialEq)]
pub struct Battery { pub percent: u32, pub charging: bool, pub plugged: bool, /** Secondes restantes, quand Windows les estime. */ pub left: Option<u32>, pub saver: bool }
#[derive(Clone, Default, PartialEq)]
pub struct Disk { pub root: String, pub label: String, pub free: u64, pub total: u64 }
/// Volume du PC (sortie par défaut).
#[derive(Clone, Default, PartialEq)]
pub struct Sound { pub level: f32, pub muted: bool, pub device: String }
#[derive(Clone, Default, PartialEq)]
pub struct Hour { pub at: String, pub code: i64, pub day: bool, pub temp: i32, /** km/h */ pub wind: i32 }
#[derive(Clone, Default, PartialEq)]
pub struct Day { pub name: &'static str, pub code: i64, pub lo: i32, pub hi: i32 }
#[derive(Clone, Default, PartialEq)]
pub struct Weather { pub city: String, pub temp: i32, pub feels: i32, pub code: i64, pub day: bool, pub label: &'static str, pub hours: Vec<Hour>, pub days: Vec<Day>,
    /// Humidité (%), vent (km/h, d'où il vient en degrés), indice UV, et les 24 prochaines heures toutes les 3 h.
    pub humidity: Option<i32>, pub wind: Option<(i32, i32)>, pub uv: Option<f32>, pub curve: Vec<Hour> }
/// `idle` : Spotify est ouvert mais n'a encore rien joué.
#[derive(Clone)]
pub struct Media {
    pub title: String, pub artist: String, pub app: String, pub playing: bool, pub idle: bool, pub pos: f64, pub len: f64, pub at: Instant,
    pub shuffle: Option<bool>, pub repeat: Option<i32>, pub seek: bool,
}
/// Images carrées BGRA : pochette, vignette pour la barre, et version floue pour le fond du panneau.
pub struct Cover { pub size: u32, pub px: Vec<u8>, pub thumb: (u32, Vec<u8>), pub blur: (u32, Vec<u8>), pub color: Option<[f32; 4]> }
/// Dernières mesures, pour les courbes.
#[derive(Default)]
pub struct Hist { pub cpu: VecDeque<f32>, pub ram: VecDeque<f32>, pub gpu: VecDeque<f32>, pub ping: VecDeque<f32>, pub down: VecDeque<f32>, pub up: VecDeque<f32> }
pub const PAST: usize = 60;
pub fn push(v: &mut VecDeque<f32>, x: f32) { if v.len() >= PAST { v.pop_front(); } v.push_back(x); }
/// Une barre des tâches et ses deux zones libres, en pixels écran.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bar { pub hwnd: isize, pub rect: RECT, pub dpi: u32, pub main: bool, pub left: (i32, i32), pub right: (i32, i32), pub covered: bool,
    /// Rentrée par le masquage automatique de Windows (`rect` reste alors sa place une fois sortie).
    pub tucked: bool }
#[derive(Clone, Default, PartialEq)]
pub struct App { pub key: String, pub name: String, pub bytes: u64, pub closable: bool, pub icon: Option<Arc<Vec<u8>>> }

#[derive(Default)]
pub struct Data {
    pub ram: (u64, u64),
    pub gpu: Option<Gpu>,
    /// Occupation du processeur, 0 à 1.
    pub cpu: f32,
    pub cores: u32,
    pub cpu_name: String,
    pub procs: u32,
    pub battery: Option<Battery>,
    pub disks: Vec<Disk>,
    pub sound: Option<Sound>,
    pub net: Net,
    pub weather: Option<Weather>,
    pub weather_error: bool,
    pub media: Option<Media>,
    pub cover: Option<Arc<Cover>>,
    pub bands: Vec<f32>,
    pub bars: Vec<Bar>,
    pub apps: Vec<App>,
    pub city: Option<City>,
    /// Températures en degrés Fahrenheit.
    pub fahrenheit: bool,
    /// Recherche de ville en cours (texte tapé), puis résultat.
    pub ask_city: Option<String>,
    pub found_city: Option<Result<City, ()>>,
    pub volume: Option<(u32, Instant)>,
    /// Volume du lecteur, lu tant que le panneau Musique est ouvert.
    pub level: Option<f32>,
    pub hist: Hist,
    /// Applis en train de se fermer depuis le panneau Mémoire.
    pub closing: Vec<String>,
    pub game_busy: bool,
    pub game_note: String,
}

pub struct Shared {
    data: Mutex<Data>,
    pub ui: AtomicIsize,
    /// Plein écran quelque part : on ralentit tout.
    pub quiet: AtomicBool,
    /// Un panneau affiche la liste des applis.
    pub want_apps: AtomicBool,
    pub want_viz: AtomicBool,
    /// Un panneau est ouvert : mesures plus fréquentes.
    pub open: AtomicBool,
    pub want_level: AtomicBool,
}
pub type S = Arc<Shared>;

impl Shared {
    pub fn new() -> S { Arc::new(Self { data: Default::default(), ui: AtomicIsize::new(0), quiet: false.into(), want_apps: false.into(), want_viz: true.into(), open: false.into(), want_level: false.into() }) }
    pub fn lock(&self) -> MutexGuard<'_, Data> { self.data.lock().unwrap_or_else(|e| e.into_inner()) }
    pub fn post(&self, msg: u32) {
        let h = self.ui.load(Ordering::Relaxed);
        if h != 0 { unsafe { let _ = PostMessageW(Some(HWND(h as _)), msg, WPARAM(0), LPARAM(0)); } }
    }
    pub fn is_quiet(&self) -> bool { self.quiet.load(Ordering::Relaxed) }
}
