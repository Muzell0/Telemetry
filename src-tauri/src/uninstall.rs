//! Uninstall: a BCU-style list of installed programs with a leftover sweep.
//!
//! Safety rules for this file:
//! - The registry is only ever READ here. Nothing in this app writes to or deletes
//!   registry keys. The program's own uninstaller removes its own entry.
//! - A program is uninstalled only by running its own uninstaller, after the user confirms.
//! - The leftover sweep only removes the program's InstallLocation folder, only after
//!   the program is gone from the installed list, only after the user saw every path,
//!   and never a shared or system folder (see `folder_problem`).

use crate::util::{env, remove_path, size_of};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::Emitter;

#[derive(Serialize, Clone)]
pub struct Program {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    /// YYYY-MM-DD, or empty when the program didn't record it
    pub installed: String,
    pub location: String,
    /// Size the program reported when it installed (bytes, often missing or wrong)
    pub estimated: u64,
    /// "All users", "All users (32-bit)" or "Just you"
    pub scope: String,
    pub quiet: bool,
}

/// One raw uninstall entry, read fresh from the registry.
#[derive(Clone, Default)]
struct Raw {
    name: String,
    publisher: String,
    version: String,
    installed: String,
    location: String,
    estimated: u64,
    uninstall: String,
    quiet_uninstall: String,
    system_component: bool,
    has_parent: bool,
}

const UNINSTALL_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const UNINSTALL_KEY_32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

/// The three places Windows keeps the installed programs list.
const SOURCES: [(&str, &str); 3] = [("HKLM", "All users"), ("HKLM32", "All users (32-bit)"), ("HKCU", "Just you")];

#[cfg(windows)]
fn open_list(source: &str) -> Option<winreg::RegKey> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
    use winreg::RegKey;
    let (hive, path) = match source {
        "HKLM" => (HKEY_LOCAL_MACHINE, UNINSTALL_KEY),
        "HKLM32" => (HKEY_LOCAL_MACHINE, UNINSTALL_KEY_32),
        "HKCU" => (HKEY_CURRENT_USER, UNINSTALL_KEY),
        _ => return None,
    };
    // Read only. KEY_WOW64_64KEY makes sure we see the real 64-bit list.
    RegKey::predef(hive).open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY).ok()
}

#[cfg(windows)]
fn read_raw(list: &winreg::RegKey, sub: &str) -> Option<Raw> {
    use winreg::enums::{KEY_READ, KEY_WOW64_64KEY};
    let k = list.open_subkey_with_flags(sub, KEY_READ | KEY_WOW64_64KEY).ok()?;
    let s = |n: &str| k.get_value::<String, _>(n).map(|v| v.trim().to_string()).unwrap_or_default();
    let n = |n: &str| -> Option<u64> {
        k.get_value::<u32, _>(n).ok().map(|v| v as u64).or_else(|| k.get_value::<String, _>(n).ok().and_then(|v| v.trim().parse().ok()))
    };
    let date = s("InstallDate");
    let installed = if date.len() == 8 && date.chars().all(|c| c.is_ascii_digit()) {
        format!("{}-{}-{}", &date[0..4], &date[4..6], &date[6..8])
    } else {
        String::new()
    };
    Some(Raw {
        name: s("DisplayName"),
        publisher: s("Publisher"),
        version: s("DisplayVersion"),
        installed,
        location: clean_location(&s("InstallLocation")),
        estimated: n("EstimatedSize").unwrap_or(0) * 1024, // stored in KB
        uninstall: s("UninstallString"),
        quiet_uninstall: s("QuietUninstallString"),
        system_component: n("SystemComponent").unwrap_or(0) == 1,
        has_parent: !s("ParentKeyName").is_empty(),
    })
}

#[cfg(not(windows))]
fn read_by_id(_id: &str) -> Option<Raw> {
    None
}

#[cfg(windows)]
fn read_by_id(id: &str) -> Option<Raw> {
    let (source, sub) = id.split_once('|')?;
    read_raw(&open_list(source)?, sub)
}

fn clean_location(s: &str) -> String {
    let t = s.trim().trim_matches('"').trim();
    let t = t.trim_end_matches(['\\', '/']);
    // "C:" alone would mean a whole drive; keep it so the safety check can reject it.
    t.to_string()
}

fn listed(r: &Raw) -> bool {
    !r.name.is_empty() && !r.uninstall.is_empty() && !r.system_component && !r.has_parent
}

