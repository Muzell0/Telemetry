//! Processes: what's running right now, grouped by app, with CPU, memory and disk use.
//!
//! Safety rules for this file:
//! - Ending a task is refused for anything Windows needs: programs inside the Windows
//!   folder, a fixed list of core processes, programs whose location can't be read
//!   (those are protected system processes), and Telemetry itself.
//! - Those checks live here, not just in the UI.

use crate::startup::file_info;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

pub struct Live {
    pub sys: System,
    pub last: Instant,
    /// exe path (lowercase) -> (company, description)
    pub info: HashMap<String, (String, String)>,
}

/// One shared System, so CPU use is measured between calls.
pub fn live() -> &'static Mutex<Option<Live>> {
    static L: OnceLock<Mutex<Option<Live>>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(None))
}

fn kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing().with_cpu().with_memory().with_disk_usage().with_exe(UpdateKind::OnlyIfNotSet)
}

/// Refresh processes, CPU and memory. Returns seconds since the last refresh.
pub fn refresh(l: &mut Option<Live>) -> f64 {
    if l.is_none() {
        let Ok(mut sys) = System::new() else { return 1.0 };
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind());
        sys.refresh_cpu_usage();
        std::thread::sleep(std::time::Duration::from_millis(400));
        *l = Some(Live { sys, last: Instant::now(), info: HashMap::new() });
        // fall through to a second refresh so CPU numbers mean something
        let live = l.as_mut().unwrap();
        live.last = Instant::now() - std::time::Duration::from_millis(400);
    }
    let live = l.as_mut().unwrap();
    live.sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind());
    live.sys.refresh_cpu_usage();
    live.sys.refresh_memory();
    let secs = live.last.elapsed().as_secs_f64().max(0.2);
    live.last = Instant::now();
    secs
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct AppUse {
    /// Process name without .exe, used as the id
    pub name: String,
    pub description: String,
    pub publisher: String,
    pub path: String,
    pub count: usize,
    /// Share of the whole CPU, 0 to 100
    pub cpu: f32,
    pub memory: u64,
    /// Bytes per second read plus written
    pub disk: u64,
    /// True when Telemetry will let you end it
    pub can_end: bool,
    /// Plain reason when it can't be ended
    pub why_not: String,
}

#[derive(Serialize)]
pub struct ProcList {
    pub apps: Vec<AppUse>,
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub count: usize,
}

/// Core Windows processes that must never be ended.
const CORE: &[&str] = &[
    "system", "idle", "system idle process", "registry", "memory compression", "secure system", "smss", "csrss",
    "wininit", "winlogon", "services", "lsass", "lsaiso", "svchost", "fontdrvhost", "dwm", "sihost", "ctfmon",
    "explorer", "msmpeng", "nissrv", "securityhealthservice", "securityhealthsystray", "mpdefendercoreservice",
    "audiodg", "conhost", "wudfhost", "spoolsv", "searchindexer", "msedgewebview2", "telemetry", "taskmgr",
    "startmenuexperiencehost", "shellexperiencehost", "textinputhost", "runtimebroker", "dllhost", "taskhostw",
];

fn base_name(name: &str) -> String {
    let n = name.trim().to_lowercase();
    n.strip_suffix(".exe").map(|s| s.to_string()).unwrap_or(n)
}

/// The process's exe path. sysinfo can't read it for many services (it needs more access
/// than an admin gets without debug rights), so ask Windows with the lighter query-only access.
fn exe_path(p: &sysinfo::Process) -> String {
    let from_sysinfo = p.exe().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    if !from_sysinfo.is_empty() {
        return from_sysinfo;
    }
    query_image(p.pid().as_u32()).unwrap_or_default()
}

