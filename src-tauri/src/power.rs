//! Power plans: list Windows' power plans and switch the active one, exactly like
//! Control Panel > Power Options. Only GUIDs from `powercfg /list` can be activated.
//! Plans are never created, changed or deleted.
//! Also turns hibernation on or off (powercfg /hibernate), which is what removes or brings
//! back hiberfil.sys. Nothing else.

use serde::Serialize;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Plan {
    pub guid: String,
    pub name: String,
    pub active: bool,
}

fn is_guid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12]) && s.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
}

/// Parse `powercfg /list`. Each plan line holds a GUID, the name in brackets and a
/// trailing * on the active one. The label words are translated, so go by shape.
pub fn parse_list(text: &str) -> Vec<Plan> {
    text.lines()
        .filter_map(|line| {
            let guid = line.split_whitespace().find(|w| is_guid(w))?.to_lowercase();
            let name = line.split_once('(').and_then(|(_, r)| r.rsplit_once(')')).map(|(n, _)| n.trim().to_string()).unwrap_or_default();
            Some(Plan { guid, name, active: line.trim_end().ends_with('*') })
        })
        .collect()
}

#[tauri::command]
pub async fn power_plans() -> Vec<Plan> {
    tauri::async_runtime::spawn_blocking(|| parse_list(&crate::util::run_out("powercfg", &["/list"]))).await.unwrap_or_default()
}

#[tauri::command]
pub async fn power_plan_set(guid: String) -> Result<Vec<Plan>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let plans = parse_list(&crate::util::run_out("powercfg", &["/list"]));
        let g = guid.to_lowercase();
        if !plans.iter().any(|p| p.guid == g) {
            return Err("That power plan isn't on this PC.".into());
        }
        if !crate::util::run("powercfg", &["/setactive", &g]) {
            return Err("Windows didn't switch the power plan.".into());
        }
        Ok(parse_list(&crate::util::run_out("powercfg", &["/list"])))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize, Debug, Default)]
pub struct Hibernation {
    pub on: bool,
    /// Size of hiberfil.sys in bytes (0 when it's gone).
    pub size: u64,
}

fn hibernation_now() -> Hibernation {
    let drive = crate::util::env("SystemDrive");
    let drive = if drive.is_empty() { "C:".to_string() } else { drive };
    let size = std::fs::metadata(format!("{drive}\\hiberfil.sys")).map(|m| m.len()).unwrap_or(0);
    #[allow(unused_mut)]
    let mut on = size > 0;
    #[cfg(windows)]
    if let Ok(k) = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE).open_subkey(r"SYSTEM\CurrentControlSet\Control\Power") {
        if let Ok(v) = k.get_value::<u32, _>("HibernateEnabled") {
            on = v != 0;
        }
    }
    Hibernation { on, size }
}

#[tauri::command]
pub async fn hibernation() -> Hibernation {
    tauri::async_runtime::spawn_blocking(hibernation_now).await.unwrap_or_default()
}

/// Turn hibernation (and with it the hiberfil.sys file and Fast Startup) on or off.
#[tauri::command]
pub async fn hibernation_set(on: bool) -> Result<Hibernation, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if !crate::util::run("powercfg", &["/hibernate", if on { "on" } else { "off" }]) {
            return Err("Windows didn't change the hibernation setting.".into());
        }
        Ok(hibernation_now())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        let t = "\nExisting Power Schemes (* Active)\n-----------------------------------\nPower Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced) *\nPower Scheme GUID: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (High performance)\nPower Scheme GUID: a1841308-3541-4fab-bc81-f71556f20b4a  (Power saver)\n";
        let p = parse_list(t);
        assert_eq!(p.len(), 3);
        assert_eq!(p[0], Plan { guid: "381b4222-f694-41f0-9685-ff5bb260df2e".into(), name: "Balanced".into(), active: true });
        assert!(!p[1].active);
        // German labels, name with brackets inside
        let de = "GUID des Energieschemas: e9a42b02-d5df-448d-aa00-03f14749eb61  (Ultimative Leistung (Kopie)) *";
        assert_eq!(parse_list(de)[0].name, "Ultimative Leistung (Kopie)");
        assert!(parse_list("no plans here").is_empty());
        assert!(!is_guid("381b4222-f694-41f0-9685"));
    }
}