/// Every folder that any entry in the installed list still points at: its InstallLocation
/// and the folder of its uninstaller, for every entry except `except`. Not filtered and not
/// deduplicated like the visible list: hidden components, child entries and duplicates may
/// still live in a folder, so they count too.
#[cfg(windows)]
fn all_locations(except: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (source, _) in SOURCES {
        let Some(list) = open_list(source) else { continue };
        for sub in list.enum_keys().filter_map(|k| k.ok()) {
            if format!("{source}|{sub}") == except {
                continue;
            }
            let Some(r) = read_raw(&list, &sub) else { continue };
            if !r.location.is_empty() {
                out.push(r.location.clone());
            }
            for cmd in [&r.uninstall, &r.quiet_uninstall] {
                let Some((exe, _)) = split_command(&expand(cmd)) else { continue };
                if let Some(dir) = Path::new(&exe).parent() {
                    let d = dir.to_string_lossy().to_string();
                    if d.contains('\\') {
                        out.push(clean_location(&d));
                    }
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(not(windows))]
fn all_locations(_except: &str) -> Vec<String> {
    Vec::new()
}

#[cfg(not(windows))]
fn all_programs() -> Vec<Program> {
    Vec::new()
}

#[cfg(windows)]
fn all_programs() -> Vec<Program> {
    let mut out: Vec<Program> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (source, scope) in SOURCES {
        let Some(list) = open_list(source) else { continue };
        for sub in list.enum_keys().filter_map(|k| k.ok()) {
            let Some(r) = read_raw(&list, &sub) else { continue };
            if !listed(&r) {
                continue;
            }
            let key = format!("{}|{}", r.name.to_lowercase(), r.version.to_lowercase());
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            out.push(Program {
                id: format!("{source}|{sub}"),
                name: r.name,
                publisher: r.publisher,
                version: r.version,
                installed: r.installed,
                location: r.location,
                estimated: r.estimated,
                scope: scope.to_string(),
                quiet: !r.quiet_uninstall.is_empty(),
            });
        }
    }
    out.sort_by_key(|p| p.name.to_lowercase());
    out
}

/// Installed programs from the three Uninstall lists in the registry.
#[tauri::command]
pub async fn programs() -> Vec<Program> {
    tauri::async_runtime::spawn_blocking(all_programs).await.unwrap_or_default()
}

#[derive(Serialize, Clone)]
struct SizeEvent {
    id: String,
    size: u64,
}

/// Measure each program's install folder on disk and stream the results as
/// "program-size" events. Folders that fail the safety check are not measured.
#[tauri::command]
pub async fn program_sizes(app: tauri::AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let list = all_programs();
        let jobs: Vec<(String, String)> = list
            .into_iter()
            .filter(|p| !p.location.is_empty() && folder_problem(&p.location, &[]).is_none())
            .map(|p| (p.id, p.location))
            .collect();
        let chunk = jobs.len().div_ceil(4).max(1);
        std::thread::scope(|s| {
            for part in jobs.chunks(chunk) {
                let app = app.clone();
                s.spawn(move || {
                    for (id, loc) in part {
                        let size = size_of(Path::new(loc));
                        let _ = app.emit("program-size", SizeEvent { id: id.clone(), size });
                    }
                });
            }
        });
    })
    .await
    .map_err(|e| e.to_string())
}

/* ---------- safety check for install folders ---------- */

fn norm(p: &str) -> String {
    p.trim().trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase()
}

/// Folders that must never be measured as one program or swept, and none of
/// their parent folders either.
fn protected() -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for k in [
        "SystemRoot", "windir", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "CommonProgramFiles",
        "CommonProgramFiles(x86)", "CommonProgramW6432", "ProgramData", "ALLUSERSPROFILE", "PUBLIC", "USERPROFILE",
        "APPDATA", "LOCALAPPDATA", "OneDrive", "TEMP", "TMP",
    ] {
        let val = env(k);
        if !val.is_empty() {
            v.push(norm(&val));
        }
    }
    let home = env("USERPROFILE");
    if !home.is_empty() {
        for sub in ["AppData", r"AppData\LocalLow", r"AppData\Local\Programs", r"AppData\Local\Temp", "Documents", "Desktop", "Downloads", "Pictures", "Music", "Videos", "Saved Games"] {
            v.push(norm(&format!("{home}\\{sub}")));
        }
    }
    let local = env("LOCALAPPDATA");
    if !local.is_empty() {
        v.push(norm(&format!("{local}\\Microsoft")));
    }
    let roaming = env("APPDATA");
    if !roaming.is_empty() {
        v.push(norm(&format!("{roaming}\\Microsoft")));
    }
    for pf in ["ProgramFiles", "ProgramFiles(x86)"] {
        let val = env(pf);
        if !val.is_empty() {
            for sub in ["WindowsApps", "Common Files", "Microsoft", "Windows Defender", "Windows NT", "dotnet"] {
                v.push(norm(&format!("{val}\\{sub}")));
            }
        }
    }
    v
}

/// Why a folder can't be swept (or measured), or None when it's fine.
/// `others` are install folders of programs that are still installed.
fn folder_problem(folder: &str, others: &[String]) -> Option<String> {
    let f = norm(folder);
    let b = f.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return Some("It isn't a normal folder path.".into());
    }
    if f.contains("..") || f.contains('%') || f.contains('*') || f.contains('?') {
        return Some("It isn't a normal folder path.".into());
    }
    let inside = |child: &str, parent: &str| child.starts_with(&format!("{parent}\\"));
    for p in protected() {
        if f == p || inside(&p, &f) {
            return Some("It's a Windows or shared folder.".into());
        }
    }
    let windows = norm(&env("SystemRoot"));
    if !windows.is_empty() && inside(&f, &windows) {
        return Some("It's inside the Windows folder.".into());
    }
    // A folder right under C:\Users is someone's whole profile.
    let users = format!("{}:\\users", &f[..1]);
    if f == users || f.rsplit_once('\\').map(|(parent, _)| parent == users).unwrap_or(false) {
        return Some("It's a user's profile folder.".into());
    }
    // Anything in someone's personal folders, whoever's profile it is (Telemetry may be
    // running under another account's password, where env vars point at that account).
    if let Some(rest) = f.strip_prefix(&format!("{users}\\")) {
        if let Some((_, tail)) = rest.split_once('\\') {
            let top = tail.split('\\').next().unwrap_or("");
            const PERSONAL: [&str; 11] =
                ["documents", "desktop", "downloads", "pictures", "music", "videos", "saved games", "contacts", "favorites", "links", "searches"];
            if PERSONAL.contains(&top) || top.starts_with("onedrive") {
                return Some("It's inside someone's personal files.".into());
            }
        }
    }
    if let Ok(me) = std::env::current_exe() {
        let me = norm(&me.to_string_lossy());
        if inside(&me, &f) {
            return Some("Telemetry itself runs from there.".into());
        }
    }
    let shared = protected();
    for o in others {
        let o = norm(o);
        // An entry that points at a shared folder (C:\Program Files, System32 for msiexec)
        // says nothing about this folder; the protected list already covers those.
        if o.is_empty() || shared.contains(&o) || (!windows.is_empty() && (o == windows || inside(&o, &windows))) {
            continue;
        }
        if o == f || inside(&o, &f) {
            return Some("Another installed program uses this folder.".into());
        }
        if inside(&f, &o) {
            return Some("It's inside another installed program's folder.".into());
        }
    }
    None
}

