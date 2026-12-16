//! Old downloads: big files in the Downloads folder that haven't been touched in months.
//! Only reads and lists. Never deletes or moves anything; the UI only opens Explorer on a file.

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const MIN_SIZE: u64 = 50 * 1024 * 1024;
pub const MIN_AGE_DAYS: u64 = 60;
const MAX_ITEMS: usize = 40;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct OldFile {
    pub path: String,
    pub name: String,
    pub size: u64,
    /// Last changed, seconds since 1970.
    pub modified: i64,
    /// "installer", "archive", "disk image", "video" or "file"
    pub kind: String,
}

#[derive(Serialize, Debug, Default)]
pub struct OldDownloads {
    pub folder: String,
    pub files: Vec<OldFile>,
    pub total: u64,
}

pub fn kind_of(name: &str) -> &'static str {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "exe" | "msi" | "msix" | "msixbundle" | "appx" => "installer",
        "zip" | "rar" | "7z" | "tar" | "gz" | "xz" => "archive",
        "iso" | "img" | "vhd" | "vhdx" => "disk image",
        "mp4" | "mkv" | "mov" | "avi" | "webm" => "video",
        _ => "file",
    }
}

fn downloads_folder() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        if let Ok(k) = winreg::RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders") {
            if let Ok(p) = k.get_value::<String, _>("{374DE290-123F-4565-9164-39C4925E467B}") {
                if Path::new(&p).is_dir() {
                    return Some(PathBuf::from(p));
                }
            }
        }
    }
    let home = crate::util::env("USERPROFILE");
    let home = if home.is_empty() { crate::util::env("HOME") } else { home };
    let p = Path::new(&home).join("Downloads");
    p.is_dir().then_some(p)
}

pub fn scan(folder: &Path, now: SystemTime) -> OldDownloads {
    let cutoff = now.checked_sub(Duration::from_secs(MIN_AGE_DAYS * 86400)).unwrap_or(SystemTime::UNIX_EPOCH);
    let mut files: Vec<OldFile> = walkdir::WalkDir::new(folder)
        .follow_links(false)
        .max_depth(4)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file()) // links and junctions are skipped
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            let modified = m.modified().ok()?;
            if m.len() < MIN_SIZE || modified > cutoff {
                return None;
            }
            let name = e.file_name().to_string_lossy().to_string();
            Some(OldFile {
                path: e.path().to_string_lossy().to_string(),
                kind: kind_of(&name).into(),
                name,
                size: m.len(),
                modified: modified.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0),
            })
        })
        .collect();
    files.sort_by(|a, b| b.size.cmp(&a.size));
    let total = files.iter().map(|f| f.size).sum();
    files.truncate(MAX_ITEMS);
    OldDownloads { folder: folder.to_string_lossy().to_string(), files, total }
}

#[tauri::command]
pub async fn old_downloads() -> Option<OldDownloads> {
    tauri::async_runtime::spawn_blocking(|| downloads_folder().map(|f| scan(&f, SystemTime::now()))).await.ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind_of("Setup.EXE"), "installer");
        assert_eq!(kind_of("win11.iso"), "disk image");
        assert_eq!(kind_of("photos.7z"), "archive");
        assert_eq!(kind_of("notes"), "file");
    }

    #[test]
    fn finds_only_big_old_files() {
        let dir = std::env::temp_dir().join(format!("telemetry-dl-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("sub"));
        let big = vec![0u8; (MIN_SIZE + 1) as usize];
        std::fs::write(dir.join("old-setup.exe"), &big).unwrap();
        std::fs::write(dir.join("sub").join("small.zip"), b"tiny").unwrap();
        // Pretend "now" is a year ahead so the files count as old.
        let later = SystemTime::now() + Duration::from_secs(365 * 86400);
        let r = scan(&dir, later);
        assert_eq!(r.files.len(), 1);
        assert_eq!(r.files[0].kind, "installer");
        assert_eq!(r.total, MIN_SIZE + 1);
        // And with the real "now" they're too new.
        assert!(scan(&dir, SystemTime::now()).files.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
