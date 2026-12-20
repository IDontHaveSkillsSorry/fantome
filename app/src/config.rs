//! Réglages, dans `fantome.json` à côté de l'appli.
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind { Meteo, Musique, Ram, Gpu, Reseau, Jeu, Cpu, Batterie, Disque, Debit, Son }
pub const COUNT: usize = 11;
pub const KINDS: [(Kind, &str, &str); COUNT] = [
    (Kind::Meteo, "meteo", "Météo"), (Kind::Musique, "musique", "Musique"), (Kind::Ram, "ram", "Mémoire"),
    (Kind::Gpu, "gpu", "Carte graphique"), (Kind::Reseau, "reseau", "Réseau"), (Kind::Jeu, "jeu", "Mode jeu"),
    (Kind::Cpu, "cpu", "Processeur"), (Kind::Batterie, "batterie", "Batterie"), (Kind::Disque, "disque", "Disques"),
    (Kind::Debit, "debit", "Débit"), (Kind::Son, "son", "Son"),
];
impl Kind {
    pub fn label(self) -> &'static str { KINDS.iter().find(|k| k.0 == self).unwrap().2 }
    pub fn id(self) -> &'static str { KINDS.iter().find(|k| k.0 == self).unwrap().1 }
    /// Rang dans la liste des dessins au choix ; la météo et la musique suivent ce qu'elles affichent.
    pub fn slot(self) -> Option<usize> { SLOTS.iter().position(|k| *k == self) }
}
/// Widgets dont on choisit le dessin, dans l'ordre du fichier (les quatre premiers d'abord, pour les anciens réglages).
pub const SLOTS: [Kind; 9] = [Kind::Ram, Kind::Gpu, Kind::Reseau, Kind::Jeu, Kind::Cpu, Kind::Batterie, Kind::Disque, Kind::Debit, Kind::Son];

/// Choix possibles, tels qu'écrits dans le fichier ; le réglage garde le rang.
pub const STYLES: [&str; 5] = ["anneau", "barre", "courbe", "pastille", "texte"];
pub const FONDS: [&str; 3] = ["aucun", "verre", "contour"];
pub const SIZES: [&str; 3] = ["petite", "normale", "grande"];
pub const PACKS: [&str; 4] = ["ligne", "plein", "duo", "windows"];
pub const TINTS: [&str; 3] = ["blanc", "couleur", "multicolore"];
pub const EFFECTS: [&str; 3] = ["loupe", "seule", "saut"];
pub const FORCES: [&str; 3] = ["discret", "normal", "fort"];
pub const OPENS: [&str; 2] = ["survol", "clic"];
pub const BACKS: [&str; 3] = ["verre", "sombre", "teinte"];
pub const CORNERS: [&str; 3] = ["carres", "legers", "arrondis"];
pub const SCALES: [&str; 3] = ["petits", "normaux", "grands"];
pub const BAR_BACKS: [&str; 3] = ["transparente", "floutee", "sombre"];

/// L'allure des widgets.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look { pub style: u8, pub back: u8, pub size: u8, pub pack: u8, pub tint: u8, /** Dessin choisi, dans l'ordre de `SLOTS`. */ pub glyphs: [u8; 9], pub viz: bool }
impl Default for Look { fn default() -> Self { Self { style: 0, back: 0, size: 1, pack: 0, tint: 0, glyphs: [0; 9], viz: true } } }

/// L'allure des panneaux qui s'ouvrent au-dessus des widgets.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Menu { pub click: bool, pub back: u8, pub corner: u8, pub size: u8, pub slide: bool }
impl Default for Menu { fn default() -> Self { Self { click: false, back: 0, corner: 2, size: 1, slide: true } } }

/// Un widget posé sur l'écran de verrouillage. `x`, `y` : coin haut gauche, en part de l'écran.
/// `size` : petit, moyen, grand ; `form` : barre (comme sur la barre des tâches), carte, détails (le panneau entier).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LockItem { pub kind: Kind, pub x: f32, pub y: f32, pub size: u8, pub form: u8 }
pub const LOCK_SIZES: [&str; 3] = ["petit", "moyen", "grand"];
pub const LOCK_FORMS: [&str; 3] = ["barre", "carte", "details"];
pub const LOCK_BACKS: [&str; 3] = ["verre", "sombre", "aucun"];

