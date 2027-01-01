//! Gaming switches on Privacy and tweaks: Game Mode, Game Bar recording, background recording.
//!
//! Safety rules for this file:
//! - Only the HKCU values in `switches()` are written, the same ones the Settings app's
//!   Gaming page writes. The UI sends an id, never a registry path.
//! - Turning a switch on writes its on value, or removes the value when Windows' own
//!   default is to have none. Turning it off writes the off value. Nothing else.
//! - Like privacy toggles, refuses to write when Telemetry runs as another account.
//! - "Enhance pointer precision" is set only through SystemParametersInfo(SPI_SETMOUSE),
//!   exactly as the Mouse control panel does, to Windows' default (6, 10, 1) or off (0, 0, 0).
//! - The readiness checks (`gaming_ready`) only read: the HwSchMode registry value and
//!   `nvidia-smi -q -d MEMORY`.

use crate::privacy::reg;
use serde::Serialize;

/// (key under HKCU, value name, off value, on value). An on value of None means "remove it",
/// which Windows reads as on.
type Val = (&'static str, &'static str, u32, Option<u32>);

pub struct Switch {
    pub id: &'static str,
    pub title: &'static str,
    pub detail: &'static str,
    /// What we suggest for gaming: Some(true) on, Some(false) off, None up to you.
    pub best: Option<bool>,
    /// What Windows does when none of the values are there yet.
    pub default_on: bool,
    pub vals: &'static [Val],
}

const DVR: &str = r"Software\Microsoft\Windows\CurrentVersion\GameDVR";

pub fn switches() -> &'static [Switch] {
    &[
        Switch {
            id: "game_mode",
            title: "Game Mode",
            detail: "Gives the game you're playing priority and holds back Windows Update restarts while you play.",
            best: Some(true),
            default_on: true,
            vals: &[(r"Software\Microsoft\GameBar", "AutoGameModeEnabled", 0, None)],
        },
        Switch {
            id: "bg_record",
            title: "Record what happened",
            detail: "Keeps recording the last few minutes of every game so you can save a clip later. Costs some speed the whole time you play.",
            best: Some(false),
            default_on: false,
            vals: &[(DVR, "HistoricalCaptureEnabled", 0, Some(1))],
        },
        Switch {
            id: "game_bar_capture",
            title: "Game Bar clips and screenshots",
            detail: "Lets Win+Alt+R and Win+G record clips. If you record with the NVIDIA app, AMD or Steam instead, you can turn this off.",
            best: None,
            default_on: true,
            vals: &[(r"System\GameConfigStore", "GameDVR_Enabled", 0, Some(1)), (DVR, "AppCaptureEnabled", 0, None)],
        },
    ]
}

#[derive(Serialize)]
pub struct SwitchState {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub best: Option<bool>,
    pub on: bool,
}

/// Off only when every value is set to its off value.
pub fn is_on(current: &[Option<u32>], vals: &[Val]) -> bool {
    !current.iter().zip(vals).all(|(c, v)| *c == Some(v.2))
}

fn state(s: &Switch) -> SwitchState {
    let current: Vec<Option<u32>> = s.vals.iter().map(|v| reg::get(v.0, v.1)).collect();
    let on = if current.iter().all(|c| c.is_none()) { s.default_on } else { is_on(&current, s.vals) };
    SwitchState { id: s.id.into(), title: s.title.into(), detail: s.detail.into(), best: s.best, on }
}

const MOUSE_ID: &str = "mouse_accel";
const MOUSE_ON: [i32; 3] = [6, 10, 1];
const MOUSE_OFF: [i32; 3] = [0, 0, 0];

#[cfg(windows)]
fn mouse_get() -> Option<bool> {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let mut v = [0i32; 3];
    let ok = unsafe { SystemParametersInfoW(SPI_GETMOUSE, 0, v.as_mut_ptr().cast(), 0) };
    (ok != 0).then_some(v[2] != 0)
}

#[cfg(windows)]
fn mouse_set(on: bool) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let mut v = if on { MOUSE_ON } else { MOUSE_OFF };
    unsafe { SystemParametersInfoW(SPI_SETMOUSE, 0, v.as_mut_ptr().cast(), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) != 0 }
}

#[cfg(not(windows))]
fn mouse_get() -> Option<bool> {
    None
}

#[cfg(not(windows))]
fn mouse_set(_: bool) -> bool {
    false
}

fn mouse_state(on: bool) -> SwitchState {
    SwitchState {
        id: MOUSE_ID.into(),
        title: "Enhance pointer precision".into(),
        detail: "Mouse acceleration: the pointer goes farther when you move the mouse fast. Most gamers turn it off so the same hand movement always aims the same.".into(),
        best: Some(false),
        on,
    }
}

