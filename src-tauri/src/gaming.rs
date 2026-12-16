//! Gaming switches on Privacy and tweaks: Game Mode, Game Bar recording, background recording.
//!
//! Safety rules for this file:
//! - Only the HKCU values in `switches()` are written, the same ones the Settings app's
//!   Gaming page writes. The UI sends an id, never a registry path.
//! - Turning a switch on writes its on value, or removes the value when Windows' own
//!   default is to have none. Turning it off writes the off value. Nothing else.
//! - Like privacy toggles, refuses to write when Telemetry runs as another account.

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

#[tauri::command]
pub fn gaming_list() -> Vec<SwitchState> {
    switches().iter().map(state).collect()
}

#[tauri::command]
pub fn gaming_set(id: String, on: bool) -> Result<bool, String> {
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
