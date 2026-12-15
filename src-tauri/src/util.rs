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
