//! Musique en cours (celle que Windows connaît : Spotify, Chrome…), pochette, volume et visualiseur.
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::state::*;
use windows::core::{Interface, GUID};
use windows::Media::Control::*;
use windows::Media::MediaPlaybackAutoRepeatMode;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;

pub enum Cmd { Toggle, Next, Prev, Shuffle, Repeat, Seek(f64), Volume(i32), Level(f32), Open, Look }

fn app_name(id: &str) -> String {
    let s = id.rsplit(['!', '\\']).next().unwrap_or(id);
    let s = s.strip_suffix(".exe").unwrap_or(s);
    match s.to_lowercase().as_str() {
        "msedge" => "Edge".into(),
        "spotifyab.spotifymusic_zpdnekdrzrea0" => "Spotify".into(),
        "308046b0af4a39cb" => "Firefox".into(),
        _ => { let mut c = s.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }
    }
}

const SIDE: u32 = 168;

fn cover(props: &GlobalSystemMediaTransportControlsSessionMediaProperties) -> Option<Cover> {
    unsafe {
        let st = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
        let st: IStream = CreateStreamOverRandomAccessStream(&st).ok()?;
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let frame = f.CreateDecoderFromStream(&st, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        let n = w.min(h);
        if n == 0 { return None; }
        let clip = f.CreateBitmapClipper().ok()?;
        clip.Initialize(&frame, &WICRect { X: ((w - n) / 2) as i32, Y: ((h - n) / 2) as i32, Width: n as i32, Height: n as i32 }).ok()?;
        let sc = f.CreateBitmapScaler().ok()?;
        sc.Initialize(&clip, SIDE, SIDE, WICBitmapInterpolationModeFant).ok()?;
        let c = f.CreateFormatConverter().ok()?;
        c.Initialize(&sc, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut px = vec![0u8; (SIDE * SIDE * 4) as usize];
        c.CopyPixels(std::ptr::null(), SIDE * 4, &mut px).ok()?;
        let color = vivid(&px);
        Some(Cover { size: SIDE, thumb: (56, shrink(&px, SIDE, 56)), blur: (8, shrink(&px, SIDE, 8)), px, color })
    }
}

/// Réduction par moyenne (nette à petite taille, floue une fois ré-étirée).
fn shrink(px: &[u8], from: u32, to: u32) -> Vec<u8> {
    let k = from / to;
    let mut out = Vec::with_capacity((to * to * 4) as usize);
    for y in 0..to { for x in 0..to { for c in 0..4 {
        let sum: u32 = (0..k * k).map(|i| px[(((y * k + i / k) * from + x * k + i % k) * 4 + c) as usize] as u32).sum();
        out.push((sum / (k * k)) as u8);
    } } }
    out
}

/// Couleur la plus présente parmi les couleurs franches, éclaircie pour rester visible sur du noir.
fn vivid(px: &[u8]) -> Option<[f32; 4]> {
    let mut bins = [(0f32, [0f32; 3]); 24];
    for p in px.chunks_exact(4).step_by(7) {
        let (b, g, r) = (p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0);
        let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
        let sat = if hi > 0.0 { (hi - lo) / hi } else { 0.0 };
        if sat < 0.3 || hi < 0.2 { continue; }
        let d = hi - lo;
        let hue = if hi == r { ((g - b) / d).rem_euclid(6.0) } else if hi == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
        let k = sat * hi;
        let e = &mut bins[(hue * 4.0) as usize % 24];
        e.0 += k;
        for (s, v) in e.1.iter_mut().zip([r, g, b]) { *s += v * k; }
    }
    let best = bins.iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    if best.0 < 40.0 { return None; }
    let c = best.1.map(|v| v / best.0);
    let top = c.iter().cloned().fold(0.0, f32::max).max(0.01);
    let c = c.map(|v| (v / top * 0.82 + 0.18).min(1.0));
    Some([c[0], c[1], c[2], 1.0])
}

/// Volume du lecteur. `set` reçoit la valeur actuelle et rend la nouvelle. `pc` : à défaut, agit sur le volume du PC ;
/// réservé à la molette, car une glissière lâchée à 100 % mettrait tout le PC à fond.
fn volume(id: &str, pc: bool, set: impl Fn(f32) -> Option<f32>) -> Option<f32> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = e.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        // Firefox s'annonce sous un code : son nom lisible compte aussi.
        let low = format!("{id} {}", app_name(id)).to_lowercase();
        let list = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None).ok()?.GetSessionEnumerator().ok()?;
        let mut out: Option<f32> = None;
        for i in 0..list.GetCount().ok()? {
            let Ok(c) = list.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
            let Some(path) = c.GetProcessId().ok().and_then(crate::apps::path_of) else { continue };
            let stem = path.rsplit('\\').next().unwrap_or("").to_lowercase().trim_end_matches(".exe").to_string();
            if stem.len() < 3 || !low.contains(&stem) { continue; }
            let Ok(v) = c.cast::<ISimpleAudioVolume>() else { continue };
            let now = match out { Some(x) => x, None => v.GetMasterVolume().unwrap_or(1.0) };
            let want = if out.is_some() { out } else { set(now) };
            if let Some(n) = want { let _ = v.SetMasterVolume(n.clamp(0.0, 1.0), std::ptr::null::<GUID>()); }
            out = Some(want.unwrap_or(now).clamp(0.0, 1.0));
        }
        if out.is_some() || !pc { return out; }
        let v = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()?;
        let now = v.GetMasterVolumeLevelScalar().ok()?;
        let Some(n) = set(now).map(|n| n.clamp(0.0, 1.0)) else { return Some(now) };
        v.SetMasterVolumeLevelScalar(n, std::ptr::null::<GUID>()).ok()?;
        Some(n)
    }
}

