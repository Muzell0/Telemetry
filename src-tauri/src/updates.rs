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
    let mut cmd = Command::new(crate::util::sys_exe("winget.exe"));
    cmd.args(args);
    let out = hidden(&mut cmd).output().ok()?;
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Some((out.status.code().unwrap_or(-1), text))
}

/// Columns a character takes up in a console: 2 for wide East Asian characters.
fn width(c: char) -> usize {
    let u = c as u32;
    let wide = matches!(u,
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xA000..=0xA4CF
        | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1F64F
        | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD);
    if wide { 2 } else { 1 }
}

/// Read the first table winget prints (Name, Id, Version, Available, Source).
/// None means there was no table at all (winget failed or said something else).
pub fn parse_upgrades(text: &str) -> Option<Vec<Update>> {
    // winget redraws a spinner with carriage returns: keep only what each line ends up showing.
    let raw: Vec<String> = text.split('\n').map(|l| l.trim_end_matches('\r').rsplit('\r').next().unwrap_or("").to_string()).collect();
    // The header is the line right above a line made only of dashes.
    let sep = raw.iter().position(|l| l.trim().len() >= 10 && l.trim().chars().all(|c| c == '-'))?;
    if sep == 0 {
        return None;
    }
    // Column starts in display columns, the same unit the rows are sliced by below
    // (Chinese, Japanese and Korean headers take 2 columns per character).
    let mut starts = Vec::new();
    let (mut col, mut prev_space) = (0usize, true);
    for c in raw[sep - 1].chars() {
        if c != ' ' && prev_space {
            starts.push(col);
        }
        prev_space = c == ' ';
        col += width(c);
    }
    if starts.len() < 4 {
        return None;
    }
    // winget pads columns by how wide text looks on screen, so slice by display column.
    let field = |line: &str, k: usize| -> String {
        let (a, b) = (starts[k], starts.get(k + 1).copied().unwrap_or(usize::MAX));
        let mut col = 0;
        let mut out = String::new();
        for c in line.chars() {
            if col >= a && col < b {
                out.push(c);
            }
            col += width(c);
        }
        out.trim().to_string()
    };
    let mut out = Vec::new();
    for line in raw.iter().skip(sep + 1) {
        let line = line.trim_end();
        if line.chars().map(width).sum::<usize>() <= starts[3] {
            break; // blank line or the "N upgrades available" footer
        }
        let u = Update {
            name: field(line, 0),
            id: field(line, 1),
            version: field(line, 2),
            available: field(line, 3),
            source: if starts.len() > 4 { field(line, 4) } else { String::new() },
        };
        if u.id.is_empty() || u.id.contains(' ') || u.available.is_empty() {
            continue; // one odd row shouldn't hide the rest
        }
        out.push(u);
    }
    Some(out)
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

/// winget's way of saying there's nothing to update (it can exit with a non-zero code for this).
fn nothing_to_update(text: &str) -> bool {
    let t = text.to_lowercase();
    t.contains("no installed package found matching") || t.contains("no available upgrade") || t.contains("no applicable upgrade")
}

fn last_list() -> &'static Mutex<Vec<Update>> {
    static L: Mutex<Vec<Update>> = Mutex::new(Vec::new());
    &L
}