/* ---------- running the program's own uninstaller ---------- */

/// Expand %VARS% in an uninstall command.
pub(crate) fn expand(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) if j > 0 && !env(&after[..j]).is_empty() => {
                out.push_str(&env(&after[..j]));
                rest = &after[j + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Split "C:\Path\uninst.exe" /S into the program and its arguments.
pub(crate) fn split_command(s: &str) -> Option<(String, String)> {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some((rest[..end].to_string(), rest[end + 1..].trim().to_string()));
    }
    let lower = s.to_ascii_lowercase();
    if let Some(i) = lower.find(".exe") {
        let end = i + 4;
        return Some((s[..end].to_string(), s[end..].trim().to_string()));
    }
    let mut it = s.splitn(2, ' ');
    Some((it.next()?.to_string(), it.next().unwrap_or("").trim().to_string()))
}

/// Find a {GUID} in an msiexec command.
fn msi_guid(args: &str) -> Option<String> {
    let start = args.find('{')?;
    let end = start + args[start..].find('}')?;
    let g = &args[start..=end];
    if g.len() == 38 && g[1..37].chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        Some(g.to_string())
    } else {
        None
    }
}

/// The program and arguments to run for this entry.
fn uninstall_command(r: &Raw) -> Result<(String, String), String> {
    let raw = if r.quiet_uninstall.is_empty() { &r.uninstall } else { &r.quiet_uninstall };
    let (exe, args) = split_command(&expand(raw)).ok_or("This program has no uninstall command.")?;
    let file = Path::new(&exe).file_name().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
    if file == "msiexec.exe" || file == "msiexec" {
        // MSI entries often say /I (which opens a repair screen). /X is uninstall.
        let guid = msi_guid(&args).ok_or("Could not read this program's Windows Installer ID.")?;
        let quiet = if r.quiet_uninstall.is_empty() { "" } else { " /qn /norestart" };
        return Ok((crate::util::sys_exe("msiexec.exe"), format!("/X{guid}{quiet}")));
    }
    // A bare name (rundll32.exe, ...) only ever means a Windows program. Never let Windows
    // search for it, because Telemetry's own folder would be searched first.
    let exe = if exe.contains('\\') || exe.contains('/') { exe } else { crate::util::sys_exe(&exe) };
    if !Path::new(&exe).exists() {
        return Err("This program's uninstaller is missing. Its folder may already be gone.".into());
    }
    Ok((exe, args))
}

