//! Dessin logiciel (Direct2D sans carte graphique) : pas de mémoire vidéo prise aux jeux.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use windows::core::{w, Interface, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};
use windows_numerics::{Matrix3x2, Vector2};

/// Le même dessin dans la police d'icônes de Windows 11, quand il existe.
fn fluent(g: char) -> Option<char> {
    const MAP: [(u32, u32); 42] = [
        (0xe3d0, 0xe768), (0xe39e, 0xe769), (0xe5a4, 0xe892), (0xe5a6, 0xe893), (0xe422, 0xe8b1), (0xe3f6, 0xe8ee), (0xe3f8, 0xe8ed), (0xe44a, 0xe767), (0xe45c, 0xe74f),
        (0xe340, 0xe8d6), (0xe4ea, 0xe701), (0xe4f2, 0xf384), (0xe03e, 0xe896), (0xe08e, 0xe898), (0xe26e, 0xe7fc), (0xe272, 0xe713), (0xe182, 0xe73e), (0xe13c, 0xe70e),
        (0xe9c4, 0xeea0), (0xe610, 0xeea1), (0xe466, 0xe81e), (0xe628, 0xec4a), (0xe000, 0xe9d9), (0xe1da, 0xf158), (0xe612, 0xf211), (0xe5c6, 0xe9ca), (0xe32e, 0xe7f4),
        (0xe624, 0xecad), (0xe2de, 0xe945), (0xe288, 0xe774), (0xe0f2, 0xe704), (0xe098, 0xe8cb), (0xe28c, 0xe909), (0xe46a, 0xe734), (0xe472, 0xe706), (0xe330, 0xe708),
        (0xe1aa, 0xe753), (0xe6c8, 0xe790), (0xe316, 0xe819), (0xe4f6, 0xe8bb), (0xe3da, 0xe7e8), (0xe464, 0xe8a9),
    ];
    MAP.iter().find(|m| m.0 == g as u32).and_then(|m| char::from_u32(m.1))
}
/// Police d'un texte : écriture, icônes en ligne, icônes pleines, icônes de Windows.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Face { Text, Line, Fill, Fluent }

pub type Rgba = [f32; 4];
pub const TEXT: Rgba = [0.965, 0.965, 0.969, 1.0];
pub const DIM: Rgba = [1.0, 1.0, 1.0, 0.7];
pub const fn white(a: f32) -> Rgba { [1.0, 1.0, 1.0, a] }

pub fn hex(s: &str) -> Rgba {
    let v = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0xffffff);
    [((v >> 16) & 255) as f32 / 255.0, ((v >> 8) & 255) as f32 / 255.0, (v & 255) as f32 / 255.0, 1.0]
}

/// Image 32 bits en mémoire, alpha prémultiplié.
pub struct Dib { pub dc: HDC, bmp: HBITMAP, old: HGDIOBJ, pub bits: *mut u32, pub w: i32, pub h: i32 }

