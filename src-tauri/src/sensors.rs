//! Live sensors: CPU, GPU, memory, disk and network, read without any extra drivers.
//!
//! Sources: Windows performance counters (the same ones Task Manager uses),
//! nvidia-smi for NVIDIA cards (ships with the driver), and sysinfo for memory and
//! network. Read only: nothing here changes any setting.

use crate::procs::live;
use serde::Serialize;
use std::sync::{Mutex, OnceLock};

#[derive(Serialize, Clone, Default, Debug, PartialEq)]
pub struct Gpu {
    pub name: String,
    pub load: Option<f64>,
    pub temp: Option<f64>,
    pub fan: Option<f64>,
    pub power: Option<f64>,
    pub power_limit: Option<f64>,
    pub clock: Option<f64>,
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
    /// The driver says the card is slowing itself down because it's too hot.
    pub thermal_throttle: Option<bool>,
}

#[derive(Serialize, Default, Debug)]
pub struct Sensors {
    pub cpu_load: Option<f64>,
    /// Real clock speed right now (MHz), including boost
    pub cpu_clock: Option<f64>,
    pub cpu_base: Option<f64>,
    pub mem_used: u64,
    pub mem_total: u64,
    pub gpus: Vec<Gpu>,
    /// bytes per second
    pub disk_read: Option<f64>,
    pub disk_write: Option<f64>,
    /// percent of time the drives were busy
    pub disk_active: Option<f64>,
    pub net_down: f64,
    pub net_up: f64,
    /// Motherboard (ACPI) thermal zone, °C. Not the exact CPU temperature.
    pub board_temp: Option<f64>,
    /// "% Performance Limit": 100 normally, lower when power or heat limits hold the CPU back.
    pub cpu_perf_limit: Option<f64>,
    /// Lowest "% Passive Limit" of the thermal zones: below 100 means cooling by slowing down.
    pub cpu_thermal_limit: Option<f64>,
}

/* ---------- nvidia-smi ---------- */

const NV_FIELDS: &str = "name,utilization.gpu,temperature.gpu,fan.speed,power.draw,power.limit,clocks.gr,memory.used,memory.total";

/// One line per GPU: values in NV_FIELDS order. "[N/A]" and friends become None.
pub fn parse_nvsmi(text: &str) -> Vec<Gpu> {
    text.lines()
        .filter(|l| l.contains(','))
        .map(|l| {
            let f: Vec<&str> = l.split(',').map(|x| x.trim()).collect();
            let n = |i: usize| f.get(i).and_then(|x| x.parse::<f64>().ok());
            let mib = |i: usize| n(i).map(|v| (v * 1024.0 * 1024.0) as u64);
            Gpu {
                name: f[0].to_string(),
                load: n(1),
                temp: n(2),
                fan: n(3),
                power: n(4),
                power_limit: n(5),
                clock: n(6),
                vram_used: mib(7),
                vram_total: mib(8),
                thermal_throttle: None,
            }
        })
        .collect()
}

/// "Active"/"Not Active" per GPU line, for the thermal slowdown reasons.
pub fn parse_throttle(text: &str) -> Vec<bool> {
    text.lines()
        .filter(|l| l.contains(','))
        .map(|l| l.split(',').any(|f| f.trim().eq_ignore_ascii_case("active")))
        .collect()
}

/// Asked separately (and every few seconds only), so a driver that doesn't know these
/// fields can't break the main GPU readings.
fn nvidia_throttle(exe: &str) -> Vec<bool> {
    static LAST: Mutex<Option<(std::time::Instant, Vec<bool>)>> = Mutex::new(None);
    let mut l = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t, v)) = l.as_ref() {
        if t.elapsed().as_secs() < 3 {
            return v.clone();
        }
    }
    let out = crate::util::run_out(
        exe,
        &["--query-gpu=clocks_throttle_reasons.hw_thermal_slowdown,clocks_throttle_reasons.sw_thermal_slowdown", "--format=csv,noheader"],
    );
    let v = parse_throttle(&out);
    *l = Some((std::time::Instant::now(), v.clone()));
    v
}

