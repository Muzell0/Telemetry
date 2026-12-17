//! Problems: recent blue screens, sudden shutdowns, hardware errors and app crashes,
//! read from the Windows event logs and explained in plain words. Read only.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const DAYS: i64 = 30;

#[derive(Deserialize, Debug, Clone)]
struct Raw {
    /// "bsod", "power", "hw", "crash", "hang", "tdr" (graphics driver reset), "gpuerr" (graphics driver error)
    k: String,
    /// seconds since 1970 (UTC)
    t: i64,
    #[serde(default)]
    a: String,
    #[serde(default)]
    m: String,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct BlueScreen {
    pub when: i64,
    pub code: String,
    pub name: String,
    pub meaning: String,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct AppTrouble {
    pub app: String,
    pub crashes: u32,
    pub hangs: u32,
    pub last: i64,
}

#[derive(Serialize, Debug, Default)]
pub struct Problems {
    pub days: i64,
    pub blue_screens: Vec<BlueScreen>,
    /// Times the PC turned off without shutting down properly (not counting blue screens).
    pub shutdowns: Vec<i64>,
    pub hardware: u32,
    pub hardware_last: i64,
    pub apps: Vec<AppTrouble>,
    /// Graphics driver stopped responding and Windows restarted it (the screen goes black for a second).
    pub gpu_resets: u32,
    /// Errors the graphics driver itself logged (nvlddmkm, amdkmdag...).
    pub gpu_errors: u32,
    pub gpu_last: i64,
    /// "NVIDIA", "AMD", "Intel" or "" when unknown.
    pub gpu_maker: String,
    /// False when the logs couldn't be read at all.
    pub read: bool,
}

/// "The bugcheck was: 0x00000116 (0x...)" -> 0x116
pub fn bugcheck_code(msg: &str) -> Option<u32> {
    let lower = msg.to_lowercase();
    let at = lower.find("0x")?;
    let hex: String = lower[at + 2..].chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    u32::from_str_radix(&hex, 16).ok()
}

/// Name and plain meaning of common blue screen codes.
pub fn explain(code: u32) -> (&'static str, &'static str) {
    match code {
        0x116 | 0x117 | 0x119 => ("VIDEO_TDR_FAILURE", "Your graphics driver stopped responding. Update or reinstall the graphics driver, and undo any GPU overclock."),
        0x124 => ("WHEA_UNCORRECTABLE_ERROR", "The hardware itself reported a serious error. Often an unstable overclock or XMP memory setting, or a failing part. Try BIOS defaults first."),
        0x1A => ("MEMORY_MANAGEMENT", "Memory trouble. Turn off XMP/EXPO to test, and run Windows Memory Diagnostic."),
        0x50 => ("PAGE_FAULT_IN_NONPAGED_AREA", "A driver or your memory used memory it shouldn't. Update drivers, and test your RAM if it keeps happening."),
        0x0A => ("IRQL_NOT_LESS_OR_EQUAL", "A driver misbehaved. Update your drivers, especially graphics, network and audio."),
        0xD1 => ("DRIVER_IRQL_NOT_LESS_OR_EQUAL", "A driver misbehaved, often the network or Wi-Fi driver. Update it from the maker's site."),
        0x3B => ("SYSTEM_SERVICE_EXCEPTION", "A driver or system file crashed. Update drivers and run Windows Update."),
        0x7E | 0x1000007E => ("SYSTEM_THREAD_EXCEPTION_NOT_HANDLED", "A driver crashed. Update drivers, especially graphics."),
        0x133 => ("DPC_WATCHDOG_VIOLATION", "A driver took too long, often storage or chipset. Update the SSD firmware and chipset drivers."),
        0xEF => ("CRITICAL_PROCESS_DIED", "A core part of Windows stopped. Run Windows Update. If it keeps happening, Windows files may need repair."),
        0x9F => ("DRIVER_POWER_STATE_FAILURE", "A driver failed during sleep or wake. Update drivers, or turn off fast startup."),
        0x139 => ("KERNEL_SECURITY_CHECK_FAILURE", "Windows caught something corrupted, usually a driver or RAM. Update drivers and test your memory."),
        0xC2 => ("BAD_POOL_CALLER", "A driver misused memory. Update drivers."),
        0x19 => ("BAD_POOL_HEADER", "Memory got corrupted, by a driver or bad RAM. Update drivers and test your memory."),
        0x1E => ("KMODE_EXCEPTION_NOT_HANDLED", "A driver crashed. Update drivers."),
        0xF4 => ("CRITICAL_OBJECT_TERMINATION", "A core process stopped, sometimes from a failing drive. Check drive health on the Drives page."),
        0x7A => ("KERNEL_DATA_INPAGE_ERROR", "Windows couldn't read from the drive. Check drive health on the Drives page and reseat its cable."),
        0x7B => ("INACCESSIBLE_BOOT_DEVICE", "Windows couldn't reach the drive it starts from. Check drive health and BIOS storage settings."),
        0x101 => ("CLOCK_WATCHDOG_TIMEOUT", "A CPU core stopped responding. Often an unstable CPU overclock. Try BIOS defaults."),
        0x1E0 | 0x1C8 => ("MANUALLY_INITIATED_CRASH", "Someone or something forced this crash on purpose. Nothing to fix."),
        _ => ("", "Look up the code online, or keep an eye on it if it happened only once."),
    }
}

/// Which graphics maker a driver name belongs to: nvlddmkm -> NVIDIA.
pub fn gpu_maker(driver: &str) -> &'static str {
    let d = driver.to_lowercase();
    if d.contains("nvlddmkm") || d.contains("nvidia") {
        "NVIDIA"
    } else if d.contains("amdkmdag") || d.contains("atikmdag") || d.contains("amdwddmg") || d.contains("amd") {
        "AMD"
    } else if d.contains("igdkmd") || d.contains("igfx") || d.contains("intel") {
        "Intel"
    } else {
        ""
    }
}

/// "Display driver nvlddmkm stopped responding and has successfully recovered." -> "nvlddmkm"
pub fn tdr_driver(msg: &str) -> String {
    let lower = msg.to_lowercase();
    lower
        .find("display driver ")
        .map(|i| msg[i + 15..].split_whitespace().next().unwrap_or("").to_string())
        .unwrap_or_default()
}

/// A sudden shutdown logged within this many seconds before a blue screen is the same event.
const SAME_EVENT: i64 = 15 * 60;

fn build(raw: Vec<Raw>) -> Problems {
    let mut p = Problems { days: DAYS, read: true, ..Default::default() };
    let mut apps: HashMap<String, AppTrouble> = HashMap::new();
    let mut power: Vec<i64> = Vec::new();
    for r in raw {
        match r.k.as_str() {
            "bsod" => {
                let code = bugcheck_code(&r.m).unwrap_or(0);
                let (name, meaning) = explain(code);
                p.blue_screens.push(BlueScreen {
                    when: r.t,
                    code: if code == 0 { String::new() } else { format!("0x{code:X}") },
                    name: name.into(),
                    meaning: meaning.into(),
                });
            }
            "power" => power.push(r.t),
            "tdr" | "gpuerr" => {
                if r.k == "tdr" {
                    p.gpu_resets += 1;
                } else {
                    p.gpu_errors += 1;
                }
                p.gpu_last = p.gpu_last.max(r.t);
                let src = if r.k == "tdr" { tdr_driver(&r.m) } else { r.a.clone() };
                if p.gpu_maker.is_empty() {
                    p.gpu_maker = gpu_maker(&src).into();
                }
            }
            "hw" => {
                p.hardware += 1;
                p.hardware_last = p.hardware_last.max(r.t);
            }
            "crash" | "hang" if !r.a.is_empty() => {
                let e = apps.entry(r.a.to_lowercase()).or_insert(AppTrouble { app: r.a.clone(), crashes: 0, hangs: 0, last: 0 });
                if r.k == "crash" {
                    e.crashes += 1;
                } else {
                    e.hangs += 1;
                }
                e.last = e.last.max(r.t);
            }
            _ => {}
        }
    }
    // The reboot after a blue screen logs both; keep only the blue screen.
    p.shutdowns = power
        .into_iter()
        .filter(|&t| !p.blue_screens.iter().any(|b| (t - b.when).abs() <= SAME_EVENT))
        .collect();
    p.shutdowns.sort_unstable_by(|a, b| b.cmp(a));
    p.shutdowns.dedup_by(|a, b| (*a - *b).abs() <= 120);
    p.blue_screens.sort_by(|a, b| b.when.cmp(&a.when));
    p.apps = apps.into_values().collect();
    p.apps.sort_by(|a, b| (b.crashes + b.hangs).cmp(&(a.crashes + a.hangs)).then(b.last.cmp(&a.last)));
    p.apps.truncate(15);
    p
}

const SCRIPT: &str = r#"
$since = (Get-Date).AddDays(-30)
$epoch = [DateTime]'1970-01-01'
function T($e) { [long]($e.TimeCreated.ToUniversalTime() - $epoch).TotalSeconds }
$out = New-Object System.Collections.Generic.List[object]
Get-WinEvent -FilterHashtable @{ LogName='System'; Id=1001; ProviderName='Microsoft-Windows-WER-SystemErrorReporting'; StartTime=$since } -MaxEvents 200 |
  % { $out.Add([pscustomobject]@{ k='bsod'; t=(T $_); m=[string]$_.Message }) }
Get-WinEvent -FilterHashtable @{ LogName='System'; Id=41; ProviderName='Microsoft-Windows-Kernel-Power'; StartTime=$since } -MaxEvents 200 |
  % { $out.Add([pscustomobject]@{ k='power'; t=(T $_) }) }
Get-WinEvent -FilterHashtable @{ LogName='System'; ProviderName='Microsoft-Windows-WHEA-Logger'; StartTime=$since } -MaxEvents 500 |
  ? { $_.Level -le 3 } | % { $out.Add([pscustomobject]@{ k='hw'; t=(T $_) }) }
Get-WinEvent -FilterHashtable @{ LogName='System'; Id=4101; ProviderName='Display'; StartTime=$since } -MaxEvents 300 |
  % { $out.Add([pscustomobject]@{ k='tdr'; t=(T $_); m=[string]$_.Message }) }
foreach ($g in 'nvlddmkm','amdkmdag','atikmdag','amdwddmg') {
  Get-WinEvent -FilterHashtable @{ LogName='System'; ProviderName=$g; StartTime=$since } -MaxEvents 300 -ErrorAction SilentlyContinue |
    ? { $_.Level -le 2 } | % { $out.Add([pscustomobject]@{ k='gpuerr'; t=(T $_); a=$g }) }
}
Get-WinEvent -FilterHashtable @{ LogName='Application'; Id=1000; ProviderName='Application Error'; StartTime=$since } -MaxEvents 500 |
  % { $out.Add([pscustomobject]@{ k='crash'; t=(T $_); a=[string]$_.Properties[0].Value }) }
Get-WinEvent -FilterHashtable @{ LogName='Application'; Id=1002; ProviderName='Application Hang'; StartTime=$since } -MaxEvents 500 |
  % { $out.Add([pscustomobject]@{ k='hang'; t=(T $_); a=[string]$_.Properties[0].Value }) }
ConvertTo-Json -InputObject $out.ToArray() -Compress
"#;

#[tauri::command]
pub async fn problems() -> Problems {
    tauri::async_runtime::spawn_blocking(|| {
        let out = crate::util::ps(SCRIPT);
        match serde_json::from_str::<Vec<Raw>>(&out) {
            Ok(raw) => build(raw),
            // An empty list prints nothing at all.
            Err(_) if out.trim().is_empty() || out.trim() == "[]" => build(vec![]),
            Err(_) => Problems { days: DAYS, ..Default::default() },
        }
    })
    .await
    .unwrap_or_default()
}

#[derive(Serialize, Debug, PartialEq)]
pub struct MemoryTest {
    pub when: i64,
    pub errors: bool,
}

/// Windows Memory Diagnostic result ids: 1101/1201 found nothing, 1102/1202 found errors.
fn memtest_from(id: i64, when: i64) -> Option<MemoryTest> {
    match id {
        1101 | 1201 => Some(MemoryTest { when, errors: false }),
        1102 | 1202 => Some(MemoryTest { when, errors: true }),
        _ => None,
    }
}

/// The newest Windows Memory Diagnostic result, if it was ever run. Read only.
#[tauri::command]
pub async fn memory_test() -> Option<MemoryTest> {
    tauri::async_runtime::spawn_blocking(|| {
        let out = crate::util::ps(
            r#"$e = Get-WinEvent -FilterHashtable @{LogName='System'; ProviderName='Microsoft-Windows-MemoryDiagnostics-Results'} -MaxEvents 1 -ErrorAction SilentlyContinue
if ($e) { "$($e.Id)|$(([DateTimeOffset]$e.TimeCreated.ToUniversalTime()).ToUnixTimeSeconds())" }"#,
        );
        let (id, t) = out.trim().split_once('|')?;
        memtest_from(id.parse().ok()?, t.parse().ok()?)
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(k: &str, t: i64, a: &str, m: &str) -> Raw {
        Raw { k: k.into(), t, a: a.into(), m: m.into() }
    }

    #[test]
    fn memtest_ids() {
        assert_eq!(memtest_from(1101, 5), Some(MemoryTest { when: 5, errors: false }));
        assert_eq!(memtest_from(1202, 6), Some(MemoryTest { when: 6, errors: true }));
        assert_eq!(memtest_from(1, 6), None);
    }

    #[test]
    fn codes() {
        assert_eq!(bugcheck_code("The computer has rebooted from a bugcheck.  The bugcheck was: 0x00000116 (0xffff, 0x0)."), Some(0x116));
        assert_eq!(bugcheck_code("bugcheck was: 0x0000001a (0x41790)"), Some(0x1A));
        assert_eq!(bugcheck_code("nothing here"), None);
        assert_eq!(explain(0x116).0, "VIDEO_TDR_FAILURE");
        assert_eq!(explain(0x12345).0, "");
    }

    #[test]
    fn groups_and_dedupes() {
        let raw = vec![
            r("power", 1_000, "", ""),
            r("bsod", 1_060, "", "The bugcheck was: 0x00000124 (0x0)"),
            r("power", 50_000, "", ""),
            r("power", 50_030, "", ""), // same shutdown logged twice
            r("crash", 10, "game.exe", ""),
            r("crash", 20, "Game.exe", ""),
            r("hang", 30, "game.exe", ""),
            r("crash", 40, "other.exe", ""),
            r("crash", 41, "", ""), // no app name: ignored
            r("hw", 5, "", ""),
            r("hw", 9, "", ""),
        ];
        let p = build(raw);
        assert_eq!(p.blue_screens.len(), 1);
        assert_eq!(p.blue_screens[0].code, "0x124");
        assert_eq!(p.shutdowns, vec![50_030]);
        assert_eq!((p.hardware, p.hardware_last), (2, 9));
        assert_eq!(p.apps[0], AppTrouble { app: "game.exe".into(), crashes: 2, hangs: 1, last: 30 });
        assert_eq!(p.apps.len(), 2);
    }

    #[test]
    fn graphics_driver() {
        assert_eq!(tdr_driver("Display driver nvlddmkm stopped responding and has successfully recovered."), "nvlddmkm");
        assert_eq!(tdr_driver("something else"), "");
        assert_eq!(gpu_maker("nvlddmkm"), "NVIDIA");
        assert_eq!(gpu_maker("amdkmdag"), "AMD");
        assert_eq!(gpu_maker("igdkmd64"), "Intel");
        assert_eq!(gpu_maker(""), "");
        let p = build(vec![
            r("tdr", 100, "", "Display driver nvlddmkm stopped responding and has successfully recovered."),
            r("tdr", 300, "", "Display driver nvlddmkm stopped responding and has successfully recovered."),
            r("gpuerr", 200, "nvlddmkm", ""),
        ]);
        assert_eq!((p.gpu_resets, p.gpu_errors, p.gpu_last, p.gpu_maker.as_str()), (2, 1, 300, "NVIDIA"));
        assert_eq!(build(vec![]).gpu_resets, 0);
    }

    #[test]
    fn parses_powershell_json() {
        let v: Vec<Raw> = serde_json::from_str(r#"[{"k":"crash","t":1765000000,"a":"Discord.exe"},{"k":"power","t":1765000100}]"#).unwrap();
        assert_eq!(build(v).apps[0].app, "Discord.exe");
    }
}