fn gaming_list_now() -> Vec<SwitchState> {
    let mut v: Vec<SwitchState> = switches().iter().map(state).collect();
    if let Some(on) = mouse_get() {
        v.push(mouse_state(on));
    }
    v
}

fn gaming_set_now(id: String, on: bool) -> Result<bool, String> {
    if id == MOUSE_ID {
        if !crate::util::same_user() {
            return Err(crate::util::OTHER_USER.into());
        }
        if !mouse_set(on) {
            return Err("Windows would not change the mouse setting.".into());
        }
        return mouse_get().ok_or_else(|| "Couldn't read the mouse setting back.".into());
    }
    let s = switches().iter().find(|s| s.id == id).ok_or("Unknown setting")?;
    if !crate::util::same_user() {
        return Err(crate::util::OTHER_USER.into());
    }
    for (key, name, off, on_val) in s.vals {
        let v = if on { *on_val } else { Some(*off) };
        reg::set(key, name, v).map_err(|e| format!("Windows would not save the change: {e}"))?;
    }
    Ok(state(s).on)
}

/// Runs off the UI thread: the registry reads can take a moment.
#[tauri::command]
pub async fn gaming_list() -> Vec<SwitchState> {
    tauri::async_runtime::spawn_blocking(gaming_list_now).await.unwrap_or_default()
}

/// Runs off the UI thread: the account check and registry work can take a moment.
#[tauri::command]
pub async fn gaming_set(id: String, on: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || gaming_set_now(id, on)).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        let ids: Vec<_> = switches().iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), 3);
        for s in switches() {
            for v in s.vals {
                assert!(!v.0.contains("HKEY") && !v.0.starts_with(r"\"), "HKCU relative paths only");
                assert_ne!(Some(v.2), v.3, "on and off must differ");
            }
        }
        let gm = &switches()[0];
        assert!(is_on(&[None], gm.vals));
        assert!(!is_on(&[Some(0)], gm.vals));
        let cap = &switches()[2];
        assert!(is_on(&[Some(0), Some(1)], cap.vals));
        assert!(!is_on(&[Some(0), Some(0)], cap.vals));
    }
}

#[derive(Serialize, Debug, Default, PartialEq)]
pub struct Ready {
    /// Hardware-accelerated GPU scheduling. None when Windows doesn't offer it here.
    pub gpu_scheduling: Option<bool>,
    /// Resizable BAR on an NVIDIA card. None when there's no NVIDIA card or it can't tell.
    pub rebar: Option<bool>,
}

/// BAR1 size in MiB from `nvidia-smi -q -d MEMORY`. Without Resizable BAR it is 256 MiB;
/// with it, about the size of the video memory.
pub fn bar1_mib(out: &str) -> Option<u64> {
    let mut in_bar = false;
    for line in out.lines() {
        let t = line.trim();
        if t.starts_with("BAR1") {
            in_bar = true;
        } else if in_bar && t.starts_with("Total") {
            let v = t.split(':').nth(1)?.trim();
            return v.split_whitespace().next()?.parse().ok();
        }
    }
    None
}

/// HwSchMode: 2 is on, 1 is off.
pub fn hags(v: &str) -> Option<bool> {
    match v.trim() {
        "2" => Some(true),
        "1" => Some(false),
        _ => None,
    }
}

/// Read only: GPU scheduling and Resizable BAR, for the gaming checklist.
#[tauri::command]
pub async fn gaming_ready() -> Ready {
    tauri::async_runtime::spawn_blocking(|| {
        let gpu_scheduling = hags(&crate::util::ps(
            "(Get-ItemProperty -LiteralPath 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers' -Name HwSchMode).HwSchMode",
        ));
        let out = crate::util::run_out(&crate::sensors::nvsmi_exe(), &["-q", "-d", "MEMORY"]);
        let rebar = bar1_mib(&out).map(|m| m > 256);
        Ready { gpu_scheduling, rebar }
    })
    .await
    .unwrap_or_default()
}

#[cfg(test)]
mod ready_tests {
    use super::*;

    #[test]
    fn reads_bar1() {
        let on = "FB Memory Usage\n    Total : 12282 MiB\n    Used : 900 MiB\nBAR1 Memory Usage\n    Total : 16384 MiB\n    Used : 5 MiB\n";
        let off = "FB Memory Usage\n    Total : 8192 MiB\nBAR1 Memory Usage\n    Total                             : 256 MiB\n";
        assert_eq!(bar1_mib(on), Some(16384));
        assert_eq!(bar1_mib(off), Some(256));
        assert_eq!(bar1_mib(""), None);
        assert_eq!(hags("2\r\n"), Some(true));
        assert_eq!(hags("1"), Some(false));
        assert_eq!(hags(""), None);
    }
}
