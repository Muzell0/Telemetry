//! Startup apps: what opens when you sign in, with an on/off switch for each.
//!
//! Safety rules for this file:
//! - Turning an app off works exactly like Task Manager's Startup tab: it writes the
//!   app's "StartupApproved" flag. The Run entry, the shortcut and the program are
//!   never changed or deleted, so turning it back on always works.
//! - The only registry values this file writes are under
//!   ...\Explorer\StartupApproved\{Run, Run32, StartupFolder}, and only for an entry
//!   that exists in the list we just read.
//! - Scheduled tasks are switched with Enable/Disable-ScheduledTask, never deleted,
//!   and tasks under \Microsoft\ are never listed or touched.

use crate::uninstall::{expand, split_command};
use crate::util::{env, ps, psq};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

#[derive(Serialize, Clone, Debug)]
pub struct StartupItem {
    /// "<source>|<name>" for registry and folder entries, "task|<path><name>" for tasks
    pub id: String,
    pub name: String,
    pub command: String,
    /// The program that runs (best guess, used for publisher and Open in Explorer)
    pub path: String,
    pub publisher: String,
    pub description: String,
    /// Plain words: where Windows keeps this entry
    pub source: String,
    pub enabled: bool,
}

/// Where startup entries live. (id prefix, plain label)
const RUN_HKCU: &str = "hkcu";
const RUN_HKLM: &str = "hklm";
const RUN_HKLM32: &str = "hklm32";
const FOLDER_USER: &str = "folder";
const FOLDER_ALL: &str = "folderall";
const TASK: &str = "task";

const RUN_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
const RUN_KEY_32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

fn label(source: &str) -> &'static str {
    match source {
        RUN_HKCU => "Starts for you",
        RUN_HKLM | RUN_HKLM32 => "Starts for everyone",
        FOLDER_USER => "Your Startup folder",
        FOLDER_ALL => "Everyone's Startup folder",
        _ => "Scheduled task at sign in",
    }
}

fn startup_folder(source: &str) -> String {
    match source {
        FOLDER_USER => format!(r"{}\Microsoft\Windows\Start Menu\Programs\Startup", env("APPDATA")),
        _ => format!(r"{}\Microsoft\Windows\Start Menu\Programs\StartUp", env("ProgramData")),
    }
}

/// Task Manager's rule: a missing flag means on, otherwise the low bit of the first byte means off.
pub fn approved_on(bytes: Option<&[u8]>) -> bool {
    match bytes {
        Some(b) if !b.is_empty() => b[0] & 1 == 0,
        _ => true,
    }
}

/// The 12-byte flag Task Manager writes: 02 = on, 03 = off, then when it was turned off.
pub fn approved_bytes(on: bool, filetime: u64) -> Vec<u8> {
    let mut v = vec![if on { 0x02 } else { 0x03 }, 0, 0, 0];
    v.extend_from_slice(&(if on { 0 } else { filetime }).to_le_bytes());
    v
}

/// The program inside a startup command (quotes, env vars and rundll32 handled).
pub fn program_of(command: &str) -> String {
    let Some((exe, args)) = split_command(&expand(command)) else { return String::new() };
    let file = exe.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase();
    // rundll32 "C:\x\thing.dll",Entry: the DLL is the interesting part
    if file == "rundll32.exe" || file == "rundll32" {
        if let Some((dll, _)) = split_command(&args) {
            return dll.split(',').next().unwrap_or("").trim().to_string();
        }
    }
    exe
}

#[cfg(windows)]
mod reg {
    use super::*;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_BINARY};
    use winreg::{RegKey, RegValue};

    fn hive(source: &str) -> RegKey {
        if matches!(source, RUN_HKCU | FOLDER_USER) {
            RegKey::predef(HKEY_CURRENT_USER)
        } else {
            RegKey::predef(HKEY_LOCAL_MACHINE)
        }
    }

    fn approved_sub(source: &str) -> String {
        let leaf = match source {
            RUN_HKCU | RUN_HKLM => "Run",
            RUN_HKLM32 => "Run32",
            _ => "StartupFolder",
        };
        format!(r"{APPROVED}\{leaf}")
    }

    /// Read every StartupApproved flag for a source: value name (lowercase) -> bytes.
    pub fn approved(source: &str) -> HashMap<String, Vec<u8>> {
        let mut out = HashMap::new();
        if let Ok(k) = hive(source).open_subkey_with_flags(approved_sub(source), KEY_READ | KEY_WOW64_64KEY) {
            for (name, val) in k.enum_values().filter_map(|v| v.ok()) {
                out.insert(name.to_lowercase(), val.bytes.to_vec());
            }
        }
        out
    }

    /// Names and commands in a Run key.
    pub fn run_entries(source: &str) -> Vec<(String, String)> {
        let path = if source == RUN_HKLM32 { RUN_KEY_32 } else { RUN_KEY };
        let Ok(k) = hive(source).open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY) else { return vec![] };
        k.enum_values()
            .filter_map(|v| v.ok())
            .filter_map(|(name, _)| {
                let cmd = k.get_value::<String, _>(&name).ok()?;
                if name.is_empty() || cmd.trim().is_empty() {
                    return None;
                }
                Some((name, cmd))
            })
            .collect()
    }

    /// Write the on/off flag. This is the only registry write in this file.
    pub fn set_approved(source: &str, name: &str, on: bool) -> Result<(), String> {
        let (k, _) = hive(source)
            .create_subkey_with_flags(approved_sub(source), KEY_READ | KEY_SET_VALUE | KEY_WOW64_64KEY)
            .map_err(|e| format!("Windows would not save the change: {e}"))?;
        let bytes = approved_bytes(on, now_filetime());
        k.set_raw_value(name, &RegValue { bytes: bytes.into(), vtype: REG_BINARY })
            .map_err(|e| format!("Windows would not save the change: {e}"))
    }

    fn now_filetime() -> u64 {
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64 / 100).unwrap_or(0);
        unix + 116_444_736_000_000_000
    }
}

