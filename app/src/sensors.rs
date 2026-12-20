//! Mémoire, carte graphique, réseau, météo. Tout est lu sans droits administrateur.
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::config::City;
use crate::state::*;
use serde_json::Value;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::{FILETIME, LUID};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::System::SystemInformation::{GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::CloseHandle;
use windows::core::GUID;

const ONE: u32 = u32::from_ne_bytes([1, 1, 1, 1]); // 1.1.1.1, serveur public visé par le ping

pub fn start(s: S) {
    let a = s.clone();
    std::thread::spawn(move || measures(a));
    let b = s.clone();
    std::thread::spawn(move || pings(b));
    std::thread::spawn(move || weather(s));
}

// ------------------------------------------------------------------ carte graphique

struct Card { luid: LUID, handle: u32, name: String, total: u64, nodes: u32, segments: u32, last: Vec<i64>, at: Instant }

impl Card {
    /// La carte avec le plus de mémoire dédiée.
    fn find() -> Option<Self> {
        unsafe {
            let f: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            let mut best = None;
            let mut i = 0;
            while let Ok(a) = f.EnumAdapters1(i) {
                i += 1;
                let Ok(d) = a.GetDesc1() else { continue };
                if d.Flags & 2 != 0 { continue; } // rendu logiciel
                if best.as_ref().is_none_or(|b: &windows::Win32::Graphics::Dxgi::DXGI_ADAPTER_DESC1| d.DedicatedVideoMemory > b.DedicatedVideoMemory) { best = Some(d); }
            }
            let d = best?;
            let name = String::from_utf16_lossy(&d.Description).trim_end_matches('\0').replace("NVIDIA GeForce ", "").replace("AMD ", "").replace(" Laptop GPU", "");
            let mut o = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: d.AdapterLuid, hAdapter: 0 };
            if D3DKMTOpenAdapterFromLuid(&mut o).is_err() { return None; }
            let mut q = D3DKMT_QUERYSTATISTICS { Type: D3DKMT_QUERYSTATISTICS_ADAPTER, AdapterLuid: d.AdapterLuid, ..Default::default() };
            if D3DKMTQueryStatistics(&raw mut q).is_err() { return None; }
            let (nodes, segments) = { let r = q.QueryResult; (r.AdapterInformation.NodeCount, r.AdapterInformation.NbSegments) };
            Some(Self { luid: d.AdapterLuid, handle: o.hAdapter, name, total: d.DedicatedVideoMemory as u64, nodes, segments, last: vec![], at: Instant::now() })
        }
    }

    /// None quand la carte ne répond plus (pilote mis à jour ou relancé).
    fn read(&mut self) -> Option<Gpu> {
        unsafe {
            let mut times = vec![];
            let mut alive = false;
            for n in 0..self.nodes {
                let mut q = D3DKMT_QUERYSTATISTICS { Type: D3DKMT_QUERYSTATISTICS_NODE, AdapterLuid: self.luid, ..Default::default() };
                q.Anonymous.QueryNode = D3DKMT_QUERYSTATISTICS_QUERY_NODE { NodeId: n };
                let ok = D3DKMTQueryStatistics(&raw mut q).is_ok();
                let r = q.QueryResult;
                alive |= ok;
                times.push(if ok { r.NodeInformation.GlobalInformation.RunningTime } else { 0 });
            }
            if !alive { let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.handle }); return None; }
            let span = (self.at.elapsed().as_nanos() as f64 / 100.0).max(1.0);
            self.at = Instant::now();
            // Comme le Gestionnaire des tâches : le moteur le plus occupé donne la charge.
            let load = times.iter().zip(&self.last).map(|(a, b)| (a - b) as f64 / span * 100.0).fold(0.0, f64::max).clamp(0.0, 100.0);
            self.last = times;
            let mut used = 0;
            for n in 0..self.segments {
                let mut q = D3DKMT_QUERYSTATISTICS { Type: D3DKMT_QUERYSTATISTICS_SEGMENT, AdapterLuid: self.luid, ..Default::default() };
                q.Anonymous.QuerySegment = D3DKMT_QUERYSTATISTICS_QUERY_SEGMENT { SegmentId: n };
                if D3DKMTQueryStatistics(&raw mut q).is_ok() {
                    let r = q.QueryResult;
                    let g = r.SegmentInformation;
                    if g.Aperture == 0 { used += g.BytesResident; }
                }
            }
            let mut p = D3DKMT_ADAPTER_PERFDATA::default();
            let mut i = D3DKMT_QUERYADAPTERINFO { hAdapter: self.handle, Type: KMTQAITYPE_ADAPTERPERFDATA, pPrivateDriverData: &mut p as *mut _ as _, PrivateDriverDataSize: std::mem::size_of_val(&p) as u32 };
            let t = if D3DKMTQueryAdapterInfo(&mut i).is_ok() { p.Temperature / 10 } else { 0 };
            Some(Gpu { name: self.name.clone(), load: load.round() as u32, temp: (t > 0 && t < 130).then_some(t), used, total: self.total })
        }
    }
}