type Session = GlobalSystemMediaTransportControlsSession;
fn is_playing(x: &Session) -> bool { x.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|s| s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing) }
fn is_spotify(x: &Session) -> bool { x.SourceAppUserModelId().is_ok_and(|i| i.to_string().to_lowercase().contains("spotify")) }

/// Spotify qui joue, sinon ce qui joue, sinon Spotify en pause, sinon le dernier lecteur utilisé.
fn choose(m: &GlobalSystemMediaTransportControlsSessionManager) -> Option<Session> {
    let list: Vec<Session> = m.GetSessions().map(|v| v.into_iter().collect()).unwrap_or_default();
    let current = m.GetCurrentSession().ok();
    list.iter().find(|x| is_spotify(x) && is_playing(x)).or_else(|| current.as_ref().filter(|x| is_playing(x))).or_else(|| list.iter().find(|x| is_playing(x)))
        .or_else(|| list.iter().find(|x| is_spotify(x))).cloned().or(current)
}

pub fn start(s: S, rx: Receiver<Cmd>) {
    let v = s.clone();
    std::thread::spawn(move || visualizer(v));
    std::thread::spawn(move || {
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        let mut mgr = None;
        let mut last = (String::new(), String::new(), String::new());
        let (mut jump, stamp) = (None::<(f64, i64, Instant)>, std::cell::Cell::new(0i64));
        let mut queue = std::collections::VecDeque::new();
        let mut cover_tries = 0;
        let mut id = String::new();
        let mut idle: Option<windows::Win32::Foundation::HWND> = None;
        let mut looked: Option<Instant> = None;
        let mut heard: Option<Instant> = None;
        loop {
            if mgr.is_none() { mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().and_then(|o| o.join()).ok(); }
            let ses = mgr.as_ref().and_then(choose);
            let calm = s.is_quiet() && !s.open.load(Ordering::Relaxed);
            let next = match queue.pop_front() { Some(c) => Ok(c), None => rx.recv_timeout(Duration::from_millis(if calm { 2000 } else { 700 })) };
            match next {
                Ok(Cmd::Volume(mut d)) => {
                    while let Ok(c) = rx.try_recv() { if let Cmd::Volume(x) = c { d += x } else { queue.push_back(c); break } }
                    if let Some(v) = volume(&id, true, |v| Some(v + d as f32 / 100.0)) { let mut x = s.lock(); x.level = Some(v); x.volume = Some(((v * 100.0).round() as u32, Instant::now())); }
                    s.post(WM_DATA);
                    continue;
                }
                Ok(Cmd::Level(mut v)) => {
                    while let Ok(c) = rx.try_recv() { if let Cmd::Level(x) = c { v = x } else { queue.push_back(c); break } }
                    let _ = volume(&id, false, |_| Some(v));
                    continue;
                }
                Ok(Cmd::Open) => { crate::apps::bring(if idle.is_some() { "spotify" } else { &id }); continue; }
                Ok(Cmd::Look) => {}
                Ok(c) => {
                    if let (None, Some(h)) = (&ses, idle) {
                        // Spotify n'a encore rien joué : Windows ne le connaît pas, on lui envoie la touche Lecture.
                        use windows::Win32::{Foundation::{LPARAM, WPARAM}, UI::WindowsAndMessaging::{PostMessageW, WM_APPCOMMAND}};
                        let key = match c { Cmd::Next => 11, Cmd::Prev => 12, _ => 14 };
                        unsafe { let _ = PostMessageW(Some(h), WM_APPCOMMAND, WPARAM(h.0 as usize), LPARAM(key << 16)); }
                        std::thread::sleep(Duration::from_millis(500));
                    }
                    if let Some(x) = &ses {
                        let info = x.GetPlaybackInfo().ok();
                        let was = matches!(c, Cmd::Toggle).then(|| is_playing(x));
                        let r = match c {
                            Cmd::Toggle => x.TryTogglePlayPauseAsync(), Cmd::Next => x.TrySkipNextAsync(), Cmd::Prev => x.TrySkipPreviousAsync(),
                            Cmd::Seek(t) => { jump = Some((t, stamp.get(), Instant::now())); x.TryChangePlaybackPositionAsync((t * 1e7) as i64) }
                            Cmd::Shuffle => x.TryChangeShuffleActiveAsync(!info.and_then(|i| i.IsShuffleActive().ok()).and_then(|v| v.Value().ok()).unwrap_or(false)),
                            // Désactivé, puis toute la liste, puis un seul titre.
                            _ => x.TryChangeAutoRepeatModeAsync(MediaPlaybackAutoRepeatMode(match info.and_then(|i| i.AutoRepeatMode().ok()).and_then(|v| v.Value().ok()).map(|v| v.0) { Some(0) => 2, Some(2) => 1, _ => 0 })),
                        };
                        let _ = r.and_then(|o| o.join());
                        std::thread::sleep(Duration::from_millis(150));
                        // Certains lecteurs tardent à annoncer la pause : sans cette attente, le bouton clignoterait.
                        for _ in 0..8 { if was != Some(is_playing(x)) { break; } std::thread::sleep(Duration::from_millis(100)); }
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(_) => {}
            }
            let read = || -> windows::core::Result<(Media, GlobalSystemMediaTransportControlsSessionMediaProperties, String)> {
                let x = ses.as_ref().ok_or_else(windows::core::Error::empty)?;
                let p = x.TryGetMediaPropertiesAsync()?.join()?;
                let id = x.SourceAppUserModelId()?.to_string();
                let info = x.GetPlaybackInfo()?;
                let playing = info.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
                let can = info.Controls()?;
                let shuffle = can.IsShuffleEnabled().unwrap_or(false).then(|| info.IsShuffleActive().and_then(|v| v.Value()).unwrap_or(false));
                let repeat = can.IsRepeatEnabled().unwrap_or(false).then(|| info.AutoRepeatMode().and_then(|v| v.Value()).map(|v| v.0).unwrap_or(0));
                let seek = can.IsPlaybackPositionEnabled().unwrap_or(false);
                let (mut pos, mut len) = (0.0, 0.0);
                if let Ok(t) = x.GetTimelineProperties() {
                    let sec = |d: windows::Foundation::TimeSpan| d.Duration as f64 / 1e7;
                    len = t.EndTime().map(sec).unwrap_or(0.0);
                    pos = t.Position().map(sec).unwrap_or(0.0);
                    stamp.set(t.LastUpdatedTime().map(|d| d.UniversalTime).unwrap_or(0));
                    if playing {
                        // La position date de sa dernière mise à jour : on ajoute le temps écoulé depuis.
                        let ft = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
                        let now = ((ft.dwHighDateTime as i64) << 32 | ft.dwLowDateTime as i64) as f64 / 1e7;
                        let at = t.LastUpdatedTime().map(|d| d.UniversalTime as f64 / 1e7).unwrap_or(now);
                        if at > 1e9 { pos += (now - at).clamp(0.0, len.max(0.0)); }
                    }
                }
                Ok((Media { title: p.Title()?.to_string(), artist: p.Artist()?.to_string(), app: app_name(&id), playing, pos: pos.min(len.max(0.0)), len, at: Instant::now(), idle: false, shuffle, repeat, seek }, p, id))
            };
            match read() {
                Ok((mut m, p, i)) if !m.title.is_empty() && (m.playing || i.to_lowercase().contains("spotify") || heard.is_some_and(|h| h.elapsed() < Duration::from_secs(300))) => {
                    // Une vidéo en pause depuis plus de 5 minutes ne compte plus comme de la musique.
                    if m.playing { heard = Some(Instant::now()); }
                    (id, idle, looked) = (i, None, None);
                    let key = (m.title.clone(), m.artist.clone(), id.clone());
                    // Les lecteurs annoncent leur nouvelle position en retard : d'ici là, on garde celle qu'on a demandée.
                    if jump.is_some_and(|j| j.1 != stamp.get() || key != last || j.2.elapsed() > Duration::from_secs(8)) { jump = None; }
                    if let Some(j) = jump { m.pos = (j.0 + if m.playing { j.2.elapsed().as_secs_f64() } else { 0.0 }).min(m.len); }
                    if key != last { last = key; cover_tries = 4; s.lock().cover = None; }
                    if cover_tries > 0 {
                        // Certaines applis publient la pochette un peu après le titre.
                        cover_tries -= 1;
                        if let Some(c) = cover(&p) { s.lock().cover = Some(Arc::new(c)); cover_tries = 0; }
                    }
                    s.lock().media = Some(m);
                }
                _ => {
                    if looked.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) { idle = crate::apps::spotify(); looked = Some(Instant::now()); }
                    let mut d = s.lock();
                    d.cover = None;
                    d.media = idle.map(|_| Media { title: "Spotify".into(), artist: "Prêt à jouer".into(), app: "Spotify".into(), playing: false, idle: true, pos: 0.0, len: 0.0, at: Instant::now(), shuffle: None, repeat: None, seek: false });
                    last = Default::default();
                    id.clear();
                }
            }
            if s.want_level.load(Ordering::Relaxed) {
                let v = volume(if idle.is_some() { "spotify" } else { &id }, false, |_| None);
                s.lock().level = v;
            }
            s.post(WM_DATA);
        }
    });
}

// ------------------------------------------------------------------ visualiseur

const N: usize = 2048;

fn fft(re: &mut [f32; N], im: &mut [f32; N]) {
    let mut j = 0;
    for i in 1..N { let mut b = N >> 1; while j & b != 0 { j ^= b; b >>= 1; } j |= b; if i < j { re.swap(i, j); im.swap(i, j); } }
    let mut len = 2;
    while len <= N {
        let (s, c) = (-2.0 * std::f32::consts::PI / len as f32).sin_cos();
        for i in (0..N).step_by(len) {
            let (mut wr, mut wi) = (1.0f32, 0.0f32);
            for k in i..i + len / 2 {
                let q = k + len / 2;
                let (tr, ti) = (re[q] * wr - im[q] * wi, re[q] * wi + im[q] * wr);
                re[q] = re[k] - tr; im[q] = im[k] - ti; re[k] += tr; im[k] += ti;
                (wr, wi) = (wr * c - wi * s, wr * s + wi * c);
            }
        }
        len <<= 1;
    }
}

struct Ear { client: IAudioClient, cap: IAudioCaptureClient, ch: usize, rate: f32, float: bool, id: String }
impl Drop for Ear { fn drop(&mut self) { unsafe { let _ = self.client.Stop(); } } }

unsafe fn device_id(d: &IMMDevice) -> String { d.GetId().map(|p| { let s = p.to_string().unwrap_or_default(); CoTaskMemFree(Some(p.0 as _)); s }).unwrap_or_default() }

/// Écoute ce que le PC joue, pour en tirer des hauteurs de barres. Rien n'est gardé ni envoyé.
fn listen() -> windows::core::Result<Ear> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let dev = e.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let id = device_id(&dev);
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
        let f = client.GetMixFormat()?;
        let (ch, rate, bits) = ((*f).nChannels as usize, (*f).nSamplesPerSec as f32, (*f).wBitsPerSample);
        let r = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 2_000_000, 0, f, None);
        CoTaskMemFree(Some(f as _));
        r?;
        let cap = client.GetService()?;
        client.Start()?;
        Ok(Ear { client, cap, ch: ch.max(1), rate, float: bits == 32, id })
    }
}

