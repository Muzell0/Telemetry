use std::path::Path;
use std::process::Command;

/// Hide the console window when we start helper processes.
fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

/// Run a PowerShell script and return its standard output (UTF-8).
pub fn ps(script: &str) -> String {
    let full = format!(
        "[Console]::OutputEncoding = [Text.Encoding]::UTF8; $ErrorActionPreference = 'SilentlyContinue'; {script}"
    );
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &full]);
    hidden(&mut cmd)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Run a program with arguments, hidden, and wait for it. Returns true on exit code 0.
pub fn run(program: &str, args: &[&str]) -> bool {
    let mut cmd = Command::new(program);
    cmd.args(args);
    hidden(&mut cmd).status().map(|s| s.success()).unwrap_or(false)
}

/// Run a program and capture its output.
pub fn run_out(program: &str, args: &[&str]) -> String {
    let mut cmd = Command::new(program);
    cmd.args(args);
    hidden(&mut cmd)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default()
}

pub fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_default()
}

/// Total size of a file or folder. Never follows junctions or symlinks.
pub fn size_of(p: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(p) else { return 0 };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    walkdir::WalkDir::new(p)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| e.metadata().map(|m| m.len()).unwrap_or(0))
        .sum()
}

/// Delete a file or folder. Junctions and symlinks are removed as links, never followed.
pub fn remove_path(p: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(p) else { return };
    let ft = meta.file_type();
    if ft.is_symlink() {
        if std::fs::remove_dir(p).is_err() {
            let _ = std::fs::remove_file(p);
        }
    } else if ft.is_dir() {
        let _ = std::fs::remove_dir_all(p);
        // remove_dir_all stops at the first locked file; sweep what's left
        if p.exists() {
            clear_inside(p);
            let _ = std::fs::remove_dir(p);
        }
    } else {
        let _ = std::fs::remove_file(p);
    }
}

/// Delete everything inside a folder but keep the folder. Skips anything in use.
pub fn clear_inside(p: &Path) {
    let Ok(entries) = std::fs::read_dir(p) else { return };
    for e in entries.filter_map(|e| e.ok()) {
        remove_path(&e.path());
    }
}

/// (free, total) bytes for a drive root like "C:\\".
pub fn disk_space(root: &str) -> (u64, u64) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) };
        if ok != 0 {
            return (free, total);
        }
    }
    let _ = root;
    (0, 0)
}

/// Names of running processes (lowercase, without .exe).
pub fn running_processes() -> Vec<String> {
    let out = run_out("tasklist.exe", &["/fo", "csv", "/nh"]);
    let mut names: Vec<String> = out
        .lines()
        .filter_map(|l| l.split("\",\"").next())
        .map(|s| s.trim_matches('"').to_lowercase())
        .map(|s| s.strip_suffix(".exe").map(|x| x.to_string()).unwrap_or(s))
        .filter(|s| !s.is_empty())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Quote text for a PowerShell single-quoted string ('it''s').
/// PowerShell also treats curly quotes as single quotes, so those get doubled too.
pub fn psq(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            out.push(c);
        }
        out.push(c);
    }
    out.push('\'');
    out
}

/// False when Telemetry was opened with a different account's admin password (a standard
/// user typing a parent's password at the UAC prompt). Then "your" settings, the current-user
/// registry and AppData all belong to that other account, not the person at the screen.
/// Checked by comparing our account with the owner of File Explorer in this session.
pub fn same_user() -> bool {
    static SAME: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SAME.get_or_init(|| {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let Ok(mut sys) = System::new() else { return true };
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_user(UpdateKind::Always));
        let Some(me) = sys.process(sysinfo::Pid::from_u32(std::process::id())) else { return true };
        let (my_user, my_session) = (me.user_id().cloned(), me.session_id());
        let shells: Vec<_> = sys
            .processes()
            .values()
            .filter(|p| p.name().to_string_lossy().eq_ignore_ascii_case("explorer.exe") && p.session_id() == my_session)
            .collect();
        // No Explorer to compare with, or owners we can't read: don't block anything.
        if shells.is_empty() || my_user.is_none() || shells.iter().all(|p| p.user_id().is_none()) {
            return true;
        }
        shells.iter().any(|p| p.user_id().cloned() == my_user)
    })
}

pub const OTHER_USER: &str = "Telemetry was opened with another account's admin password, so this would change that account's settings, not yours. Sign in to that account to change its settings, or ask for your own account to be made an admin.";

#[tauri::command]
pub async fn account_check() -> bool {
    tauri::async_runtime::spawn_blocking(same_user).await.unwrap_or(true)
}