/// Temps processeur (libre, total) depuis le démarrage.
fn cpu_times() -> Option<(u64, u64)> {
    let (mut i, mut k, mut u) = Default::default();
    unsafe { GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)).ok()?; }
    let n = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    Some((n(i), n(k) + n(u)))
}

fn traffic() -> Option<(u64, u64, String, u32)> {
    unsafe {
        let mut i = 0;
        if GetBestInterface(ONE, &mut i) != 0 { return None; }
        let mut r = MIB_IF_ROW2 { InterfaceIndex: i, ..Default::default() };
        if GetIfEntry2(&mut r).is_err() { return None; }
        let kind = match r.Type { 6 => "Ethernet", 71 => "Wi-Fi", _ => "Connexion" };
        Some((r.InOctets, r.OutOctets, kind.into(), i))
    }
}

fn battery() -> Option<Battery> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).ok()?; }
    // 128 : pas de batterie ; 255 : état inconnu.
    if s.BatteryFlag & 128 != 0 || s.BatteryFlag == 255 || s.BatteryLifePercent > 100 { return None; }
    Some(Battery { percent: s.BatteryLifePercent as u32, charging: s.BatteryFlag & 8 != 0, plugged: s.ACLineStatus == 1, left: (s.BatteryLifeTime != u32::MAX).then_some(s.BatteryLifeTime), saver: s.SystemStatusFlag == 1 })
}

/// Disques fixes et amovibles, avec leur place libre.
fn disks() -> Vec<Disk> {
    let mut buf = [0u16; 512];
    let n = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())]).split('\0').filter(|r| !r.is_empty()).filter_map(|root| {
        let h = HSTRING::from(root);
        // 2 : amovible, 3 : fixe. Les lecteurs réseau et optiques peuvent répondre lentement : on les laisse.
        if !matches!(unsafe { GetDriveTypeW(&h) }, 2 | 3) { return None; }
        let (mut free, mut total) = (0u64, 0u64);
        unsafe { GetDiskFreeSpaceExW(&h, Some(&mut free), Some(&mut total), None).ok()?; }
        let mut name = [0u16; 64];
        unsafe { let _ = GetVolumeInformationW(&h, Some(&mut name), None, None, None, None); }
        let label = String::from_utf16_lossy(&name).trim_end_matches('\0').to_string();
        Some(Disk { root: root.into(), label, free, total })
    }).collect()
}

/// Nom du processeur, tel que Windows l'affiche.
fn cpu_name() -> String {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let mut buf = [0u16; 128];
    let mut n = (buf.len() * 2) as u32;
    let ok = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, windows::core::w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"), windows::core::w!("ProcessorNameString"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut n)) }.is_ok();
    if !ok { return String::new(); }
    let s = String::from_utf16_lossy(&buf[..(n as usize / 2).saturating_sub(1).min(buf.len())]);
    // « 13th Gen Intel(R) Core(TM) i5-13420H » devient « Intel Core i5-13420H ».
    let s = s.replace("(R)", "").replace("(TM)", "").replace(" CPU", "");
    let s = s.split_whitespace().filter(|w| !w.ends_with("th") || !w.starts_with(|c: char| c.is_ascii_digit())).filter(|w| *w != "Gen" && *w != "Processor").collect::<Vec<_>>().join(" ");
    s.split(" @ ").next().unwrap_or("").trim().to_string()
}