fn visualizer(s: S) {
    unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
    let mut ear: Option<Ear> = None;
    let mut ring = vec![0f32; N];
    let mut level = vec![0f32; BANDS];
    let mut check = Instant::now();
    let window: Vec<f32> = (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / N as f32).cos()).collect();
    loop {
        let on = s.want_viz.load(Ordering::Relaxed) && !s.is_quiet() && s.lock().media.as_ref().is_some_and(|m| m.playing);
        if !on {
            ear = None;
            if level.iter().all(|v| *v < 0.01) { std::thread::sleep(Duration::from_millis(250)); continue; }
            ring.fill(0.0);
        } else if ear.is_none() {
            ear = listen().ok();
            if ear.is_none() { std::thread::sleep(Duration::from_secs(1)); }
            check = Instant::now();
        }
        let mut broken = false;
        if let Some(e) = &ear {
            unsafe {
                loop {
                    let Ok(n) = e.cap.GetNextPacketSize() else { broken = true; break };
                    if n == 0 { break; }
                    let (mut p, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                    if e.cap.GetBuffer(&mut p, &mut frames, &mut flags, None, None).is_err() { broken = true; break; }
                    let frames = frames as usize;
                    let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || !e.float;
                    for i in 0..frames {
                        ring.push(if silent { 0.0 } else { (0..e.ch).map(|c| *(p as *const f32).add(i * e.ch + c)).sum::<f32>() / e.ch as f32 });
                    }
                    let _ = e.cap.ReleaseBuffer(frames as u32);
                }
                // Casque branché ou débranché : on suit la nouvelle sortie.
                if check.elapsed() > Duration::from_secs(4) {
                    check = Instant::now();
                    let cur = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL).and_then(|x| x.GetDefaultAudioEndpoint(eRender, eMultimedia)).map(|d| device_id(&d));
                    if cur.is_ok_and(|c| c != e.id) { broken = true; }
                }
            }
            let cut = ring.len().saturating_sub(N);
            ring.drain(..cut);
            let (mut re, mut im) = ([0f32; N], [0f32; N]);
            for i in 0..N { re[i] = ring[i] * window[i]; }
            fft(&mut re, &mut im);
            let hz = e.rate / N as f32;
            let edge = |b: usize| 45.0 * (13000.0f32 / 45.0).powf(b as f32 / BANDS as f32) / hz;
            for (b, l) in level.iter_mut().enumerate() {
                let (a, z) = (edge(b), edge(b + 1));
                let peak = (a.floor() as usize..=(z.floor() as usize).max(a.floor() as usize)).map(|k| { let k = k.clamp(1, N / 2 - 1); (re[k] * re[k] + im[k] * im[k]).sqrt() }).fold(0.0, f32::max) * 4.0 / N as f32;
                // Les aigus portent moins d'énergie : léger rattrapage pour une forme équilibrée.
                let db = 20.0 * (peak + 1e-7).log10() + b as f32 * 0.28;
                let v = ((db + 58.0) / 46.0).clamp(0.0, 1.0);
                *l = if v > *l { *l + (v - *l) * 0.65 } else { *l * 0.86 + v * 0.14 };
            }
        } else {
            for l in &mut level { *l *= 0.8; }
        }
        if broken { ear = None; }
        s.lock().bands.clone_from(&level);
        s.post(WM_VIZ);
        std::thread::sleep(Duration::from_millis(30));
    }
}