/// What we remember between an uninstall and its leftover sweep.
struct Pending {
    id: String,
    name: String,
    location: String,
    previewed: bool,
}

static PENDING: Mutex<Vec<Pending>> = Mutex::new(Vec::new());
static UNINSTALLING: AtomicBool = AtomicBool::new(false);

#[derive(Serialize)]
pub struct UninstallResult {
    /// The uninstaller's exit code (some uninstallers hand off to a helper and exit right away)
    pub code: i32,
    /// True when the program is no longer in the installed list
    pub gone: bool,
    pub has_folder: bool,
}

fn still_listed(id: &str) -> bool {
    read_by_id(id).map(|r| listed(&r)).unwrap_or(false)
}

fn folder_exists(loc: &str) -> bool {
    !loc.is_empty() && std::fs::symlink_metadata(loc).map(|m| m.is_dir()).unwrap_or(false)
}

fn run_uninstall(id: String) -> Result<UninstallResult, String> {
    let r = read_by_id(&id).ok_or("This program is no longer in the installed list.")?;
    let (exe, args) = uninstall_command(&r)?;
    {
        let mut p = PENDING.lock().unwrap();
        p.retain(|x| x.id != id);
        p.push(Pending { id: id.clone(), name: r.name.clone(), location: r.location.clone(), previewed: false });
    }
    let mut cmd = std::process::Command::new(&exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Pass the arguments exactly as the program wrote them.
        cmd.raw_arg(&args);
    }
    #[cfg(not(windows))]
    {
        let _ = &args;
    }
    let status = cmd.status().map_err(|e| format!("Could not start the uninstaller: {e}"))?;
    // Give the uninstaller a few seconds to remove its own entry.
    let mut gone = !still_listed(&id);
    for _ in 0..10 {
        if gone {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        gone = !still_listed(&id);
    }
    Ok(UninstallResult { code: status.code().unwrap_or(-1), gone, has_folder: folder_exists(&r.location) })
}

/// Run a program's own uninstaller and wait for it to close.
#[tauri::command]
pub async fn uninstall(id: String) -> Result<UninstallResult, String> {
    if UNINSTALLING.swap(true, Ordering::SeqCst) {
        return Err("Another uninstall is still running. Finish that one first.".into());
    }
    let res = tauri::async_runtime::spawn_blocking(move || run_uninstall(id)).await;
    UNINSTALLING.store(false, Ordering::SeqCst);
    res.map_err(|e| e.to_string())?
}

/// Check again whether a program is gone (for uninstallers that finish in a helper window).
#[tauri::command]
pub async fn uninstall_check(id: String) -> UninstallResult {
    tauri::async_runtime::spawn_blocking(move || {
        let loc = PENDING.lock().unwrap().iter().find(|p| p.id == id).map(|p| p.location.clone()).unwrap_or_default();
        UninstallResult { code: 0, gone: !still_listed(&id), has_folder: folder_exists(&loc) }
    })
    .await
    .unwrap_or(UninstallResult { code: -1, gone: false, has_folder: false })
}

/* ---------- leftover sweep ---------- */

const MAX_PATHS: usize = 5000;

#[derive(Serialize)]
pub struct Leftovers {
    pub name: String,
    pub folder: String,
    pub size: u64,
    /// Every file and folder inside (up to 5000), so the user sees exactly what goes.
    pub paths: Vec<String>,
    pub total: u64,
    /// Set when the folder can't be swept, with the reason.
    pub blocked: Option<String>,
}

fn check_sweep(id: &str) -> Result<(String, String), String> {
    let (name, loc) = PENDING
        .lock()
        .unwrap()
        .iter()
        .find(|p| p.id == id)
        .map(|p| (p.name.clone(), p.location.clone()))
        .ok_or("Uninstall the program here first.")?;
    if still_listed(id) {
        return Err("The program still shows as installed, so its folder stays.".into());
    }
    if loc.is_empty() {
        return Err("This program didn't say where it was installed, so there is no folder to check.".into());
    }
    let meta = std::fs::symlink_metadata(&loc).map_err(|_| "Its install folder is already gone. Nothing left over.".to_string())?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err("Its install folder is a link, not a real folder, so it stays.".into());
    }
    Ok((name, loc))
}