#[cfg(not(windows))]
mod reg {
    use super::*;
    pub fn approved(_: &str) -> HashMap<String, Vec<u8>> {
        HashMap::new()
    }
    pub fn run_entries(_: &str) -> Vec<(String, String)> {
        vec![]
    }
    pub fn set_approved(_: &str, _: &str, _: bool) -> Result<(), String> {
        Err("Only works on Windows".into())
    }
}

/// Registry Run keys and Startup folders (no publisher info yet).
fn base_items() -> Vec<StartupItem> {
    let mut out = Vec::new();
    for source in [RUN_HKCU, RUN_HKLM, RUN_HKLM32] {
        let flags = reg::approved(source);
        for (name, cmd) in reg::run_entries(source) {
            out.push(StartupItem {
                id: format!("{source}|{name}"),
                path: program_of(&cmd),
                enabled: approved_on(flags.get(&name.to_lowercase()).map(|v| v.as_slice())),
                name,
                command: cmd,
                publisher: String::new(),
                description: String::new(),
                source: label(source).into(),
            });
        }
    }
    for source in [FOLDER_USER, FOLDER_ALL] {
        let flags = reg::approved(source);
        let Ok(rd) = std::fs::read_dir(startup_folder(source)) else { continue };
        for e in rd.filter_map(|e| e.ok()) {
            let file = e.file_name().to_string_lossy().to_string();
            if file.eq_ignore_ascii_case("desktop.ini") || !e.path().is_file() {
                continue;
            }
            let shown = Path::new(&file).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or(file.clone());
            out.push(StartupItem {
                id: format!("{source}|{file}"),
                name: shown,
                command: e.path().to_string_lossy().to_string(),
                path: e.path().to_string_lossy().to_string(),
                publisher: String::new(),
                description: String::new(),
                source: label(source).into(),
                enabled: approved_on(flags.get(&file.to_lowercase()).map(|v| v.as_slice())),
            });
        }
    }
    out
}

/// Scheduled tasks that run when you sign in or the PC starts (not Microsoft's own).
const TASKS_PS: &str = r#"
$out = @(Get-ScheduledTask | Where-Object {
  $_.TaskPath -notlike '\Microsoft\*' -and @($_.Triggers | Where-Object { $_.CimClass.CimClassName -in 'MSFT_TaskLogonTrigger','MSFT_TaskBootTrigger' }).Count -gt 0
} | ForEach-Object {
  $a = @($_.Actions)[0]
  [pscustomobject]@{ name=$_.TaskName; path=$_.TaskPath; state=[string]$_.State; exe=[string]$a.Execute; args=[string]$a.Arguments; author=[string]$_.Author }
})
ConvertTo-Json -InputObject $out -Compress
"#;

#[derive(Deserialize)]
struct TaskRow {
    name: String,
    path: String,
    state: String,
    exe: String,
    args: String,
    author: String,
}

fn task_rows() -> Vec<TaskRow> {
    let out = ps(TASKS_PS);
    serde_json::from_str::<Vec<TaskRow>>(&out).unwrap_or_default()
}

