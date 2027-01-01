//! Windows page: Windows Update status and restore points.
//!
//! Safety rules for this file:
//! - Update status and restore points are only read (registry reads, update history).
//! - The only changes are ones the user asks for with a button: making a restore point
//!   (Checkpoint-Computer), turning System Protection on for the Windows drive
//!   (Enable-ComputerRestore), and opening Windows' own screens from OPENABLE.
//! - Restore points are never deleted, and System Protection is never turned off.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct UpdateEntry {
    #[serde(default)]
    pub title: String,
    /// seconds since 1970
    #[serde(default)]
    pub when: i64,
    #[serde(default)]
    pub ok: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct RestorePoint {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub when: i64,
}

#[derive(Serialize, Debug, Default)]
pub struct WinStatus {
    /// Newest successful update, if the history could be read.
    pub last_ok: Option<UpdateEntry>,
    /// Failed installs in the last 30 days.
    pub failed: Vec<UpdateEntry>,
    pub restart_pending: bool,
    /// Updates are paused until this time (seconds since 1970), if paused.
    pub paused_until: Option<i64>,
    pub protection_on: Option<bool>,
    pub restore_points: Vec<RestorePoint>,
}

#[derive(Deserialize, Default)]
struct PsOut {
    #[serde(default)]
    history: Vec<UpdateEntry>,
    #[serde(default)]
    points: Vec<RestorePoint>,
}

const SCRIPT: &str = r#"
$epoch = [DateTime]'1970-01-01'
function S($d) { [long]($d.ToUniversalTime() - $epoch).TotalSeconds }
$hist = @()
try {
  $s = (New-Object -ComObject Microsoft.Update.Session).CreateUpdateSearcher()
  $n = $s.GetTotalHistoryCount()
  if ($n -gt 0) {
    $hist = @($s.QueryHistory(0, [Math]::Min(60, $n)) | ? { $_.Operation -eq 1 -and $_.Title } |
      % { [pscustomobject]@{ title=[string]$_.Title; when=(S $_.Date); ok=($_.ResultCode -eq 2 -or $_.ResultCode -eq 3) } })
  }
} catch {}
$pts = @(Get-ComputerRestorePoint | % { [pscustomobject]@{ name=[string]$_.Description; when=(S ([Management.ManagementDateTimeConverter]::ToDateTime($_.CreationTime))) } })
ConvertTo-Json -InputObject ([pscustomobject]@{ history=$hist; points=$pts }) -Depth 3 -Compress
"#;

#[cfg(windows)]
fn reg_exists(path: &str) -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE).open_subkey(path).is_ok()
}

#[cfg(windows)]
fn reg_string(path: &str, name: &str) -> Option<String> {
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE).open_subkey(path).ok()?.get_value(name).ok()
}

#[cfg(windows)]
fn reg_u32(path: &str, name: &str) -> Option<u32> {
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE).open_subkey(path).ok()?.get_value(name).ok()
}