/// nvidia-smi, from System32 when it's there (it ships with the NVIDIA driver).
pub fn nvsmi_exe() -> String {
    #[cfg(windows)]
    {
        let sys = format!(r"{}\System32\nvidia-smi.exe", crate::util::windows_dir());
        if std::path::Path::new(&sys).exists() {
            return sys;
        }
        // Older drivers keep it here. Never a bare name (see util::sys_exe).
        let pf = crate::util::env("ProgramFiles");
        return format!(r"{}\NVIDIA Corporation\NVSMI\nvidia-smi.exe", if pf.is_empty() { r"C:\Program Files" } else { &pf });
    }
    #[allow(unreachable_code)]
    "nvidia-smi".to_string()
}

fn nvidia() -> Vec<Gpu> {
    static MISSING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if MISSING.load(std::sync::atomic::Ordering::Relaxed) {
        return vec![];
    }
    let exe = nvsmi_exe();
    let q = format!("--query-gpu={NV_FIELDS}");
    let out = crate::util::run_out(&exe, &[&q, "--format=csv,noheader,nounits"]);
    let mut g = parse_nvsmi(&out);
    if g.is_empty() {
        MISSING.store(true, std::sync::atomic::Ordering::Relaxed); // no NVIDIA card: stop asking
    }
    let thr = nvidia_throttle(&exe);
    if thr.len() == g.len() {
        for (gpu, t) in g.iter_mut().zip(thr) {
            gpu.thermal_throttle = Some(t);
        }
    }
    g
}

/* ---------- Windows performance counters ---------- */

/// GPU engine counters are per process: "pid_12_luid_0x0_0xD1F2_phys_0_eng_0_engtype_3D".
/// Add them up per graphics card and return the busiest card.
pub fn gpu_load_from(items: &[(String, f64)]) -> Option<f64> {
    if items.is_empty() {
        return None;
    }
    let mut per: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    for (name, v) in items {
        let key = name.find("luid_").map(|i| name[i..].split("_phys").next().unwrap_or("").to_string()).unwrap_or_default();
        *per.entry(key).or_default() += v;
    }
    per.values().cloned().fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b)))).map(|v| v.min(100.0))
}

#[cfg(windows)]
mod pdh {
    use windows_sys::Win32::System::Performance::*;

    pub struct Query {
        q: isize,
        pub util: isize,
        pub perf: isize,
        pub gpu: isize,
        pub vram: isize,
        pub dread: isize,
        pub dwrite: isize,
        pub idle: isize,
        pub thermal: isize,
        pub limit: isize,
        pub passive: isize,
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    impl Query {
        pub fn open() -> Option<Query> {
            let mut q = 0isize;
            if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut q) } != 0 {
                return None;
            }
            let add = |path: &str| {
                let mut c = 0isize;
                let w = wide(path);
                if unsafe { PdhAddEnglishCounterW(q, w.as_ptr(), 0, &mut c) } == 0 { c } else { 0 }
            };
            let me = Query {
                util: add(r"\Processor Information(_Total)\% Processor Utility"),
                perf: add(r"\Processor Information(_Total)\% Processor Performance"),
                gpu: add(r"\GPU Engine(*engtype_3D)\Utilization Percentage"),
                vram: add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
                dread: add(r"\PhysicalDisk(_Total)\Disk Read Bytes/sec"),
                dwrite: add(r"\PhysicalDisk(_Total)\Disk Write Bytes/sec"),
                idle: add(r"\PhysicalDisk(_Total)\% Idle Time"),
                thermal: add(r"\Thermal Zone Information(*)\Temperature"),
                limit: add(r"\Processor Information(_Total)\% Performance Limit"),
                passive: add(r"\Thermal Zone Information(*)\% Passive Limit"),
                q,
            };
            unsafe { PdhCollectQueryData(q) };
            Some(me)
        }