/// Écran de verrouillage : une image du fond choisi, avec des widgets posés où l'on veut.
#[derive(Clone, PartialEq, Debug)]
pub struct Lock { pub on: bool, /** Image perso plutôt que le fond d'écran. */ pub own: bool, /** Fond des widgets. */ pub back: u8, pub items: Vec<LockItem> }
impl Lock {
    /// Place libre pour un widget ajouté : en colonne à gauche, puis à côté.
    pub fn spot(n: usize) -> (f32, f32) { (0.035 + (n / 4) as f32 * 0.16, 0.2 + (n % 4) as f32 * 0.17) }
}
impl Default for Lock {
    fn default() -> Self {
        let items = [Kind::Meteo, Kind::Ram, Kind::Cpu].iter().enumerate().map(|(i, k)| { let (x, y) = Lock::spot(i); LockItem { kind: *k, x, y, size: 1, form: 1 } }).collect();
        Self { on: false, own: false, back: 0, items }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Widget { pub kind: Kind, pub on: bool, pub left: bool }

#[derive(Clone, PartialEq)]
pub struct City { pub name: String, pub lat: f64, pub lon: f64 }

#[derive(Clone, PartialEq)]
pub struct Config {
    pub widgets: Vec<Widget>,
    pub accent: String,
    pub city: City,
    pub second: bool,
    pub clear: bool,
    /// Fond posé derrière la barre effacée : 0 transparente, 1 floutée, 2 sombre ; `shade` : sombre dès qu'une fenêtre est agrandie.
    pub bar_back: u8,
    pub shade: bool,
    /// Les vraies icônes grossissent au survol.
    pub dock: bool,
    /// Comment elles grossissent, et à quel point.
    pub effect: u8,
    pub force: u8,
    pub look: Look,
    pub menu: Menu,
    pub lock: Lock,
    pub fahrenheit: bool,
    pub close: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            // Les widgets ajoutés après la première version restent éteints : la barre ne change pas d'elle-même.
            widgets: KINDS.iter().map(|k| Widget { kind: k.0, on: (k.0 as usize) < 6, left: matches!(k.0, Kind::Meteo | Kind::Musique) }).collect(),
            accent: "#ffffff".into(),
            city: City { name: "Paris".into(), lat: 48.8534, lon: 2.3488 },
            second: true,
            clear: true,
            bar_back: 0,
            shade: true,
            dock: true,
            effect: 0,
            force: 1,
            look: Look::default(),
            menu: Menu::default(),
            lock: Lock::default(),
            fahrenheit: false,
            close: vec![],
        }
    }
}

pub fn dir() -> PathBuf { std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_default() }

fn pick(v: &Value, list: &[&str], d: u8) -> u8 { v.as_str().and_then(|x| list.iter().position(|y| *y == x)).map(|i| i as u8).unwrap_or(d) }

impl Config {
    pub fn load() -> Self { crate::files::read_json(&dir().join("fantome.json")).map(|v| Self::from_value(&v)).unwrap_or_default() }

    /// Lit des réglages ; ce qui manque garde sa valeur par défaut.
    pub fn from_value(v: &Value) -> Self {
        let mut c = Self::default();
        if let Some(list) = v["widgets"].as_array() {
            let mut w: Vec<Widget> = vec![];
            for x in list {
                if let Some(k) = KINDS.iter().find(|k| Some(k.1) == x["id"].as_str()) {
                    if w.iter().all(|y| y.kind != k.0) { w.push(Widget { kind: k.0, on: x["actif"].as_bool().unwrap_or(true), left: x["gauche"].as_bool().unwrap_or(false) }); }
                }
            }
            for d in &c.widgets { if w.iter().all(|y| y.kind != d.kind) { w.push(*d); } }
            c.widgets = w;
        }
        if let Some(a) = v["accent"].as_str() { if a.len() == 7 && a.starts_with('#') { c.accent = a.into(); } }
        if let (Some(n), Some(a), Some(o)) = (v["ville"]["nom"].as_str(), v["ville"]["lat"].as_f64(), v["ville"]["lon"].as_f64()) { c.city = City { name: n.into(), lat: a, lon: o }; }
        c.second = v["deuxieme_ecran"].as_bool().unwrap_or(true);
        c.clear = v["barre_transparente"].as_bool().unwrap_or(true);
        c.bar_back = pick(&v["fond_barre"], &BAR_BACKS, 0);
        c.shade = v["sombre_si_agrandie"].as_bool().unwrap_or(true);
        c.dock = v["icones_animees"].as_bool().unwrap_or(true);
        c.effect = pick(&v["effet_survol"], &EFFECTS, 0);
        c.force = pick(&v["force_survol"], &FORCES, 1);
        let a = &v["apparence"];
        let mut glyphs = [0u8; 9];
        for (i, g) in glyphs.iter_mut().enumerate() { *g = a["dessins"][i].as_u64().unwrap_or(0).min(10) as u8; }
        c.look = Look { style: pick(&a["style"], &STYLES, 0), back: pick(&a["fond"], &FONDS, 0), size: pick(&a["taille"], &SIZES, 1), pack: pick(&a["famille"], &PACKS, 0), tint: pick(&a["teinte"], &TINTS, 0), glyphs, viz: a["visualiseur"].as_bool().unwrap_or(true) };
        let m = &v["menus"];
        c.menu = Menu { click: pick(&m["ouverture"], &OPENS, 0) == 1, back: pick(&m["fond"], &BACKS, 0), corner: pick(&m["coins"], &CORNERS, 2), size: pick(&m["taille"], &SCALES, 1), slide: m["animation"].as_bool().unwrap_or(true) };
        c.fahrenheit = v["unite"].as_str() == Some("fahrenheit");
        let l = &v["verrouillage"];
        if l.is_object() {
            let mut items: Vec<LockItem> = vec![];
            for x in l["widgets"].as_array().into_iter().flatten() {
                // 1.2.0 : une simple liste de noms, rangée en colonne.
                let id = x.as_str().or_else(|| x["id"].as_str());
                let Some(k) = KINDS.iter().find(|k| Some(k.1) == id) else { continue };
                if items.iter().any(|i| i.kind == k.0) { continue; }
                let (dx, dy) = Lock::spot(items.len());
                let f = |n: &str, d: f32| x[n].as_f64().map(|v| (v as f32).clamp(0.0, 0.98)).unwrap_or(d);
                items.push(LockItem { kind: k.0, x: f("x", dx), y: f("y", dy), size: pick(&x["taille"], &LOCK_SIZES, 1), form: pick(&x["forme"], &LOCK_FORMS, 1) });
            }
            c.lock = Lock { on: l["actif"].as_bool().unwrap_or(false), own: l["fond"].as_str() == Some("image"), back: pick(&l["cartes"], &LOCK_BACKS, 0), items };
        }
        if let Some(l) = v["mode_jeu_fermer"].as_array() { c.close = l.iter().filter_map(|x| x.as_str().map(String::from)).collect(); }
        c
    }

