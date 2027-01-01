//! Weekly junk check: a Windows scheduled task opens Telemetry with `--weekly-check` once a
//! week. It runs the same scan as the Clean page, saves the result, and if it found enough
//! junk it asks whether to open Telemetry. It never cleans by itself: cleaning only happens
//! on the Clean page after the user sees the preview.

use crate::util::{env, ps, psq, same_user, OTHER_USER};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

const TASK_PATH: &str = r"\Telemetry\";
const TASK_NAME: &str = "Weekly junk check";
pub const ARG: &str = "--weekly-check";
/// Started by the weekly check after the user said yes: open on the Clean page.
pub const OPEN_ARG: &str = "--open-clean";
/// Only ask to open Telemetry when at least this much was found.
const ASK_AT: u64 = 500 * 1024 * 1024;
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

static OPEN_CLEAN: AtomicBool = AtomicBool::new(false);

#[derive(Serialize, Deserialize, Clone)]
pub struct LastCheck {
    pub at: u64,
    pub bytes: u64,
    pub items: usize,
}

#[derive(Serialize)]
pub struct WeeklyStatus {
    pub on: bool,
    pub day: String,
    pub hour: u32,
    pub last: Option<LastCheck>,
    pub locked: bool,
    /// This copy can't turn the check on: it isn't the installed copy in Program Files.
    pub portable: bool,
    /// The task points at a copy outside Program Files (set up by 0.9 from a portable copy).
    pub unsafe_path: bool,
}

#[derive(Deserialize)]
pub struct WeeklyRequest {
    pub on: bool,
    pub day: String,
    pub hour: u32,
}

fn result_file() -> PathBuf {
    PathBuf::from(env("LOCALAPPDATA")).join("Telemetry").join("weekly.json")
}

fn read_last() -> Option<LastCheck> {
    serde_json::from_str(&std::fs::read_to_string(result_file()).ok()?).ok()
}