        pub fn collect(&self) {
            unsafe { PdhCollectQueryData(self.q) };
        }

        pub fn value(&self, c: isize) -> Option<f64> {
            if c == 0 {
                return None;
            }
            let mut v: PDH_FMT_COUNTERVALUE = unsafe { std::mem::zeroed() };
            // 0x8000 = PDH_FMT_NOCAP100: Processor Performance goes past 100 when boosting
            let ok = unsafe { PdhGetFormattedCounterValue(c, PDH_FMT_DOUBLE | 0x8000, std::ptr::null_mut(), &mut v) };
            if ok != 0 || v.CStatus != 0 {
                return None;
            }
            Some(unsafe { v.Anonymous.doubleValue })
        }

        pub fn array(&self, c: isize) -> Vec<(String, f64)> {
            if c == 0 {
                return vec![];
            }
            let (mut size, mut count) = (0u32, 0u32);
            let r = unsafe { PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE | 0x8000, &mut size, &mut count, std::ptr::null_mut()) };
            if r != PDH_MORE_DATA || size == 0 {
                return vec![];
            }
            // u64 storage keeps the buffer aligned for the f64 values inside it
            let mut buf = vec![0u64; (size as usize).div_ceil(8)];
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if unsafe { PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE | 0x8000, &mut size, &mut count, items) } != 0 {
                return vec![];
            }
            let mut out = Vec::with_capacity(count as usize);
            for i in 0..count as usize {
                let it = unsafe { &*items.add(i) };
                if it.FmtValue.CStatus != 0 {
                    continue;
                }
                let mut len = 0;
                while unsafe { *it.szName.add(len) } != 0 {
                    len += 1;
                }
                let name = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(it.szName, len) });
                out.push((name, unsafe { it.FmtValue.Anonymous.doubleValue }));
            }
            out
        }
    }
}

#[cfg(windows)]
fn base_mhz() -> Option<f64> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    let k = winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", KEY_READ)
        .ok()?;
    k.get_value::<u32, _>("~MHz").ok().map(|v| v as f64)
}

struct State {
    #[cfg(windows)]
    pdh: Option<pdh::Query>,
    net: Option<sysinfo::Networks>,
    last: std::time::Instant,
}

fn state() -> &'static Mutex<Option<State>> {
    static S: OnceLock<Mutex<Option<State>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

