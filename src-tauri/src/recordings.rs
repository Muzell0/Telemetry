//! Recordings: game clips and screen recordings in the Videos folder (Medal, NVIDIA,
//! Xbox Game Bar, AMD ReLive, OBS, Outplayed) and C:\Medal, grouped by the app that made them.
//! Only reads and lists. Never deletes or moves anything; the UI only opens Explorer.

use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const MAX_CLIPS: usize = 25;
const VIDEO: &[&str] = &["mp4", "mkv", "mov", "webm", "flv", "avi", "ts", "m4v", "wmv"];

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Source {
    /// Who made them: "Medal", "Xbox Game Bar", or a folder name.
    pub name: String,
    pub path: String,
    pub size: u64,
    pub count: u32,
    /// Oldest clip, seconds since 1970.
    pub oldest: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Clip {
    pub path: String,
    pub name: String,
    pub source: String,
    pub size: u64,
    pub modified: i64,
}

#[derive(Serialize, Debug, Default)]
pub struct Recordings {
    pub sources: Vec<Source>,
    pub clips: Vec<Clip>,
    pub total: u64,
    pub count: u32,
}

pub fn is_video(name: &str) -> bool {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    VIDEO.contains(&ext.as_str())
}

/// The app that most likely made clips in this subfolder of Videos ("" means loose files).
pub fn source_name(folder: &str) -> String {
    let f = folder.to_ascii_lowercase();
    match f.as_str() {
        "" => "Videos folder (OBS saves here)".into(),
        "captures" => "Xbox Game Bar".into(),
        "medal" => "Medal".into(),
        "nvidia" => "NVIDIA".into(),
        "radeon relive" | "radeon" => "AMD ReLive".into(),
        "overwolf" | "outplayed" => "Outplayed".into(),
        _ => folder.into(),
    }
}

fn videos_folder() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        if let Ok(k) = winreg::RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders") {
            if let Ok(p) = k.get_value::<String, _>("My Video") {
                if Path::new(&p).is_dir() {
                    return Some(PathBuf::from(p));
                }
            }
        }
    }
    let home = crate::util::env("USERPROFILE");
    let home = if home.is_empty() { crate::util::env("HOME") } else { home };
    let p = Path::new(&home).join("Videos");
    p.is_dir().then_some(p)
}

/// Scan `roots`: (folder, fixed source name or None to name by first subfolder).
pub fn scan(roots: &[(PathBuf, Option<String>)]) -> Recordings {
    let mut by: HashMap<String, Source> = HashMap::new();
    let mut clips: Vec<Clip> = Vec::new();
    for (root, fixed) in roots {
        for e in walkdir::WalkDir::new(root).follow_links(false).max_depth(5).into_iter().filter_map(|e| e.ok()) {
            if !e.file_type().is_file() {
                continue; // links and junctions are skipped
            }
            let name = e.file_name().to_string_lossy().to_string();
            if !is_video(&name) {
                continue;
            }
            let Ok(m) = e.metadata() else { continue };
            let modified = m.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            let rel = e.path().strip_prefix(root).ok();
            let first = rel.filter(|r| r.components().count() > 1).and_then(|r| r.components().next()).map(|c| c.as_os_str().to_string_lossy().to_string()).unwrap_or_default();
            let source = fixed.clone().unwrap_or_else(|| source_name(&first));
            let path = if fixed.is_some() || first.is_empty() { root.clone() } else { root.join(&first) };
            let s = by.entry(source.clone()).or_insert(Source { name: source.clone(), path: path.to_string_lossy().to_string(), size: 0, count: 0, oldest: modified });
            s.size += m.len();
            s.count += 1;
            s.oldest = s.oldest.min(modified);
            clips.push(Clip { path: e.path().to_string_lossy().to_string(), name, source, size: m.len(), modified });
        }
    }
    let mut sources: Vec<Source> = by.into_values().collect();
    sources.sort_by(|a, b| b.size.cmp(&a.size));
    clips.sort_by(|a, b| b.size.cmp(&a.size));
    let total = sources.iter().map(|s| s.size).sum();
    let count = sources.iter().map(|s| s.count).sum();
    clips.truncate(MAX_CLIPS);
    Recordings { sources, clips, total, count }
}

#[tauri::command]
pub async fn recordings() -> Recordings {
    tauri::async_runtime::spawn_blocking(|| {
        let mut roots: Vec<(PathBuf, Option<String>)> = Vec::new();
        if let Some(v) = videos_folder() {
            roots.push((v, None));
        }
        let medal = PathBuf::from(r"C:\Medal");
        if medal.is_dir() {
            roots.push((medal, Some("Medal".into())));
        }
        scan(&roots)
    })
    .await
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(is_video("clip.MP4") && is_video("a.mkv") && !is_video("notes.txt"));
        assert_eq!(source_name("Captures"), "Xbox Game Bar");
        assert_eq!(source_name(""), "Videos folder (OBS saves here)");
        assert_eq!(source_name("Valorant"), "Valorant");
    }

    #[test]
    fn groups_by_app() {
        let d = std::env::temp_dir().join(format!("telemetry-rec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Captures")).unwrap();
        std::fs::create_dir_all(d.join("Medal").join("Clips")).unwrap();
        std::fs::write(d.join("Captures").join("a.mp4"), vec![0u8; 300]).unwrap();
        std::fs::write(d.join("Medal").join("Clips").join("b.mp4"), vec![0u8; 500]).unwrap();
        std::fs::write(d.join("Medal").join("Clips").join("c.mkv"), vec![0u8; 100]).unwrap();
        std::fs::write(d.join("loose.mp4"), vec![0u8; 50]).unwrap();
        std::fs::write(d.join("Medal").join("notes.txt"), b"not a video").unwrap();
        let r = scan(&[(d.clone(), None)]);
        assert_eq!((r.total, r.count), (950, 4));
        assert_eq!(r.sources[0].name, "Medal");
        assert_eq!((r.sources[0].size, r.sources[0].count), (600, 2));
        assert_eq!(r.sources[0].path, d.join("Medal").to_string_lossy());
        assert_eq!(r.clips[0].name, "b.mp4");
        assert!(r.sources.iter().any(|s| s.name == "Videos folder (OBS saves here)" && s.size == 50));
        let _ = std::fs::remove_dir_all(&d);
    }
}