fn save_last(l: &LastCheck) {
    let f = result_file();
    if let Some(dir) = f.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(s) = serde_json::to_string(l) {
        let _ = std::fs::write(f, s);
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn gb(bytes: u64) -> String {
    let g = bytes as f64 / 1024f64.powi(3);
    if g >= 1.0 { format!("{g:.1} GB") } else { format!("{:.0} MB", bytes as f64 / 1024f64.powi(2)) }
}

fn exe() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default()
}

/// The task as it is now: (exe it runs, day, hour). None when there is no task.
fn read_task() -> Option<(String, String, u32)> {
    let out = ps(&format!(
        "$t = Get-ScheduledTask -TaskPath {} -TaskName {}; if ($t) {{ $tr = $t.Triggers[0]; \
         $d = [datetime]$tr.StartBoundary; \
         [pscustomobject]@{{ exe = $t.Actions[0].Execute; days = [int]$tr.DaysOfWeek; hour = $d.Hour }} | ConvertTo-Json -Compress }}",
        psq(TASK_PATH),
        psq(TASK_NAME)
    ));
    let v: serde_json::Value = serde_json::from_str(&out).ok()?;
    let mask = v["days"].as_u64().unwrap_or(1);
    let day = (0..7).find(|i| mask & (1 << i) != 0).map(|i| DAYS[i]).unwrap_or("Sunday");
    Some((v["exe"].as_str().unwrap_or("").to_string(), day.to_string(), v["hour"].as_u64().unwrap_or(19) as u32))
}

/// The task runs Telemetry as admin with no prompt, once a week. That is only safe for a
/// copy in Program Files, which only admins can change. A copy in Downloads could be
/// swapped by any program and would then run as admin.
fn in_program_files(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    ["ProgramFiles", "ProgramW6432"].iter().map(|k| env(k)).filter(|d| !d.is_empty()).any(|d| {
        let d = d.to_ascii_lowercase();
        p.starts_with(&format!("{}\\", d.trim_end_matches('\\')))
    })
}

fn register(day: &str, hour: u32) -> Result<(), String> {
    if !in_program_files(&exe()) {
        return Err("The weekly check needs the installed Telemetry. Install it with Telemetry-Setup.exe, then turn this on there.".into());
    }
    if !DAYS.contains(&day) || hour > 23 {
        return Err("Pick a day and a time.".into());
    }
    let at = format!("{:02}:00", hour);
    let out = ps(&format!(
        "$a = New-ScheduledTaskAction -Execute {exe} -Argument {arg}; \
         $tr = New-ScheduledTaskTrigger -Weekly -DaysOfWeek {day} -At {at}; \
         $p = New-ScheduledTaskPrincipal -UserId ([Security.Principal.WindowsIdentity]::GetCurrent().Name) -LogonType Interactive -RunLevel Highest; \
         $s = New-ScheduledTaskSettingsSet -StartWhenAvailable -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero); \
         Register-ScheduledTask -TaskPath {path} -TaskName {name} -Action $a -Trigger $tr -Principal $p -Settings $s -Description {desc} -Force | Out-Null; \
         if (Get-ScheduledTask -TaskPath {path} -TaskName {name}) {{ 'ok' }}",
        exe = psq(&exe()),
        arg = psq(ARG),
        day = day,
        at = psq(&at),
        path = psq(TASK_PATH),
        name = psq(TASK_NAME),
        desc = psq("Telemetry looks for junk once a week and asks before opening. It never deletes anything by itself."),
    ));
    if out.trim().ends_with("ok") { Ok(()) } else { Err("Windows didn't let Telemetry set up the weekly check.".into()) }
}

fn unregister() -> Result<(), String> {
    let out = ps(&format!(
        "Unregister-ScheduledTask -TaskPath {p} -TaskName {n} -Confirm:$false; if (-not (Get-ScheduledTask -TaskPath {p} -TaskName {n})) {{ 'ok' }}",
        p = psq(TASK_PATH),
        n = psq(TASK_NAME)
    ));
    if out.trim().ends_with("ok") { Ok(()) } else { Err("Windows didn't let Telemetry turn off the weekly check.".into()) }
}

fn status() -> WeeklyStatus {
    // Read only: opening Settings never changes the task.
    let locked = !same_user();
    let task = read_task();
    let unsafe_path = task.as_ref().is_some_and(|(path, _, _)| !in_program_files(path));
    let (on, day, hour) = match task {
        Some((_, d, h)) => (true, d, h),
        None => (false, "Sunday".to_string(), 19),
    };
    WeeklyStatus { on, day, hour, last: read_last(), locked, portable: !in_program_files(&exe()), unsafe_path }
}

#[tauri::command]
pub async fn weekly_status() -> Result<WeeklyStatus, String> {
    tauri::async_runtime::spawn_blocking(status).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn weekly_set(req: WeeklyRequest) -> Result<WeeklyStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if !same_user() {
            return Err(OTHER_USER.to_string());
        }
        if req.on { register(&req.day, req.hour)? } else { unregister()? }
        Ok(status())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The page to open on start: "clean" when the user said yes to the weekly check's question.
#[tauri::command]
pub fn weekly_launch_page() -> Option<String> {
    OPEN_CLEAN.load(Ordering::Relaxed).then(|| "clean".to_string())
}

/// Called from main() when started by the scheduled task. Returns true when Telemetry
/// should open (the user said yes), false to quit quietly.
pub fn run_check() -> bool {
    let scan = crate::clean::do_scan();
    let bytes: u64 = scan.items.iter().map(|i| i.size).sum();
    save_last(&LastCheck { at: now(), bytes, items: scan.items.len() });
    if bytes < ASK_AT {
        return false;
    }
    let text = format!(
        "Telemetry found {} of junk you can clear (caches, temp files and leftovers).\n\nOpen Telemetry to see what it is? Nothing is deleted until you choose to.",
        gb(bytes)
    );
    if ask(&text) {
        // Open Telemetry as its own process, so the scheduled task ends now and the
        // window isn't tied to the task.
        if std::process::Command::new(exe()).arg(OPEN_ARG).spawn().is_err() {
            OPEN_CLEAN.store(true, Ordering::Relaxed);
            return true;
        }
    }
    false
}

/// Called from main() when the weekly check opened Telemetry.
pub fn open_clean_next() {
    OPEN_CLEAN.store(true, Ordering::Relaxed);
}

#[cfg(windows)]
fn ask(text: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, IDYES, MB_ICONINFORMATION, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
    };
    let w = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (t, c) = (w(text), w("Telemetry weekly check"));
    unsafe {
        MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), MB_YESNO | MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST)
            == IDYES
    }
}

#[cfg(not(windows))]
fn ask(_text: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sizes_read_plainly() {
        assert_eq!(gb(600 * 1024 * 1024), "600 MB");
        assert_eq!(gb(3 * 1024 * 1024 * 1024 + 300 * 1024 * 1024), "3.3 GB");
    }
}