fn list() -> Result<Vec<Update>, String> {
    let (code, text) = winget(&["upgrade", "--accept-source-agreements", "--disable-interactivity"])
        .ok_or("winget isn't on this PC. Install \"App Installer\" from the Microsoft Store to use this page.")?;
    let mut ups = match parse_upgrades(&text) {
        Some(u) => u,
        None if code == 0 || nothing_to_update(&text) => vec![],
        None => return Err("Couldn't get the list of updates from winget. Check your internet and try again.".into()),
    };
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

const OTHER_ACCOUNT: &str = "Telemetry was opened with another account's admin password, so App updates would check that account's apps, not yours. Open Telemetry from your own account to update your apps.";

#[tauri::command]
pub async fn updates_list() -> Result<Vec<Update>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        // winget is per account: under another account's password it would list and update
        // that account's apps, not the ones of the person at the screen.
        if !crate::util::same_user() {
            return Err(OTHER_ACCOUNT.to_string());
        }
        list()
    })
    .await
    .map_err(|e| e.to_string())?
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
        0x8A15_0008 => "Couldn't download the update. Check your internet and try again.".into(),
        _ if lower.contains("download failed") || lower.contains("failed to download") => "Couldn't download the update. Check your internet and try again.".into(),
        _ if lower.contains("installer failed") => "The app's installer stopped with an error. Try again, or update it from the app itself.".into(),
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
    // winget can only install one thing at a time, so updates wait their turn here.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    tauri::async_runtime::spawn_blocking(move || {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        if !crate::util::same_user() {
            return Err(OTHER_ACCOUNT.to_string());
        }
        run_update(&id)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "   - \r   \\ \r   | \r\r\nName                                   Id                                Version        Available      Source\r\n-----------------------------------------------------------------------------------------------------------\r\nDiscord                                Discord.Discord                   1.0.9170       1.0.9175       winget\r\nMicrosoft Visual Studio Code (User)    Microsoft.VisualStudio.Code       1.106.0        1.107.0        winget\r\n7-Zip 24.09 (x64)                      7zip.7zip                         24.09          25.01          winget\r\nMicrosoft Visual Studio Community 2022 Microsoft.VisualStudio.2022.Comm\u{2026} 17.12.3        17.14.5        winget\r\n4 upgrades available.\r\n\r\nThe following packages have an upgrade available, but require explicit targeting for upgrade:\r\nName     Id            Version  Available Source\r\n-------------------------------------------------\r\nPinned   Some.Pinned   1.0      2.0       winget\r\n";

    #[test]
    fn parses_table() {
        let u = parse_upgrades(SAMPLE).unwrap();
        assert_eq!(u.len(), 4, "{u:?}");
        assert_eq!(u[0], Update { name: "Discord".into(), id: "Discord.Discord".into(), version: "1.0.9170".into(), available: "1.0.9175".into(), source: "winget".into() });
        assert_eq!(u[1].name, "Microsoft Visual Studio Code (User)");
        assert_eq!(u[2].id, "7zip.7zip");
        assert_eq!(u[3].id, "Microsoft.VisualStudio.2022.Comm\u{2026}");
        assert_eq!(u[3].available, "17.14.5");
    }

    #[test]
    fn no_table() {
        assert!(parse_upgrades("No installed package found matching input criteria.\r\n").is_none());
        assert!(parse_upgrades("Failed when searching source: winget\r\nAn unexpected error occurred while executing the command:\r\n0x8a15000f\r\n").is_none());
        assert!(parse_upgrades("").is_none());
        assert!(nothing_to_update("No installed package found matching input criteria."));
        assert!(!nothing_to_update("Failed when searching source: winget"));
    }

    #[test]
    fn wide_names_and_odd_rows() {
        // A Chinese name is 4 characters but 8 columns wide; winget pads by columns.
        let t = "Name         Id              Version Available Source\r\n\
-----------------------------------------------------------\r\n\
\u{5FAE}\u{4FE1}\u{8F93}\u{5165}     Tencent.WeType  1.0     1.1       winget\r\n\
Broken row without columns that are right ok\r\n\
Discord      Discord.Discord 1.0     1.2       winget\r\n\
2 upgrades available.\r\n";
        let u = parse_upgrades(t).unwrap();
        assert_eq!(u.len(), 2, "{u:?}");
        assert_eq!(u[0].id, "Tencent.WeType");
        assert_eq!(u[0].available, "1.1");
        assert_eq!(u[1].id, "Discord.Discord");
    }

    #[test]
    fn wide_header() {
        // A Chinese Windows header: each word is 2 characters but 4 columns wide.
        let t = "名称         ID                       版本    可用    源\r\n\
                 -----------------------------------------------------------\r\n\
                 Discord      Discord.Discord          1.0.1   1.0.2   winget\r\n";
        let u = parse_upgrades(t).unwrap();
        assert_eq!(u.len(), 1, "{u:?}");
        assert_eq!(u[0].id, "Discord.Discord");
        assert_eq!(u[0].version, "1.0.1");
        assert_eq!(u[0].available, "1.0.2");
    }

    #[test]
    fn explains_failures() {
        let installer = "Found Discord [Discord.Discord]\nDownloading https://example.com/setup.exe\nSuccessfully verified installer hash\nInstaller failed with exit code: 1603";
        assert!(explain(0x8A15_0101u32 as i32, "").contains("open"));
        assert!(explain(-1, installer).contains("installer stopped"));
        assert!(!explain(-1, installer).contains("internet"));
        assert!(explain(-1, "Download failed").contains("internet"));
    }

    #[test]
    fn fixes_short_ids() {
        let all = vec!["Microsoft.VisualStudio.2022.Community".to_string(), "Microsoft.VisualStudio.2022.BuildTools".to_string()];
        assert_eq!(fix_id("Microsoft.VisualStudio.2022.Comm\u{2026}", &all).as_deref(), Some("Microsoft.VisualStudio.2022.Community"));
        assert_eq!(fix_id("Microsoft.VisualStudio.2022.\u{2026}", &all), None);
        assert_eq!(fix_id("Discord.Discord", &all), None);
    }
}