/// "2026-12-24T08:00:00Z" -> seconds since 1970. Only the format Windows writes here.
pub fn iso_to_secs(s: &str) -> Option<i64> {
    let s = s.trim();
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-').map(|x| x.parse::<i64>());
    let (y, m, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let mut t = time.trim_end_matches('Z').split(':').map(|x| x.split('.').next().unwrap_or("0").parse::<i64>());
    let (hh, mm, ss) = (t.next()?.ok()?, t.next().and_then(|x| x.ok()).unwrap_or(0), t.next().and_then(|x| x.ok()).unwrap_or(0));
    // days from civil (Howard Hinnant)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + hh * 3600 + mm * 60 + ss)
}

fn summarize(out: PsOut, now: i64) -> (Option<UpdateEntry>, Vec<UpdateEntry>, Vec<RestorePoint>) {
    let mut hist = out.history;
    hist.sort_by(|a, b| b.when.cmp(&a.when));
    let last_ok = hist.iter().find(|h| h.ok).cloned();
    let failed: Vec<UpdateEntry> = hist.iter().filter(|h| !h.ok && now - h.when <= 30 * 86400).take(5).cloned().collect();
    let mut points = out.points;
    points.sort_by(|a, b| b.when.cmp(&a.when));
    (last_ok, failed, points)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[tauri::command]
pub async fn win_status() -> WinStatus {
    tauri::async_runtime::spawn_blocking(|| {
        let out: PsOut = serde_json::from_str(&crate::util::ps(SCRIPT)).unwrap_or_default();
        let (last_ok, failed, restore_points) = summarize(out, now());
        #[allow(unused_mut)]
        let mut st = WinStatus { last_ok, failed, restore_points, ..Default::default() };
        #[cfg(windows)]
        {
            st.restart_pending = reg_exists(r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired")
                || reg_exists(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending");
            st.paused_until = reg_string(r"SOFTWARE\Microsoft\WindowsUpdate\UX\Settings", "PauseUpdatesExpiryTime")
                .and_then(|s| iso_to_secs(&s))
                .filter(|&t| t > now());
            st.protection_on = reg_u32(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore", "RPSessionInterval").map(|v| v != 0);
        }
        st
    })
    .await
    .unwrap_or_default()
}

/// Make a restore point. Windows allows only one new one a day by default.
#[tauri::command]
pub async fn restore_point_create() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let r = crate::util::ps(
            r#"$before = @(Get-ComputerRestorePoint).Count
try { Checkpoint-Computer -Description 'Made with Telemetry' -RestorePointType MODIFY_SETTINGS -ErrorAction Stop; $e = '' } catch { $e = $_.Exception.Message }
$after = @(Get-ComputerRestorePoint).Count
"$before|$after|$e""#,
        );
        let mut parts = r.splitn(3, '|');
        let before: i64 = parts.next().and_then(|x| x.trim().parse().ok()).unwrap_or(-1);
        let after: i64 = parts.next().and_then(|x| x.trim().parse().ok()).unwrap_or(-1);
        let err = parts.next().unwrap_or("").trim().to_lowercase();
        if after > before {
            Ok("Restore point made.".into())
        } else if err.contains("disabled") || err.contains("turned off") || err.contains("service cannot be started") {
            Err("System Protection is off, so Windows can't make restore points. Turn it on first.".into())
        } else if err.is_empty() {
            Err("Windows only makes one new restore point a day, and there's already a recent one. That one still protects you.".into())
        } else {
            Err("Windows couldn't make a restore point right now. Try again later.".into())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Turn on System Protection for the Windows drive (it's on by default on most PCs).
#[tauri::command]
pub async fn restore_enable() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| {
        let drive = format!("{}\\", crate::util::env("SystemDrive").trim_end_matches('\\'));
        let drive = if drive.len() == 3 { drive } else { r"C:\".into() };
        let r = crate::util::ps(&format!(
            "try {{ Enable-ComputerRestore -Drive {} -ErrorAction Stop; 'ok' }} catch {{ $_.Exception.Message }}",
            crate::util::psq(&drive)
        ));
        if r.trim() == "ok" { Ok(()) } else { Err("Windows wouldn't turn on System Protection. You can do it in Control Panel > System > System Protection.".into()) }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Windows screens the UI may open. Ids only, never paths or URLs from the UI.
const OPENABLE: &[(&str, &str, &[&str])] = &[
    ("windowsupdate", "explorer.exe", &["ms-settings:windowsupdate"]),
    ("restore", "rstrui.exe", &[]),
    ("protection", "SystemPropertiesProtection.exe", &[]),
    ("security", "explorer.exe", &["windowsdefender:"]),
    ("display", "explorer.exe", &["ms-settings:display-advanced"]),
    ("graphics", "explorer.exe", &["ms-settings:display-advancedgraphics"]),
    // Opens the installer download in the default browser (for portable copies).
    ("download", "explorer.exe", &["https://github.com/Muzell0/Telemetry/releases/download/latest/Telemetry-Setup.exe"]),
    ("devices", "mmc.exe", &["devmgmt.msc"]),
    ("memtest", "mdsched.exe", &[]),
];

#[tauri::command]
pub fn open_windows(id: String) -> Result<(), String> {
    let (_, prog, args) = OPENABLE.iter().find(|(i, _, _)| *i == id).ok_or("Unknown screen")?;
    let mut cmd = std::process::Command::new(crate::util::sys_exe(prog));
    cmd.args(*args);
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso() {
        assert_eq!(iso_to_secs("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(iso_to_secs("2026-12-24T08:00:00Z"), Some(1798099200));
        assert_eq!(iso_to_secs("2000-03-01T12:30:15.123Z"), Some(951913815));
        assert_eq!(iso_to_secs("garbage"), None);
    }

    #[test]
    fn picks_last_ok_and_recent_failures() {
        let now = 100 * 86400;
        let out: PsOut = serde_json::from_str(&format!(
            r#"{{"history":[{{"title":"Old","when":{},"ok":true}},{{"title":"New","when":{},"ok":true}},{{"title":"Broke","when":{},"ok":false}},{{"title":"Ancient fail","when":10,"ok":false}}],"points":[{{"name":"a","when":5}},{{"name":"b","when":9}}]}}"#,
            now - 40 * 86400,
            now - 3 * 86400,
            now - 2 * 86400
        ))
        .unwrap();
        let (last, failed, pts) = summarize(out, now);
        assert_eq!(last.unwrap().title, "New");
        assert_eq!(failed.len(), 1);
        assert_eq!(pts[0].name, "b");
    }

    #[test]
    fn empty_output() {
        let out: PsOut = serde_json::from_str("{}").unwrap();
        let (last, failed, pts) = summarize(out, 0);
        assert!(last.is_none() && failed.is_empty() && pts.is_empty());
    }
}
