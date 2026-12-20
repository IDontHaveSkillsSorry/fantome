//! Fichiers : choix d'un fichier, images perso des widgets, et sauvegarde des réglages dans un seul fichier.
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;

/// Côté des images perso, en pixels.
pub const SIDE: u32 = 96;

/// Fenêtre de choix de fichier. `save` : nom proposé pour enregistrer ; sinon on ouvre.
pub fn pick(owner: HWND, save: Option<&str>, filter: &[(&str, &str)]) -> Option<PathBuf> {
    unsafe {
        let names: Vec<(HSTRING, HSTRING)> = filter.iter().map(|(a, b)| (HSTRING::from(*a), HSTRING::from(*b))).collect();
        let spec: Vec<COMDLG_FILTERSPEC> = names.iter().map(|(a, b)| COMDLG_FILTERSPEC { pszName: PCWSTR(a.as_ptr()), pszSpec: PCWSTR(b.as_ptr()) }).collect();
        let d: IFileDialog = match save {
            Some(_) => CoCreateInstance::<_, IFileSaveDialog>(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?.into(),
            None => CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?.into(),
        };
        let _ = d.SetFileTypes(&spec);
        if let Some(n) = save {
            let _ = d.SetFileName(&HSTRING::from(n));
            let _ = d.SetDefaultExtension(w!("json"));
            if let Ok(docs) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_Documents, KF_FLAG_DEFAULT, None) { let _ = d.SetFolder(&docs); }
        }
        d.Show(Some(owner)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.map(PathBuf::from)
    }
}

/// Image carrée BGRA prémultipliée, recadrée au centre puis réduite à `SIDE`.
pub fn image(path: &Path) -> Option<Vec<u8>> {
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let frame = f.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, GENERIC_READ_ACCESS, WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 { return None; }
        let n = w.min(h);
        let clip = f.CreateBitmapClipper().ok()?;
        clip.Initialize(&frame, &WICRect { X: ((w - n) / 2) as i32, Y: ((h - n) / 2) as i32, Width: n as i32, Height: n as i32 }).ok()?;
        let sc = f.CreateBitmapScaler().ok()?;
        sc.Initialize(&clip, SIDE, SIDE, WICBitmapInterpolationModeHighQualityCubic).ok()?;
        let c = f.CreateFormatConverter().ok()?;
        c.Initialize(&sc, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut px = vec![0u8; (SIDE * SIDE * 4) as usize];
        c.CopyPixels(std::ptr::null(), SIDE * 4, &mut px).ok()?;
        Some(px)
    }
}
/// Image recadrée pour couvrir exactement w × h (coupée au milieu), en BGRA prémultiplié.
pub fn cover(path: &Path, w: u32, h: u32) -> Option<Vec<u32>> {
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let frame = f.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, GENERIC_READ_ACCESS, WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
        let (mut iw, mut ih) = (0, 0);
        frame.GetSize(&mut iw, &mut ih).ok()?;
        if iw == 0 || ih == 0 || w == 0 || h == 0 { return None; }
        let k = (iw as f64 / w as f64).min(ih as f64 / h as f64);
        let (cw, ch) = (((w as f64 * k) as u32).clamp(1, iw), ((h as f64 * k) as u32).clamp(1, ih));
        let clip = f.CreateBitmapClipper().ok()?;
        clip.Initialize(&frame, &WICRect { X: ((iw - cw) / 2) as i32, Y: ((ih - ch) / 2) as i32, Width: cw as i32, Height: ch as i32 }).ok()?;
        let sc = f.CreateBitmapScaler().ok()?;
        sc.Initialize(&clip, w, h, WICBitmapInterpolationModeHighQualityCubic).ok()?;
        let c = f.CreateFormatConverter().ok()?;
        c.Initialize(&sc, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut px = vec![0u32; (w * h) as usize];
        c.CopyPixels(std::ptr::null(), w * 4, std::slice::from_raw_parts_mut(px.as_mut_ptr() as *mut u8, px.len() * 4)).ok()?;
        Some(px)
    }
}

/// Enregistre une image BGRA (opaque) en JPEG.
pub fn save_jpeg(px: &[u32], w: u32, h: u32, path: &Path) -> bool {
    let run = || -> windows::core::Result<()> {
        unsafe {
            let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let s = f.CreateStream()?;
            s.InitializeFromFilename(&HSTRING::from(path.as_os_str()), windows::Win32::Foundation::GENERIC_WRITE.0)?;
            let e = f.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
            e.Initialize(&s, WICBitmapEncoderNoCache)?;
            let (mut fr, mut props) = (None, None);
            e.CreateNewFrame(&mut fr, &mut props)?;
            let fr = fr.ok_or_else(windows::core::Error::empty)?;
            fr.Initialize(props.as_ref())?;
            fr.SetSize(w, h)?;
            let mut fmt = GUID_WICPixelFormat24bppBGR;
            fr.SetPixelFormat(&mut fmt)?;
            let stride = ((w * 3 + 3) & !3) as usize;
            let mut b = vec![0u8; stride * h as usize];
            for y in 0..h as usize {
                for x in 0..w as usize {
                    let p = px[y * w as usize + x];
                    b[y * stride + x * 3..y * stride + x * 3 + 3].copy_from_slice(&[p as u8, (p >> 8) as u8, (p >> 16) as u8]);
                }
            }
            fr.WritePixels(h, stride as u32, &b)?;
            fr.Commit()?;
            e.Commit()?;
            Ok(())
        }
    };
    run().is_ok()
}

/// Le fond d'écran actuel.
pub fn wallpaper() -> Option<PathBuf> {
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    // La copie de Windows d'abord : elle existe même quand l'image d'origine a été déplacée.
    let t = PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
    if t.exists() { return Some(t); }
    let mut b = [0u16; 520];
    unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, b.len() as u32, Some(b.as_mut_ptr() as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).ok()?; }
    let n = b.iter().position(|c| *c == 0).unwrap_or(0);
    let p = PathBuf::from(String::from_utf16_lossy(&b[..n]));
    (n > 0 && p.exists()).then_some(p)
}