fn processes() -> u32 {
    unsafe {
        let Ok(h) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return 0 };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut n = 0;
        let mut ok = Process32FirstW(h, &mut e).is_ok();
        while ok { n += 1; ok = Process32NextW(h, &mut e).is_ok(); }
        let _ = CloseHandle(h);
        n
    }
}

/// Volume du PC. `set` et `mute` le changent avant de le lire.
pub fn sound(set: Option<f32>, mute: Option<bool>) -> Option<Sound> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = e.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let v: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None).ok()?;
        if let Some(l) = set {
            let _ = v.SetMasterVolumeLevelScalar(l.clamp(0.0, 1.0), std::ptr::null::<GUID>());
            if l > 0.0 { let _ = v.SetMute(false, std::ptr::null::<GUID>()); }
        }
        if let Some(m) = mute { let _ = v.SetMute(m, std::ptr::null::<GUID>()); }
        let level = v.GetMasterVolumeLevelScalar().ok()?;
        let muted = v.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        let device = dev.OpenPropertyStore(STGM_READ).ok().and_then(|p| p.GetValue(&PKEY_Device_FriendlyName).ok()).map(|v| v.to_string()).unwrap_or_default();
        Some(Sound { level, muted, device })
    }
}

fn measures(s: S) {
    unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
    let name = cpu_name();
    s.lock().cpu_name = name;
    let cores = { let mut i = SYSTEM_INFO::default(); unsafe { GetSystemInfo(&mut i); } i.dwNumberOfProcessors };
    let mut slow: Option<Instant> = None;
    let mut card = Card::find();
    let mut card_at = Instant::now();
    let mut busy = cpu_times();
    let mut net: Option<(u64, u64, Instant, u32)> = None;
    let mut apps_at: Option<Instant> = None;
    loop {
        let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        unsafe { let _ = GlobalMemoryStatusEx(&mut m); }
        if card.is_none() && card_at.elapsed() > Duration::from_secs(30) { card = Card::find(); card_at = Instant::now(); }
        let gpu = card.as_mut().and_then(|c| c.read());
        if gpu.is_none() && card.is_some() { card = None; card_at = Instant::now(); }
        let now = cpu_times();
        let cpu = match (busy, now) { (Some(a), Some(b)) if b.1 > a.1 => Some((1.0 - b.0.saturating_sub(a.0) as f32 / (b.1 - a.1) as f32).clamp(0.0, 1.0)), _ => None };
        busy = now;
        let t = traffic();
        let (bat, snd) = (battery(), sound(None, None));
        // Disques et processus : moins souvent, ça ne bouge guère.
        let rare = slow.is_none_or(|a| a.elapsed() > Duration::from_secs(20)).then(|| { slow = Some(Instant::now()); (disks(), processes()) });
        let want = s.want_apps.load(Ordering::Relaxed);
        let apps = (want && apps_at.is_none_or(|a| a.elapsed() > Duration::from_secs(2))).then(|| { apps_at = Some(Instant::now()); crate::apps::list() });
        if !want { apps_at = None; }
        {
            let mut d = s.lock();
            d.ram = (m.ullTotalPhys - m.ullAvailPhys, m.ullTotalPhys);
            let used = d.ram.0 as f32 / d.ram.1.max(1) as f32;
            push(&mut d.hist.ram, used);
            if let Some(g) = &gpu { push(&mut d.hist.gpu, g.load as f32 / 100.0); }
            d.gpu = gpu;
            if let Some(c) = cpu { d.cpu = c; push(&mut d.hist.cpu, c); }
            d.cores = cores;
            d.battery = bat;
            d.sound = snd;
            if let Some((dk, n)) = rare { d.disks = dk; d.procs = n; }
            match t {
                Some((i, o, name, card)) => {
                    // Passage du Wi-Fi au câble : les compteurs repartent d'ailleurs, on saute une mesure.
                    if let Some((pi, po, at, _)) = net.filter(|n| n.3 == card) {
                        let sec = at.elapsed().as_secs_f64().max(0.1);
                        d.net.down = i.saturating_sub(pi) as f64 / sec;
                        d.net.up = o.saturating_sub(po) as f64 / sec;
                        d.net.got += i.saturating_sub(pi);
                        d.net.sent += o.saturating_sub(po);
                        let (a, b) = (d.net.down as f32, d.net.up as f32);
                        push(&mut d.hist.down, a);
                        push(&mut d.hist.up, b);
                    }
                    d.net.name = name;
                    net = Some((i, o, Instant::now(), card));
                }
                None => { d.net = Net { name: "Hors ligne".into(), ping: d.net.ping, got: d.net.got, sent: d.net.sent, ..Default::default() }; net = None; }
            }
            if let Some(a) = apps { d.apps = a; }
        }
        s.post(WM_DATA);
        // Petits pas pour qu'un panneau ouvert se remplisse vite.
        let end = Instant::now() + Duration::from_millis(if s.open.load(Ordering::Relaxed) { 1000 } else if s.is_quiet() { 5000 } else { 1500 });
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(100));
            if s.want_apps.load(Ordering::Relaxed) && apps_at.is_none() { break; }
            if s.open.load(Ordering::Relaxed) && end > Instant::now() + Duration::from_millis(1000) { break; }
        }
    }
}

