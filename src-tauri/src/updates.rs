//! App updates through winget, Windows' own package manager.
//!
//! Safety rules for this file:
//! - Only packages winget itself says have an update can be updated, and only by id.
//! - Nothing is ever uninstalled here, and winget runs hidden with its own
//!   silent-install switches.

use serde::Serialize;
use std::process::Command;
use std::sync::Mutex;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Update {
    pub name: String,
    pub id: String,
    pub version: String,
    pub available: String,
    pub source: String,
}

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

/// Run winget hidden. Returns (exit code, output) or None if winget isn't installed.
fn winget(args: &[&str]) -> Option<(i32, String)> {
    let mut cmd = Command::new("winget.exe");
    cmd.args(args);
    let out = hidden(&mut cmd).output().ok()?;
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Some((out.status.code().unwrap_or(-1), text))
}

/// Read the first table winget prints (Name, Id, Version, Available, Source).
pub fn parse_upgrades(text: &str) -> Vec<Update> {
    // winget redraws a spinner with carriage returns: keep only what each line ends up showing.
    let raw: Vec<String> = text.split('\n').map(|l| l.trim_end_matches('\r').rsplit('\r').next().unwrap_or("").to_string()).collect();
    // The header is the line right above a line made only of dashes.
    let Some(sep) = raw.iter().position(|l| l.trim().len() >= 10 && l.trim().chars().all(|c| c == '-')) else { return vec![] };
    if sep == 0 {
        return vec![];
    }
    let header: Vec<char> = raw[sep - 1].chars().collect();
    let mut starts = Vec::new();
    for i in 0..header.len() {
        if header[i] != ' ' && (i == 0 || header[i - 1] == ' ') {
            starts.push(i);
        }
    }
    if starts.len() < 4 {
        return vec![];
    }
    let field = |chars: &[char], k: usize| -> String {
        let a = starts[k].min(chars.len());
        let b = if k + 1 < starts.len() { starts[k + 1].min(chars.len()) } else { chars.len() };
        chars[a..b].iter().collect::<String>().trim().to_string()
    };
    let mut out = Vec::new();
    for line in raw.iter().skip(sep + 1) {
        let chars: Vec<char> = line.trim_end().chars().collect();
        if chars.len() <= starts[3] {
            break; // blank line or the "N upgrades available" footer
        }
        let u = Update {
            name: field(&chars, 0),
            id: field(&chars, 1),
            version: field(&chars, 2),
            available: field(&chars, 3),
            source: if starts.len() > 4 { field(&chars, 4) } else { String::new() },
        };
        if u.id.is_empty() || u.id.contains(' ') || u.available.is_empty() {
            break;
        }
        out.push(u);
    }
    out
}

/// Full package ids from `winget export`, used to fix ids winget shortened with "…".
fn full_ids() -> Vec<String> {
    let file = std::env::temp_dir().join(format!("telemetry-winget-{}.json", std::process::id()));
    let f = file.to_string_lossy().to_string();
    let _ = winget(&["export", "-o", &f, "--accept-source-agreements", "--disable-interactivity"]);
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let _ = std::fs::remove_file(&file);
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let mut ids = Vec::new();
    for src in v["Sources"].as_array().cloned().unwrap_or_default() {
        for p in src["Packages"].as_array().cloned().unwrap_or_default() {
            if let Some(id) = p["PackageIdentifier"].as_str() {
                ids.push(id.to_string());
            }
        }
    }
    ids
}

/// Replace a shortened id ("Microsoft.VisualStudio.2022.Comm…") with the one full id it can be.
pub fn fix_id(id: &str, all: &[String]) -> Option<String> {
    let short = id.strip_suffix('\u{2026}')?;
    let hits: Vec<&String> = all.iter().filter(|x| x.starts_with(short)).collect();
    if hits.len() == 1 {
        Some(hits[0].clone())
    } else {
        None
    }
}

fn last_list() -> &'static Mutex<Vec<Update>> {
    static L: Mutex<Vec<Update>> = Mutex::new(Vec::new());
    &L
}

fn list() -> Result<Vec<Update>, String> {
    let (_, text) = winget(&["upgrade", "--accept-source-agreements", "--disable-interactivity"])
        .ok_or("winget isn't on this PC. Install \"App Installer\" from the Microsoft Store to use this page.")?;
    let mut ups = parse_upgrades(&text);
    if ups.iter().any(|u| u.id.ends_with('\u{2026}')) {
        let all = full_ids();
        for u in ups.iter_mut() {
            if let Some(full) = fix_id(&u.id, &all) {
                u.id = full;
            }
        }
    }
    *last_list().lock().unwrap_or_else(|e| e.into_inner()) = ups.clone();
    Ok(ups)
}