const GENERIC_READ_ACCESS: windows::Win32::Foundation::GENERIC_ACCESS_RIGHTS = windows::Win32::Foundation::GENERIC_READ;

/// Dossier des images perso, à côté des réglages.
pub fn icons_dir(dir: &Path) -> PathBuf { dir.join("icones") }
/// L'image perso d'un widget, s'il en a une (le nom du fichier est l'identifiant du widget).
pub fn icon_file(dir: &Path, id: &str) -> Option<PathBuf> {
    std::fs::read_dir(icons_dir(dir)).ok()?.flatten().map(|e| e.path()).find(|p| p.file_stem().is_some_and(|s| s.eq_ignore_ascii_case(id)))
}
/// Range une copie de l'image choisie ; l'ancienne image du widget est remplacée.
pub fn set_icon(dir: &Path, id: &str, from: Option<&Path>) -> bool {
    if let Some(old) = icon_file(dir, id) { let _ = std::fs::remove_file(old); }
    let Some(from) = from else { return true };
    let ext = from.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| "png".into());
    let _ = std::fs::create_dir_all(icons_dir(dir));
    std::fs::copy(from, icons_dir(dir).join(format!("{id}.{ext}"))).is_ok()
}

// ------------------------------------------------------------------ sauvegarde dans un seul fichier

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn b64(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len() * 4 / 3 + 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 { s.push(if i <= c.len() { B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' }); }
    }
    s
}
pub fn unb64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for b in s.bytes().filter(|b| !b.is_ascii_whitespace() && *b != b'=') {
        acc = acc << 6 | B64.iter().position(|x| *x == b)? as u32;
        bits += 6;
        if bits >= 8 { bits -= 8; out.push((acc >> bits) as u8); }
    }
    Some(out)
}

/// Réglages et images perso d'un dossier d'appli, réunis en un seul document.
pub fn export(dir: &Path) -> Option<Value> {
    let mut v = read_json(&dir.join("fantome.json"))?;
    if !v.is_object() { return None; }
    let mut icons = serde_json::Map::new();
    for e in std::fs::read_dir(icons_dir(dir)).into_iter().flatten().flatten() {
        if let (Some(n), Ok(b)) = (e.file_name().to_str(), std::fs::read(e.path())) { if b.len() < 4 << 20 { icons.insert(n.to_string(), json!(b64(&b))); } }
    }
    v["icones_perso"] = Value::Object(icons);
    v["format"] = json!("fantome-reglages");
    v["version"] = json!(env!("CARGO_PKG_VERSION"));
    Some(v)
}

/// Écrit un document de réglages dans un dossier d'appli. `false` si ce n'est pas un fichier de Fantôme.
pub fn import(v: &Value, dir: &Path) -> bool {
    if !v.is_object() || (v.get("widgets").is_none() && v.get("format").is_none()) { return false; }
    let mut cfg = v.clone();
    let icons = cfg.as_object_mut().and_then(|o| { o.remove("format"); o.remove("version"); o.remove("icones_perso") });
    let _ = std::fs::create_dir_all(dir);
    if std::fs::write(dir.join("fantome.json"), serde_json::to_vec_pretty(&cfg).unwrap_or_default()).is_err() { return false; }
    let _ = std::fs::remove_dir_all(icons_dir(dir));
    if let Some(Value::Object(m)) = icons {
        let _ = std::fs::create_dir_all(icons_dir(dir));
        for (name, data) in m {
            // Rien d'autre qu'un nom de fichier simple.
            if name.contains(['/', '\\', ':']) || name.starts_with('.') { continue; }
            if let Some(b) = data.as_str().and_then(unb64) { let _ = std::fs::write(icons_dir(dir).join(name), b); }
        }
    }
    true
}

/// Lit un fichier JSON, même enregistré par un éditeur qui ajoute la marque UTF-8 au début.
pub fn read_json(p: &Path) -> Option<Value> {
    let b = std::fs::read(p).ok()?;
    serde_json::from_slice(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&b)).ok()
}
pub fn write_json(p: &Path, v: &Value) -> bool { std::fs::write(p, serde_json::to_vec_pretty(v).unwrap_or_default()).is_ok() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn base64_aller_retour() {
        for n in 0..300usize { let d: Vec<u8> = (0..n).map(|i| (i * 37 % 256) as u8).collect(); assert_eq!(unb64(&b64(&d)).unwrap(), d); }
        assert_eq!(b64(b"Man"), "TWFu");
    }
    #[test]
    fn export_puis_import() {
        let base = std::env::temp_dir().join(format!("fantome-essai-{}", std::process::id()));
        let (a, b) = (base.join("a"), base.join("b"));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(icons_dir(&a)).unwrap();
        std::fs::write(a.join("fantome.json"), r##"{"widgets":[{"id":"cpu","actif":true,"gauche":false}],"accent":"#ff7d9c"}"##).unwrap();
        std::fs::write(icons_dir(&a).join("jeu.png"), [1u8, 2, 3, 250]).unwrap();
        let v = export(&a).unwrap();
        assert!(import(&v, &b));
        let back = read_json(&b.join("fantome.json")).unwrap();
        assert_eq!(back["accent"], "#ff7d9c");
        assert!(back.get("icones_perso").is_none());
        assert_eq!(std::fs::read(icons_dir(&b).join("jeu.png")).unwrap(), [1u8, 2, 3, 250]);
        // Un nom piégé ne sort pas du dossier.
        let mut evil = v.clone();
        evil["icones_perso"] = json!({ "..\\\\x.png": "AAAA", "ok.png": "AAAA" });
        assert!(import(&evil, &b));
        assert!(!b.join("x.png").exists() && icons_dir(&b).join("ok.png").exists());
        assert!(!import(&json!({"bonjour": 1}), &b));
        let _ = std::fs::remove_dir_all(&base);
    }
}