impl Dib {
    pub fn new(w: i32, h: i32) -> Result<Self> {
        unsafe {
            let (w, h) = (w.max(1), h.max(1));
            let mut bi = BITMAPINFO::default();
            bi.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bmp.into());
            Ok(Self { dc, bmp, old, bits: bits as *mut u32, w, h })
        }
    }
    pub fn pixels(&mut self) -> &mut [u32] { unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize) } }

    pub fn present(&self, hwnd: HWND, x: i32, y: i32) {
        unsafe {
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let _ = UpdateLayeredWindow(hwnd, None, Some(&POINT { x, y }), Some(&SIZE { cx: self.w, cy: self.h }), Some(self.dc), Some(&POINT::default()), Default::default(), Some(&blend), ULW_ALPHA);
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) { unsafe { SelectObject(self.dc, self.old); let _ = DeleteObject(self.bmp.into()); let _ = DeleteDC(self.dc); } }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align { Left, Center, Right }

pub struct Painter {
    pub rt: ID2D1DCRenderTarget,
    dw: IDWriteFactory5,
    fonts: IDWriteFontCollection1,
    tnum: IDWriteTypography,
    formats: RefCell<HashMap<(u32, u32, Face), IDWriteTextFormat>>,
    _loader: IDWriteInMemoryFontFileLoader,
    families: [HSTRING; 4],
    /// Famille d'icônes en cours (rang dans `config::PACKS`) et couleur du second ton.
    pub pack: Cell<u8>,
    pub second: Cell<Option<Rgba>>,
    round: ID2D1StrokeStyle,
}

impl Painter {
    pub fn new() -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let rt = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0, dpiY: 96.0, usage: D2D1_RENDER_TARGET_USAGE_NONE, minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            })?;
            let round = d2d.CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, dashCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 1.0, dashStyle: D2D1_DASH_STYLE_SOLID, dashOffset: 0.0 }, None)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let dw: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let loader = dw.CreateInMemoryFontFileLoader()?;
            dw.RegisterFontFileLoader(&loader)?;
            let set: IDWriteFontSetBuilder1 = dw.CreateFontSetBuilder()?;
            let files: [&[u8]; 5] = [
                include_bytes!("../assets/Geist-Regular.woff2"), include_bytes!("../assets/Geist-Medium.woff2"),
                include_bytes!("../assets/Geist-SemiBold.woff2"), include_bytes!("../assets/Phosphor.woff2"),
                include_bytes!("../assets/Phosphor-Fill.woff2"),
            ];
            for f in files {
                let s = dw.UnpackFontFile(DWRITE_CONTAINER_TYPE_WOFF2, f.as_ptr() as _, f.len() as u32)?;
                let n = s.GetFileSize()?;
                let (mut p, mut ctx) = (std::ptr::null_mut(), std::ptr::null_mut());
                s.ReadFileFragment(&mut p, 0, n, &mut ctx)?;
                let file = loader.CreateInMemoryFontFileReference(&dw, p as _, n as u32, None)?;
                s.ReleaseFileFragment(ctx);
                set.AddFontFile(&file)?;
            }
            let fonts = dw.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?;
            let mut names = [HSTRING::from("Segoe UI"), HSTRING::from("Segoe Fluent Icons"), HSTRING::from("Segoe Fluent Icons"), HSTRING::from("Segoe Fluent Icons")];
            for i in 0..fonts.GetFontFamilyCount() {
                let n = IDWriteFontCollection::GetFontFamily(&fonts, i)?.GetFamilyNames()?;
                let mut b = [0u16; 64];
                n.GetString(0, &mut b)?;
                let n = HSTRING::from_wide(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]);
                let t = n.to_string();
                names[if t.starts_with("Geist") { 0 } else if t.contains("Fill") { 2 } else { 1 }] = n;
            }
            let tnum = dw.CreateTypography()?;
            tnum.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
            Ok(Self { rt, dw, fonts, tnum, formats: Default::default(), _loader: loader, families: names, pack: Cell::new(0), second: Cell::new(None), round })
        }
    }

    fn format(&self, size: f32, weight: u32, face: Face) -> Result<IDWriteTextFormat> {
        let key = ((size * 10.0) as u32, weight, face);
        if let Some(f) = self.formats.borrow().get(&key) { return Ok(f.clone()); }
        unsafe {
            let fam = &self.families[face as usize];
            // Les icônes de Windows viennent du système, pas de nos fichiers.
            let from: Option<IDWriteFontCollection> = if face == Face::Fluent { None } else { self.fonts.cast().ok() };
            let f = self.dw.CreateTextFormat(PCWSTR(fam.as_ptr()), from.as_ref(), DWRITE_FONT_WEIGHT(weight as i32), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("fr-FR"))?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let dots = self.dw.CreateEllipsisTrimmingSign(&f)?;
            f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &dots)?;
            self.formats.borrow_mut().insert(key, f.clone());
            Ok(f)
        }
    }

    fn layout(&self, t: &str, size: f32, weight: u32, face: Face, w: f32, h: f32) -> Result<IDWriteTextLayout> {
        unsafe {
            let u: Vec<u16> = t.encode_utf16().collect();
            let l = self.dw.CreateTextLayout(&u, &self.format(size, weight, face)?, w.max(0.0), h)?;
            if face == Face::Text { l.SetTypography(&self.tnum, DWRITE_TEXT_RANGE { startPosition: 0, length: u.len() as u32 })?; }
            Ok(l)
        }
    }

    pub fn measure(&self, t: &str, size: f32, weight: u32) -> f32 {
        let Ok(l) = self.layout(t, size, weight, Face::Text, 4000.0, 40.0) else { return 0.0 };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { let _ = l.GetMetrics(&mut m); }
        m.widthIncludingTrailingWhitespace.ceil()
    }

    pub fn begin(&self, dib: &Dib, scale: f32) -> Result<()> {
        unsafe {
            self.rt.BindDC(dib.dc, &RECT { left: 0, top: 0, right: dib.w, bottom: dib.h })?;
            self.rt.SetDpi(96.0 * scale, 96.0 * scale);
            self.rt.BeginDraw();
            self.rt.Clear(Some(&D2D1_COLOR_F::default()));
        }
        Ok(())
    }
    pub fn end(&self) { unsafe { let _ = self.rt.EndDraw(None, None); } }

    fn brush(&self, c: Rgba) -> Option<ID2D1SolidColorBrush> {
        unsafe { self.rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a: c[3] }, None).ok() }
    }

    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba) {
        if w <= 0.0 { return; }
        if let Some(b) = self.brush(c) { unsafe { self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, radiusX: r, radiusY: r }, &b) } }
    }
    pub fn outline(&self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, c: Rgba) {
        if let Some(b) = self.brush(c) { unsafe { self.rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, radiusX: r, radiusY: r }, &b, width, None) } }
    }

    fn gradient(&self, stops: &[(f32, Rgba)], from: (f32, f32), to: (f32, f32)) -> Option<ID2D1LinearGradientBrush> {
        let s: Vec<D2D1_GRADIENT_STOP> = stops.iter().map(|(p, c)| D2D1_GRADIENT_STOP { position: *p, color: D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a: c[3] } }).collect();
        unsafe {
            let rt: ID2D1RenderTarget = self.rt.cast().ok()?;
            let col = rt.CreateGradientStopCollection(&s, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
            rt.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: from.0, Y: from.1 }, endPoint: Vector2 { X: to.0, Y: to.1 } }, None, &col).ok()
        }
    }

    /// Agrandit ce qui suit autour de (cx, cy), avec un décalage.
    pub fn zoom(&self, cx: f32, cy: f32, k: f32, dx: f32, dy: f32) { unsafe { self.rt.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: cx - k * cx + dx, M32: cy - k * cy + dy }) } }
    /// Décale un dessin dans le repère courant.
    pub fn zoom_in(&self, dx: f32, dy: f32, f: impl FnOnce()) {
        let mut m = Matrix3x2::default();
        unsafe {
            self.rt.GetTransform(&mut m);
            self.rt.SetTransform(&Matrix3x2 { M31: m.M31 + dx * m.M11, M32: m.M32 + dy * m.M22, ..m });
            f();
            self.rt.SetTransform(&m);
        }
    }
    pub fn unzoom(&self) { self.zoom(0.0, 0.0, 1.0, 0.0, 0.0) }

    pub fn fade(&self, x: f32, y: f32, w: f32, h: f32, r: f32, top: Rgba, bottom: Rgba) {
        if let Some(b) = self.gradient(&[(0.0, top), (1.0, bottom)], (0.0, y), (0.0, y + h)) { unsafe { self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, radiusX: r, radiusY: r }, &b) } }
    }

    fn path(&self, start: Vector2, fill: bool, f: impl FnOnce(&ID2D1GeometrySink)) -> Option<ID2D1PathGeometry> {
        unsafe {
            let g = self.rt.GetFactory().ok()?.CreatePathGeometry().ok()?;
            let k = g.Open().ok()?;
            k.BeginFigure(start, if fill { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW });
            f(&k);
            k.EndFigure(if fill { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
            k.Close().ok()?;
            Some(g)
        }
    }

    /// Jauge ronde, remplie de 0 à 1 depuis le haut.
    pub fn ring(&self, cx: f32, cy: f32, r: f32, width: f32, v: f32, c: Rgba, back: Rgba) {
        self.outline(cx - r, cy - r, r * 2.0, r * 2.0, r, width, back);
        let v = v.clamp(0.0, 0.9999);
        if v < 0.01 { return; }
        let a = v * std::f32::consts::TAU;
        let end = Vector2 { X: cx + r * a.sin(), Y: cy - r * a.cos() };
        let g = self.path(Vector2 { X: cx, Y: cy - r }, false, |k| unsafe {
            k.AddArc(&D2D1_ARC_SEGMENT { point: end, size: D2D_SIZE_F { width: r, height: r }, rotationAngle: 0.0, sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE, arcSize: if v > 0.5 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL } });
        });
        if let (Some(g), Some(b)) = (g, self.brush(c)) { unsafe { self.rt.DrawGeometry(&g, &b, width, &self.round) } }
    }

    /// Courbe des dernières mesures (0 à 1), la plus récente à droite, avec un voile dessous.
    pub fn graph(&self, x: f32, y: f32, w: f32, h: f32, v: &[f32], c: Rgba) {
        if v.len() < 2 { return; }
        let step = w / (v.len() - 1) as f32;
        
        let pt = |i: usize| Vector2 { X: x + step * i as f32, Y: y + h - 1.0 - v[i].clamp(0.0, 1.0) * (h - 2.0) };
        let curve = |k: &ID2D1GeometrySink| for i in 1..v.len() {
            let (a, b) = (pt(i - 1), pt(i));
            let m = (a.X + b.X) / 2.0;
            unsafe { k.AddBezier(&D2D1_BEZIER_SEGMENT { point1: Vector2 { X: m, Y: a.Y }, point2: Vector2 { X: m, Y: b.Y }, point3: b }); }
        };
        let area = self.path(Vector2 { X: x, Y: y + h }, true, |k| unsafe { k.AddLine(pt(0)); curve(k); k.AddLine(Vector2 { X: x + w, Y: y + h }); });
        if let (Some(g), Some(b)) = (area, self.gradient(&[(0.0, [c[0], c[1], c[2], 0.32]), (1.0, [c[0], c[1], c[2], 0.0])], (0.0, y), (0.0, y + h))) { unsafe { self.rt.FillGeometry(&g, &b, None) } }
        if let (Some(g), Some(b)) = (self.path(pt(0), false, curve), self.brush(c)) { unsafe { self.rt.DrawGeometry(&g, &b, 1.5, &self.round) } }
    }

    /// Plaque de verre des panneaux : lumière en haut, reflet sur le bord.
    pub fn glass(&self, w: f32, h: f32, r: f32) {
        self.rect(0.0, 0.0, w, h, r, [0.07, 0.07, 0.08, 0.22]);
        unsafe {
            let full = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h }, radiusX: r, radiusY: r };
            if let Some(b) = self.gradient(&[(0.0, white(0.10)), (0.46, white(0.02)), (1.0, white(0.05))], (0.0, 0.0), (0.0, h)) { self.rt.FillRoundedRectangle(&full, &b); }
            let rim = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: 0.5, top: 0.5, right: w - 0.5, bottom: h - 0.5 }, radiusX: r, radiusY: r };
            if let Some(b) = self.gradient(&[(0.0, white(0.6)), (0.32, white(0.12)), (0.66, white(0.08)), (1.0, white(0.36))], (0.0, 0.0), (w * 0.4, h)) { self.rt.DrawRoundedRectangle(&rim, &b, 1.0, None); }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn put(&self, t: &str, x: f32, y: f32, w: f32, h: f32, size: f32, weight: u32, c: Rgba, a: Align, face: Face, shadow: bool) {
        let Ok(l) = self.layout(t, size, weight, face, w, h) else { return };
        unsafe {
            let _ = l.SetTextAlignment(match a { Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING, Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER, Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING });
            if shadow {
                // Ombre portée : garde le texte lisible sur un fond clair.
                if let Some(b) = self.brush([0.0, 0.0, 0.0, 0.2 * c[3]]) {
                    for (dx, dy) in [(0.0, 1.0), (-1.0, 1.0), (1.0, 1.0), (0.0, 2.0), (0.0, 0.0)] { self.rt.DrawTextLayout(Vector2 { X: x + dx, Y: y + dy }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_NONE); }
                }
            }
            if let Some(b) = self.brush(c) { self.rt.DrawTextLayout(Vector2 { X: x, Y: y }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_NONE); }
        }
    }
    /// Une icône dans la famille choisie. Un dessin absent chez Windows garde sa version en ligne.
    #[allow(clippy::too_many_arguments)]
    fn glyph(&self, g: char, x: f32, y: f32, w: f32, h: f32, size: f32, c: Rgba, shadow: bool) {
        let one = |g: char, f: Face, c: Rgba, shadow: bool| self.put(&g.to_string(), x, y, w, h, size, 400, c, Align::Center, f, shadow);
        match (self.pack.get(), fluent(g)) {
            (1, _) => one(g, Face::Fill, c, shadow),
            (2, _) => {
                let s = self.second.get().unwrap_or(c);
                one(g, Face::Line, c, shadow);
                one(g, Face::Fill, [s[0], s[1], s[2], 0.42 * c[3]], false);
            }
            (3, Some(f)) => { let k = size * 0.94; self.put(&f.to_string(), x, y, w, h, k, 400, c, Align::Center, Face::Fluent, shadow) }
            _ => one(g, Face::Line, c, shadow),
        }
    }
    /// Texte et icônes posés sur le fond d'écran (avec ombre).
    #[allow(clippy::too_many_arguments)]
    pub fn bar_text(&self, t: &str, x: f32, y: f32, w: f32, h: f32, size: f32, weight: u32, c: Rgba, a: Align) { self.put(t, x, y, w, h, size, weight, c, a, Face::Text, true) }
    pub fn bar_icon(&self, g: char, x: f32, w: f32, size: f32, c: Rgba) { self.glyph(g, x, 0.0, w, 48.0, size, c, true) }
    /// Texte dans un panneau.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&self, t: &str, x: f32, y: f32, w: f32, h: f32, size: f32, weight: u32, c: Rgba, a: Align) { self.put(t, x, y, w, h, size, weight, c, a, Face::Text, false) }
    #[allow(clippy::too_many_arguments)]
    pub fn icon(&self, g: char, x: f32, y: f32, w: f32, h: f32, size: f32, c: Rgba) { self.glyph(g, x, y, w, h, size, c, false) }

    /// `px` : image carrée BGRA prémultipliée, étirée sur w × h.
    #[allow(clippy::too_many_arguments)]
    pub fn image(&self, px: &[u8], n: u32, x: f32, y: f32, w: f32, h: f32, r: f32, opacity: f32) { self.picture(px, n, n, x, y, w, h, r, opacity) }
    /// Pareil, pour une image de pw × ph.
    #[allow(clippy::too_many_arguments)]
    pub fn picture(&self, px: &[u8], pw: u32, ph: u32, x: f32, y: f32, w: f32, h: f32, r: f32, opacity: f32) {
        let n = pw;
        unsafe {
            let p = D2D1_BITMAP_PROPERTIES { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0 };
            let Ok(rt) = self.rt.cast::<ID2D1RenderTarget>() else { return };
            let Ok(bmp) = rt.CreateBitmap(D2D_SIZE_U { width: pw, height: ph }, Some(px.as_ptr() as _), pw * 4, &p) else { return };
            let bp = D2D1_BITMAP_BRUSH_PROPERTIES { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR };
            let m = D2D1_BRUSH_PROPERTIES { opacity, transform: Matrix3x2 { M11: w / n as f32, M12: 0.0, M21: 0.0, M22: h / ph as f32, M31: x, M32: y } };
            if let Ok(b) = rt.CreateBitmapBrush(&bmp, Some(&bp), Some(&m)) {
                rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, radiusX: r, radiusY: r }, &b);
            }
        }
    }
}

/// Couleur vive d'après sa teinte (0 à 1).
pub fn from_hue(h: f32) -> String {
    let f = |n: f32| { let k = (n + h * 6.0).rem_euclid(6.0); 1.0 - 0.52 * k.min(4.0 - k).clamp(0.0, 1.0) };
    let b = |v: f32| (v * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(f(5.0)), b(f(3.0)), b(f(1.0)))
}
/// Teinte d'une couleur (0 à 1) ; 0 pour un gris.
pub fn hue(c: Rgba) -> f32 {
    let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let d = hi - lo;
    if d < 0.01 { return 0.0; }
    (if hi == c[0] { ((c[1] - c[2]) / d).rem_euclid(6.0) } else if hi == c[1] { (c[2] - c[0]) / d + 2.0 } else { (c[0] - c[1]) / d + 4.0 }) / 6.0
}