#[tauri::command]
pub async fn updates_list() -> Result<Vec<Update>, String> {
    tauri::async_runtime::spawn_blocking(list).await.map_err(|e| e.to_string())?
}

#[derive(Serialize)]
pub struct UpdateResult {
    pub ok: bool,
    pub message: String,
}

/// Turn winget's exit code into plain words.
fn explain(code: i32, text: &str) -> String {
    let lower = text.to_lowercase();
    let c = code as u32;
    match c {
        0x8A15_002B => "Already up to date.".into(),
        0x8A15_0101 => "The app is open. Close it and try again.".into(),
        0x8A15_0102 => "Another install is running. Wait for it to finish and try again.".into(),
        0x8A15_0109 => "Updated. Restart your PC to finish.".into(),
        0x8A15_0011 => "The download didn't match what was expected, so it was not installed. Try again later.".into(),
        _ if lower.contains("in use") || lower.contains("is running") => "The app is open. Close it and try again.".into(),
        _ if lower.contains("download") => "Couldn't download the update. Check your internet and try again.".into(),
        _ => format!("The update didn't finish (code 0x{c:08X}). You can update it from the app itself."),
    }
}

fn run_update(id: &str) -> Result<UpdateResult, String> {
    let known = last_list().lock().unwrap_or_else(|e| e.into_inner()).iter().any(|u| u.id == id);
    if !known || id.ends_with('\u{2026}') {
        return Err("That update isn't in the list anymore. Press Check again.".into());
    }
    let (code, text) = winget(&[
        "upgrade", "--id", id, "--exact", "--silent", "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity",
    ])
    .ok_or("winget isn't on this PC.")?;
    if code == 0 {
        let msg = if text.to_lowercase().contains("restart") { "Updated. Restart your PC to finish." } else { "Updated" };
        return Ok(UpdateResult { ok: true, message: msg.into() });
    }
    Ok(UpdateResult { ok: false, message: explain(code, &text) })
}

#[tauri::command]
pub async fn update_app(id: String) -> Result<UpdateResult, String> {
    tauri::async_runtime::spawn_blocking(move || run_update(&id)).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "   - \r   \\ \r   | \r\r\nName                                   Id                                Version        Available      Source\r\n-----------------------------------------------------------------------------------------------------------\r\nDiscord                                Discord.Discord                   1.0.9170       1.0.9175       winget\r\nMicrosoft Visual Studio Code (User)    Microsoft.VisualStudio.Code       1.106.0        1.107.0        winget\r\n7-Zip 24.09 (x64)                      7zip.7zip                         24.09          25.01          winget\r\nMicrosoft Visual Studio Community 2022 Microsoft.VisualStudio.2022.Comm\u{2026} 17.12.3        17.14.5        winget\r\n4 upgrades available.\r\n\r\nThe following packages have an upgrade available, but require explicit targeting for upgrade:\r\nName     Id            Version  Available Source\r\n-------------------------------------------------\r\nPinned   Some.Pinned   1.0      2.0       winget\r\n";

    #[test]
    fn parses_table() {
        let u = parse_upgrades(SAMPLE);
        assert_eq!(u.len(), 4, "{u:?}");
        assert_eq!(u[0], Update { name: "Discord".into(), id: "Discord.Discord".into(), version: "1.0.9170".into(), available: "1.0.9175".into(), source: "winget".into() });
        assert_eq!(u[1].name, "Microsoft Visual Studio Code (User)");
        assert_eq!(u[2].id, "7zip.7zip");
        assert_eq!(u[3].id, "Microsoft.VisualStudio.2022.Comm\u{2026}");
        assert_eq!(u[3].available, "17.14.5");
    }

    #[test]
    fn nothing_to_update() {
        assert!(parse_upgrades("No installed package found matching input criteria.\r\n").is_empty());
        assert!(parse_upgrades("").is_empty());
    }

    #[test]
    fn fixes_short_ids() {
        let all = vec!["Microsoft.VisualStudio.2022.Community".to_string(), "Microsoft.VisualStudio.2022.BuildTools".to_string()];
        assert_eq!(fix_id("Microsoft.VisualStudio.2022.Comm\u{2026}", &all).as_deref(), Some("Microsoft.VisualStudio.2022.Community"));
        assert_eq!(fix_id("Microsoft.VisualStudio.2022.\u{2026}", &all), None);
        assert_eq!(fix_id("Discord.Discord", &all), None);
    }
}