fn pings(s: S) {
    unsafe {
        let Ok(h) = IcmpCreateFile() else { return };
        let mut lost = 0u32;
        loop {
            let mut buf = [0u8; 128];
            let data = *b"fantome.";
            let n = IcmpSendEcho(h, ONE, data.as_ptr() as _, data.len() as u16, None, buf.as_mut_ptr() as _, buf.len() as u32, 1500);
            let r = std::ptr::read_unaligned(buf.as_ptr() as *const ICMP_ECHO_REPLY);
            {
                let mut d = s.lock();
                let now = (n > 0 && r.Status == 0).then_some(r.RoundTripTime.max(1));
                lost = if now.is_some() { 0 } else { lost + 1 };
                push(&mut d.hist.ping, now.map(|v| v as f32).unwrap_or(0.0));
                // Un seul paquet perdu n'est pas une coupure.
                if lost != 1 { d.net.ping = now; }
            }
            std::thread::sleep(Duration::from_secs(if s.is_quiet() && !s.open.load(Ordering::Relaxed) { 15 } else { 3 }));
        }
    }
}

// ------------------------------------------------------------------ météo (open-meteo.com, sans compte)

fn get(host: &str, path: &str) -> Option<Value> {
    struct H(*mut std::ffi::c_void);
    impl Drop for H { fn drop(&mut self) { if !self.0.is_null() { unsafe { let _ = WinHttpCloseHandle(self.0); } } } }
    unsafe {
        let ses = H(WinHttpOpen(w!("Fantome/0.1"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if ses.0.is_null() { return None; }
        let _ = WinHttpSetTimeouts(ses.0, 6000, 6000, 6000, 8000);
        let con = H(WinHttpConnect(ses.0, &HSTRING::from(host), 443, 0));
        if con.0.is_null() { return None; }
        let req = H(WinHttpOpenRequest(con.0, w!("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE));
        if req.0.is_null() { return None; }
        WinHttpSendRequest(req.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).ok()?;
        let (mut body, mut chunk) = (vec![], [0u8; 8192]);
        loop {
            let mut n = 0;
            WinHttpReadData(req.0, chunk.as_mut_ptr() as _, chunk.len() as u32, &mut n).ok()?;
            if n == 0 || body.len() > 1 << 20 { break; }
            body.extend_from_slice(&chunk[..n as usize]);
        }
        serde_json::from_slice(&body).ok()
    }
}

fn sky(code: i64) -> &'static str {
    match code { 0 => "Dégagé", 1 => "Peu nuageux", 2 => "Nuageux", 3 => "Couvert", 45 | 48 => "Brouillard", 51..=57 => "Bruine", 61..=67 => "Pluie", 71..=77 | 85 | 86 => "Neige", 80..=82 => "Averses", 95..=99 => "Orage", _ => "" }
}

/// Jour de la semaine d'une date "2026-12-13".
fn weekday(d: &str) -> Option<&'static str> {
    let mut p = d.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, j) = (p.next()??, p.next()??, p.next()??);
    let y = if m < 3 { y - 1 } else { y };
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4].get((m - 1) as usize)?;
    ["Dimanche", "Lundi", "Mardi", "Mercredi", "Jeudi", "Vendredi", "Samedi"].get((y + y / 4 - y / 100 + y / 400 + t + j).rem_euclid(7) as usize).copied()
}

fn forecast(c: &City, fahrenheit: bool) -> Option<Weather> {
    let unit = if fahrenheit { "&temperature_unit=fahrenheit" } else { "" };
    let v = get("api.open-meteo.com", &format!("/v1/forecast?latitude={:.3}&longitude={:.3}&current=temperature_2m,apparent_temperature,weather_code,is_day,relative_humidity_2m,wind_speed_10m,wind_direction_10m,uv_index&hourly=temperature_2m,weather_code,is_day,wind_speed_10m&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=5{unit}", c.lat, c.lon))?;
    let deg = |x: &Value| x.as_f64().map(|t| t.round() as i32);
    let now = &v["current"];
    // L'heure du lieu vient de la réponse ("2026-12-13T21:15").
    let hour: usize = now["time"].as_str()?.get(11..13)?.parse().ok()?;
    let h = &v["hourly"];
    let at = |i: usize, name: String| Some(Hour { at: name, code: h["weather_code"][i].as_i64()?, day: h["is_day"][i].as_i64()? == 1, temp: deg(&h["temperature_2m"][i])?, wind: deg(&h["wind_speed_10m"][i]).unwrap_or(0) });
    let hours = (1..=6).filter_map(|k| { let i = hour + k * 2; at(i, format!("{} h", i % 24)) }).collect();
    let curve = (0..9).filter_map(|k| { let i = hour + k * 3; at(i, if k == 0 { "Maint.".into() } else { format!("{} h", i % 24) }) }).collect();
    let d = &v["daily"];
    let days = (0..5).filter_map(|i| Some(Day {
        name: if i == 0 { "Aujourd'hui" } else { weekday(d["time"][i].as_str()?)? },
        code: d["weather_code"][i].as_i64()?, lo: deg(&d["temperature_2m_min"][i])?, hi: deg(&d["temperature_2m_max"][i])?,
    })).collect();
    let code = now["weather_code"].as_i64().unwrap_or(-1);
    let temp = deg(&now["temperature_2m"])?;
    Some(Weather { city: c.name.clone(), temp, feels: deg(&now["apparent_temperature"]).unwrap_or(temp), code, day: now["is_day"].as_i64() != Some(0), label: sky(code), hours, days,
        humidity: deg(&now["relative_humidity_2m"]), wind: deg(&now["wind_speed_10m"]).zip(deg(&now["wind_direction_10m"])), uv: now["uv_index"].as_f64().map(|u| u as f32), curve })
}

fn encode(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }

fn weather(s: S) {
    let mut last: Option<(City, bool, Instant)> = None;
    let mut misses = 0;
    loop {
        let (city, ask, f) = { let mut d = s.lock(); (d.city.clone(), d.ask_city.take(), d.fahrenheit) };
        if let Some(q) = ask {
            let r = get("geocoding-api.open-meteo.com", &format!("/v1/search?name={}&count=1&language=fr", encode(q.trim())));
            let f = r.and_then(|v| { let x = &v["results"][0]; Some(City { name: x["name"].as_str()?.into(), lat: x["latitude"].as_f64()?, lon: x["longitude"].as_f64()? }) });
            s.lock().found_city = Some(f.ok_or(()));
            s.post(WM_DATA);
        }
        if let Some(c) = city {
            if last.as_ref().is_none_or(|(l, lf, at)| *l != c || *lf != f || Instant::now() > *at) {
                let w = forecast(&c, f);
                // Échec (pas encore de réseau au démarrage) : on réessaie vite, l'ancienne valeur reste affichée.
                misses = if w.is_some() { 0 } else { misses + 1 };
                let wait = match misses { 0 => 1200, 1..=3 => 3, _ => 20 };
                let changed = last.as_ref().is_some_and(|(l, lf, _)| *l != c || *lf != f);
                last = Some((c, f, Instant::now() + Duration::from_secs(wait)));
                let mut d = s.lock();
                d.weather_error = w.is_none();
                if w.is_some() || changed { d.weather = w; }
                drop(d);
                s.post(WM_DATA);
            }
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