fn task_items() -> Vec<StartupItem> {
    task_rows()
        .into_iter()
        .filter(|t| !t.path.to_lowercase().starts_with(r"\microsoft\"))
        .map(|t| {
            let exe = expand(t.exe.trim_matches('"'));
            StartupItem {
                id: format!("{TASK}|{}{}", t.path, t.name),
                name: t.name.clone(),
                command: format!("{} {}", t.exe, t.args).trim().to_string(),
                path: exe,
                publisher: t.author.clone(),
                description: String::new(),
                source: label(TASK).into(),
                enabled: !t.state.eq_ignore_ascii_case("disabled"),
            }
        })
        .collect()
}

/// Publisher and description for each program, plus shortcut targets. One PowerShell call.
pub(crate) fn file_info(paths: &[String]) -> HashMap<String, (String, String, String)> {
    let list: Vec<String> = paths.iter().filter(|p| !p.is_empty()).map(|p| psq(p)).collect();
    if list.is_empty() {
        return HashMap::new();
    }
    let script = format!(
        r#"$sh = New-Object -ComObject WScript.Shell
$out = @(foreach ($p in @({})) {{
  $t = $p
  if ($p -like '*.lnk') {{ $t = $sh.CreateShortcut($p).TargetPath }}
  $vi = $null; if ($t -and (Test-Path -LiteralPath $t -PathType Leaf)) {{ $vi = (Get-Item -LiteralPath $t).VersionInfo }}
  [pscustomobject]@{{ p=$p; t=[string]$t; c=[string]$vi.CompanyName; d=[string]$vi.FileDescription }}
}})
ConvertTo-Json -InputObject $out -Compress"#,
        list.join(",")
    );
    let v: Value = serde_json::from_str(&ps(&script)).unwrap_or(Value::Null);
    let mut out = HashMap::new();
    for r in v.as_array().cloned().unwrap_or_default() {
        let s = |k: &str| r.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        out.insert(s("p").to_lowercase(), (s("t"), s("c"), s("d")));
    }
    out
}

fn all_items() -> Vec<StartupItem> {
    let mut items = base_items();
    items.extend(task_items());
    let paths: Vec<String> = items.iter().map(|i| i.path.clone()).collect();
    let info = file_info(&paths);
    for it in items.iter_mut() {
        if let Some((target, company, desc)) = info.get(&it.path.to_lowercase()) {
            if it.path.to_lowercase().ends_with(".lnk") && !target.is_empty() {
                it.path = target.clone();
            }
            if !company.is_empty() {
                it.publisher = company.clone();
            }
            it.description = desc.clone();
        }
    }
    items.sort_by_key(|i| i.name.to_lowercase());
    items
}

#[tauri::command]
pub async fn startup_list() -> Vec<StartupItem> {
    tauri::async_runtime::spawn_blocking(all_items).await.unwrap_or_default()
}

/// Turn one startup entry on or off. The id must match an entry that exists right now.
fn toggle(id: &str, on: bool) -> Result<bool, String> {
    let (source, name) = id.split_once('|').ok_or("Unknown startup entry")?;
    if matches!(source, RUN_HKCU | FOLDER_USER) && !crate::util::same_user() {
        return Err(crate::util::OTHER_USER.into());
    }
    match source {
        RUN_HKCU | RUN_HKLM | RUN_HKLM32 => {
            if !reg::run_entries(source).iter().any(|(n, _)| n == name) {
                return Err("That startup entry is gone. Press Refresh.".into());
            }
            reg::set_approved(source, name, on)?;
            Ok(approved_on(reg::approved(source).get(&name.to_lowercase()).map(|v| v.as_slice())))
        }
        FOLDER_USER | FOLDER_ALL => {
            if name.contains(['\\', '/']) || !Path::new(&startup_folder(source)).join(name).is_file() {
                return Err("That startup entry is gone. Press Refresh.".into());
            }
            reg::set_approved(source, name, on)?;
            Ok(approved_on(reg::approved(source).get(&name.to_lowercase()).map(|v| v.as_slice())))
        }
        TASK => {
            let task = task_rows()
                .into_iter()
                .find(|t| format!("{}{}", t.path, t.name) == name && !t.path.to_lowercase().starts_with(r"\microsoft\"))
                .ok_or("That scheduled task is gone. Press Refresh.")?;
            let verb = if on { "Enable" } else { "Disable" };
            let out = ps(&format!(
                "({verb}-ScheduledTask -TaskPath {} -TaskName {}).State",
                psq(&task.path),
                psq(&task.name)
            ));
            if out.is_empty() {
                return Err("Windows would not change that task.".into());
            }
            Ok(!out.trim().eq_ignore_ascii_case("disabled"))
        }
        _ => Err("Unknown startup entry".into()),
    }
}

#[tauri::command]
pub async fn startup_set(id: String, on: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || toggle(&id, on)).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approved_flag() {
        assert!(approved_on(None));
        assert!(approved_on(Some(&[0x02, 0, 0, 0])));
        assert!(approved_on(Some(&[0x06, 0, 0, 0])));
        assert!(!approved_on(Some(&[0x03, 0, 0, 0])));
        assert!(!approved_on(Some(&[0x07])));
        let off = approved_bytes(false, 0x0102030405060708);
        assert_eq!(off.len(), 12);
        assert!(!approved_on(Some(&off)));
        assert!(approved_on(Some(&approved_bytes(true, 99))));
        assert_eq!(&approved_bytes(true, 99)[4..], &[0u8; 8]);
    }

    #[test]
    fn finds_program() {
        assert_eq!(program_of(r#""C:\Program Files\Steam\steam.exe" -silent"#), r"C:\Program Files\Steam\steam.exe");
        assert_eq!(program_of(r"C:\Tools\thing.exe /background"), r"C:\Tools\thing.exe");
        assert_eq!(program_of(r#"rundll32.exe "C:\X\helper.dll",Start"#), r"C:\X\helper.dll");
        assert_eq!(program_of(r#"C:\Windows\system32\rundll32.exe C:\X\h.dll,Run"#), r"C:\X\h.dll");
    }
}