/// Show what's left in the program's install folder after an uninstall.
#[tauri::command]
pub async fn leftovers(id: String) -> Result<Leftovers, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (name, loc) = check_sweep(&id)?;
        let others = all_locations(&id);
        let blocked = folder_problem(&loc, &others);
        let mut paths = Vec::new();
        let mut total = 0u64;
        for e in walkdir::WalkDir::new(&loc).follow_links(false).min_depth(1).into_iter().filter_map(|e| e.ok()) {
            total += 1;
            if paths.len() < MAX_PATHS {
                paths.push(e.path().to_string_lossy().to_string());
            }
        }
        let size = size_of(Path::new(&loc));
        if blocked.is_none() {
            if let Some(p) = PENDING.lock().unwrap().iter_mut().find(|p| p.id == id) {
                p.previewed = true;
            }
        }
        Ok(Leftovers { name, folder: loc, size, paths, total, blocked })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
pub struct SweepResult {
    pub freed: u64,
    /// True when some files were in use and stayed behind.
    pub some_left: bool,
}

/// Delete the program's leftover install folder. Only works after `leftovers`
/// showed it and every safety check still passes.
#[tauri::command]
pub async fn sweep(id: String) -> Result<SweepResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let previewed = PENDING.lock().unwrap().iter().any(|p| p.id == id && p.previewed);
        if !previewed {
            return Err("Look at the leftovers first.".to_string());
        }
        let (_, loc) = check_sweep(&id)?;
        let others = all_locations(&id);
        if let Some(why) = folder_problem(&loc, &others) {
            return Err(format!("This folder can't be removed. {why}"));
        }
        let path = PathBuf::from(&loc);
        let before = size_of(&path);
        remove_path(&path);
        let after = size_of(&path);
        PENDING.lock().unwrap().retain(|p| p.id != id);
        Ok(SweepResult { freed: before.saturating_sub(after), some_left: path.exists() })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_commands() {
        assert_eq!(split_command(r#""C:\Program Files\App\unins000.exe" /SILENT"#), Some((r"C:\Program Files\App\unins000.exe".into(), "/SILENT".into())));
        assert_eq!(split_command(r"C:\Program Files\App\uninstall.exe /S"), Some((r"C:\Program Files\App\uninstall.exe".into(), "/S".into())));
        assert_eq!(split_command("MsiExec.exe /I{11111111-2222-3333-4444-555555555555}").unwrap().0, "MsiExec.exe");
    }

    #[test]
    fn msi_becomes_x() {
        let r = Raw { uninstall: "MsiExec.exe /I{11111111-2222-3333-4444-555555555555}".into(), ..Default::default() };
        assert_eq!(uninstall_command(&r).unwrap(), ("msiexec.exe".into(), "/X{11111111-2222-3333-4444-555555555555}".into()));
    }

    #[test]
    fn rejects_bad_folders() {
        assert!(folder_problem("C:", &[]).is_some());
        assert!(folder_problem(r"C:\", &[]).is_some());
        assert!(folder_problem(r"C:\Users", &[]).is_some());
        assert!(folder_problem(r"C:\Users\someone", &[]).is_some());
        assert!(folder_problem(r"C:\Tools\..\Windows", &[]).is_some());
        assert!(folder_problem(r"C:\Vendor", &[r"C:\Vendor\OtherApp".into()]).is_some());
        assert!(folder_problem(r"C:\Vendor\Plugin", &[r"C:\Vendor".into()]).is_some());
        assert!(folder_problem(r"D:\Games\SomeGame", &[r"D:\Games\Other".into()]).is_none());
        // Personal folders of any profile, and folders inside them.
        assert!(folder_problem(r"C:\Users\kid\Documents\SomeApp", &[]).is_some());
        assert!(folder_problem(r"C:\Users\kid\OneDrive - School\Tool", &[]).is_some());
        assert!(folder_problem(r"C:\Users\kid\AppData\Local\SomeApp", &[]).is_none());
        // Another entry still living in the folder blocks it.
        assert!(folder_problem(r"C:\Tools\App", &[r"C:\Tools\App\Plugin".into()]).is_some());
    }
}