fn read() -> Sensors {
    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        *guard = Some(State {
            #[cfg(windows)]
            pdh: pdh::Query::open(),
            net: sysinfo::Networks::new_with_refreshed_list().ok(),
            last: std::time::Instant::now(),
        });
        std::thread::sleep(std::time::Duration::from_millis(500)); // rates need two samples
    }
    let st = guard.as_mut().unwrap();
    let secs = st.last.elapsed().as_secs_f64().max(0.1);
    st.last = std::time::Instant::now();
    let mut s = Sensors::default();

    if let Some(net) = st.net.as_mut() {
        net.refresh(true);
        // Busiest adapter, so virtual adapters that mirror the real one don't double count.
        for (name, d) in net.iter() {
            if name.to_string_lossy().to_lowercase().contains("loopback") {
                continue;
            }
            s.net_down = s.net_down.max(d.received() as f64 / secs);
            s.net_up = s.net_up.max(d.transmitted() as f64 / secs);
        }
    }
    {
        let mut l = live().lock().unwrap_or_else(|e| e.into_inner());
        if l.is_none() {
            crate::procs::refresh(&mut l);
        }
        if let Some(l) = l.as_mut() {
            l.sys.refresh_memory();
            s.mem_used = l.sys.used_memory();
            s.mem_total = l.sys.total_memory();
            if !cfg!(windows) {
                l.sys.refresh_cpu_usage();
                s.cpu_load = Some(l.sys.global_cpu_usage() as f64);
            }
        }
    }

    s.gpus = nvidia();

    #[cfg(windows)]
    if let Some(q) = st.pdh.as_ref() {
        q.collect();
        s.cpu_load = q.value(q.util).map(|v| v.clamp(0.0, 100.0));
        s.cpu_base = base_mhz();
        if let (Some(p), Some(b)) = (q.value(q.perf), s.cpu_base) {
            s.cpu_clock = Some((p / 100.0 * b).round());
        }
        s.disk_read = q.value(q.dread);
        s.disk_write = q.value(q.dwrite);
        s.disk_active = q.value(q.idle).map(|i| (100.0 - i).clamp(0.0, 100.0));
        // Thermal zones report Kelvin. Skip zones that read nothing useful.
        s.board_temp = q.array(q.thermal).into_iter().map(|(_, k)| k - 273.15).filter(|c| *c > 5.0 && *c < 125.0).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))));
        s.cpu_perf_limit = q.value(q.limit).filter(|v| *v > 0.0);
        s.cpu_thermal_limit = q.array(q.passive).into_iter().map(|(_, v)| v).filter(|v| *v > 0.0).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.min(b))));
        let load = gpu_load_from(&q.array(q.gpu));
        let vram = q.array(q.vram).into_iter().map(|(_, v)| v as u64).max();
        if s.gpus.is_empty() {
            if load.is_some() || vram.is_some() {
                s.gpus.push(Gpu { name: "Graphics".into(), load, vram_used: vram, ..Default::default() });
            }
        } else if s.gpus.len() == 1 && s.gpus[0].load.is_none() {
            s.gpus[0].load = load;
        }
    }
    s
}

#[tauri::command]
pub async fn sensors() -> Result<Sensors, String> {
    tauri::async_runtime::spawn_blocking(read).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nvidia_smi() {
        let g = parse_nvsmi("NVIDIA GeForce RTX 4070 SUPER, 37, 52, 30, 74.31, 220.00, 2610, 3120, 12282\n");
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].name, "NVIDIA GeForce RTX 4070 SUPER");
        assert_eq!(g[0].load, Some(37.0));
        assert_eq!(g[0].temp, Some(52.0));
        assert_eq!(g[0].vram_total, Some(12282 * 1024 * 1024));
        let laptop = parse_nvsmi("NVIDIA GeForce RTX 3060 Laptop GPU, 3, 45, [N/A], [N/A], [N/A], 210, 512, 6144\r\n");
        assert_eq!(laptop[0].fan, None);
        assert_eq!(laptop[0].power, None);
        assert_eq!(laptop[0].clock, Some(210.0));
        assert!(parse_nvsmi("NVIDIA-SMI has failed because it couldn't communicate with the NVIDIA driver.").is_empty());
    }

    #[test]
    fn reads_throttle_reasons() {
        assert_eq!(parse_throttle("Not Active, Not Active\nActive, Not Active\r\n"), vec![false, true]);
        assert!(parse_throttle("Field \"clocks_throttle_reasons.hw_thermal_slowdown\" is not a valid field to query.").is_empty());
    }

    #[test]
    fn adds_gpu_engines_per_card() {
        let items = vec![
            ("pid_1_luid_0x00000000_0x0000D1F2_phys_0_eng_0_engtype_3D".to_string(), 30.0),
            ("pid_2_luid_0x00000000_0x0000D1F2_phys_0_eng_0_engtype_3D".to_string(), 25.0),
            ("pid_3_luid_0x00000000_0x0000AAAA_phys_0_eng_0_engtype_3D".to_string(), 10.0),
        ];
        assert_eq!(gpu_load_from(&items), Some(55.0));
        assert_eq!(gpu_load_from(&[]), None);
        assert_eq!(gpu_load_from(&[("luid_x_phys".into(), 140.0)]), Some(100.0));
    }

    #[test]
    fn reads_live() {
        let s = read();
        assert!(s.mem_total > 0);
        assert!(s.cpu_load.is_some());
    }
}