    pub fn to_value(&self) -> Value {
        json!({
            "widgets": self.widgets.iter().map(|w| json!({ "id": w.kind.id(), "actif": w.on, "gauche": w.left })).collect::<Vec<_>>(),
            "accent": self.accent,
            "ville": { "nom": self.city.name, "lat": self.city.lat, "lon": self.city.lon },
            "deuxieme_ecran": self.second,
            "barre_transparente": self.clear,
            "fond_barre": BAR_BACKS[self.bar_back.min(2) as usize],
            "sombre_si_agrandie": self.shade,
            "icones_animees": self.dock,
            "effet_survol": EFFECTS[self.effect as usize],
            "force_survol": FORCES[self.force as usize],
            "apparence": {
                "style": STYLES[self.look.style as usize], "fond": FONDS[self.look.back as usize], "taille": SIZES[self.look.size as usize],
                "famille": PACKS[self.look.pack as usize], "teinte": TINTS[self.look.tint as usize], "dessins": self.look.glyphs, "visualiseur": self.look.viz,
            },
            "menus": {
                "ouverture": OPENS[self.menu.click as usize], "fond": BACKS[self.menu.back as usize], "coins": CORNERS[self.menu.corner as usize],
                "taille": SCALES[self.menu.size as usize], "animation": self.menu.slide,
            },
            "unite": if self.fahrenheit { "fahrenheit" } else { "celsius" },
            "verrouillage": {
                "actif": self.lock.on, "fond": if self.lock.own { "image" } else { "fond_ecran" }, "cartes": LOCK_BACKS[self.lock.back.min(2) as usize],
                "widgets": self.lock.items.iter().map(|i| json!({ "id": i.kind.id(), "x": i.x, "y": i.y, "taille": LOCK_SIZES[i.size.min(2) as usize], "forme": LOCK_FORMS[i.form.min(2) as usize] })).collect::<Vec<_>>(),
            },
            "mode_jeu_fermer": self.close,
        })
    }

    pub fn save(&self) {
        let (tmp, end) = (dir().join("fantome.json.tmp"), dir().join("fantome.json"));
        if crate::files::write_json(&tmp, &self.to_value()) { let _ = std::fs::rename(tmp, end); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anciens_reglages() {
        let old = json!({
            "widgets": [{"id":"jeu","actif":true,"gauche":false},{"id":"meteo","actif":false,"gauche":true},{"id":"musique","actif":true,"gauche":true},{"id":"ram","actif":true,"gauche":false},{"id":"gpu","actif":true,"gauche":false},{"id":"reseau","actif":true,"gauche":false}],
            "accent": "#7cc7ff", "apparence": {"style":"pastille","famille":"duo","dessins":[2,1,5,3]}, "effet_survol": "saut",
        });
        let c = Config::from_value(&old);
        assert_eq!(c.widgets.len(), COUNT);
        assert_eq!(c.widgets[0].kind, Kind::Jeu);
        assert!(!c.widgets[1].on);
        assert!(c.widgets[6..].iter().all(|w| !w.on));
        assert_eq!(&c.look.glyphs[..5], &[2, 1, 5, 3, 0]);
        assert_eq!((c.look.style, c.look.pack, c.effect), (3, 2, 2));
        assert_eq!(c.menu, Menu::default());
        let mut c2 = c.clone();
        c2.menu = Menu { click: true, back: 2, corner: 0, size: 2, slide: false };
        (c2.bar_back, c2.shade) = (1, false);
        c2.lock = Lock { on: true, own: true, back: 2, items: vec![LockItem { kind: Kind::Musique, x: 0.5, y: 0.25, size: 2, form: 2 }, LockItem { kind: Kind::Gpu, x: 0.125, y: 0.75, size: 0, form: 0 }] };
        assert!(Config::from_value(&c2.to_value()) == c2);
    }
}