#[cfg(windows)]
fn query_image(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        (ok && len > 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

#[cfg(not(windows))]
fn query_image(_pid: u32) -> Option<String> {
    None
}

/// Why a process can't be ended, or None when it's fine to end.
pub fn end_problem(name: &str, exe: &str, windir: &str) -> Option<&'static str> {
    let n = base_name(name);
    if CORE.contains(&n.as_str()) {
        return Some("Windows needs this to run.");
    }
    if exe.is_empty() {
        return Some("Windows protects this one.");
    }
    let e = exe.to_lowercase().replace('/', "\\");
    let w = windir.trim_end_matches('\\').to_lowercase();
    if !w.is_empty() && (e.starts_with(&format!("{w}\\")) || e == w) {
        return Some("It's part of Windows.");
    }
    None
}

fn windir() -> String {
    let w = crate::util::env("SystemRoot");
    if w.is_empty() { r"C:\Windows".into() } else { w }
}

fn snapshot() -> ProcList {
    let mut guard = live().lock().unwrap_or_else(|e| e.into_inner());
    let secs = refresh(&mut guard);
    let live = guard.as_mut().unwrap();
    let ncpu = live.sys.cpus().len().max(1) as f32;
    let me = std::process::id();
    let wd = windir();
    let mut map: HashMap<String, AppUse> = HashMap::new();
    let mut count = 0;
    for (pid, p) in live.sys.processes() {
        if pid.as_u32() == 0 {
            continue;
        }
        count += 1;
        let raw = p.name().to_string_lossy().to_string();
        let key = base_name(&raw);
        let exe = exe_path(p);
        let du = p.disk_usage();
        let disk = ((du.read_bytes + du.written_bytes) as f64 / secs) as u64;
        let e = map.entry(key.clone()).or_insert_with(|| AppUse {
            name: raw.strip_suffix(".exe").or(raw.strip_suffix(".EXE")).unwrap_or(&raw).to_string(),
            description: String::new(),
            publisher: String::new(),
            path: String::new(),
            count: 0,
            cpu: 0.0,
            memory: 0,
            disk: 0,
            can_end: true,
            why_not: String::new(),
        });
        e.count += 1;
        e.cpu += p.cpu_usage() / ncpu;
        e.memory += p.memory();
        e.disk += disk;
        if e.path.is_empty() && !exe.is_empty() {
            e.path = exe.clone();
        }
        let problem = if pid.as_u32() == me { Some("This is Telemetry.") } else { end_problem(&raw, &exe, &wd) };
        if let Some(why) = problem {
            e.can_end = false;
            e.why_not = why.into();
        }
    }
    // Look up publisher and description once per program.
    let missing: Vec<String> = map.values().map(|a| a.path.clone()).filter(|p| !p.is_empty() && !live.info.contains_key(&p.to_lowercase())).collect();
    if !missing.is_empty() {
        let found = file_info(&missing);
        for p in missing {
            let (_, c, d) = found.get(&p.to_lowercase()).cloned().unwrap_or_default();
            live.info.insert(p.to_lowercase(), (c, d));
        }
    }
    let mut apps: Vec<AppUse> = map
        .into_values()
        .map(|mut a| {
            if let Some((c, d)) = live.info.get(&a.path.to_lowercase()) {
                a.publisher = c.clone();
                a.description = d.clone();
            }
            a.cpu = (a.cpu * 10.0).round() / 10.0;
            a
        })
        .collect();
    apps.sort_by(|a, b| b.memory.cmp(&a.memory));
    ProcList {
        apps,
        cpu: (live.sys.global_cpu_usage() * 10.0).round() / 10.0,
        mem_used: live.sys.used_memory(),
        mem_total: live.sys.total_memory(),
        count,
    }
}

#[tauri::command]
pub async fn processes() -> Result<ProcList, String> {
    tauri::async_runtime::spawn_blocking(snapshot).await.map_err(|e| e.to_string())
}

/// End every process with this name, after the safety checks. Returns how many ended.
fn end(name: &str) -> Result<usize, String> {
    let key = base_name(name);
    if key.is_empty() {
        return Err("No app given".into());
    }
    let mut guard = live().lock().unwrap_or_else(|e| e.into_inner());
    refresh(&mut guard);
    let live = guard.as_mut().unwrap();
    let me = std::process::id();
    let wd = windir();
    let targets: Vec<&sysinfo::Process> = live
        .sys
        .processes()
        .iter()
        .filter(|(_, p)| base_name(&p.name().to_string_lossy()) == key)
        .map(|(_, p)| p)
        .collect();
    if targets.is_empty() {
        return Err("That app already closed.".into());
    }
    for p in &targets {
        if p.pid().as_u32() == me {
            return Err("That's Telemetry itself.".into());
        }
        let exe = exe_path(p);
        if let Some(why) = end_problem(&p.name().to_string_lossy(), &exe, &wd) {
            return Err(format!("Telemetry won't end this. {why}"));
        }
    }
    // sysinfo's kill() starts taskkill by bare name; run it by full path instead.
    Ok(targets
        .iter()
        .filter(|p| crate::util::run("taskkill.exe", &["/PID", &p.pid().as_u32().to_string(), "/F"]))
        .count())
}

#[tauri::command]
pub async fn process_end(name: String) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || end(&name)).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_windows() {
        let w = r"C:\Windows";
        assert!(end_problem("svchost.exe", r"C:\Windows\System32\svchost.exe", w).is_some());
        assert!(end_problem("csrss.exe", "", w).is_some());
        assert!(end_problem("explorer.exe", r"C:\Windows\explorer.exe", w).is_some());
        assert!(end_problem("random.exe", r"C:\WINDOWS\system32\random.exe", w).is_some());
        assert!(end_problem("thing.exe", "", w).is_some());
        assert!(end_problem("MsEdgeWebView2.exe", r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe", w).is_some());
        assert!(end_problem("chrome.exe", r"C:\Program Files\Google\Chrome\Application\chrome.exe", w).is_none());
        assert!(end_problem("Discord.exe", r"C:\Users\a\AppData\Local\Discord\app-1\Discord.exe", w).is_none());
        // a folder that only starts with the same letters is not the Windows folder
        assert!(end_problem("tool.exe", r"C:\WindowsApps2\tool.exe", w).is_none());
    }

    #[test]
    fn lists_processes() {
        let l = snapshot();
        assert!(l.count > 0 && !l.apps.is_empty());
        assert!(l.mem_total > 0);
    }
}
