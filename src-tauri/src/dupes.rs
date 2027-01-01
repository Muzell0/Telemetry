//! Duplicate file finder. Read only: it lists identical big files with where they are,
//! and never deletes, moves or changes anything. Deleting a copy is left to the user in
//! File Explorer.
//!
//! Only looks in the user's own files (their profile minus AppData) and other drives, and
//! skips Windows, programs and game libraries, where identical files are normal and
//! needed.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tauri::Emitter;

pub const MIN_SIZE: u64 = 10 * 1024 * 1024;
const EDGE: usize = 64 * 1024;
const MAX_GROUPS: usize = 100;

static CANCEL: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Folder names never searched (compared lowercase).
const SKIP: &[&str] = &[
    "windows", "program files", "program files (x86)", "programdata", "appdata", "$recycle.bin", "system volume information",
    "steamapps", "steamlibrary", "epic games", "xboxgames", "riot games", "battle.net", "gog games", "ea games", "ubisoft",
    "windowsapps", "node_modules", ".git", "$windows.~bt", "$windows.~ws", "windows.old", "msocache", "recovery", "onedrivetemp",
];

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Group {
    pub size: u64,
    pub paths: Vec<String>,
    /// Space freed by keeping just one copy.
    pub wasted: u64,
}

#[derive(Serialize, Debug, Default)]
pub struct DupesResult {
    pub groups: Vec<Group>,
    pub wasted: u64,
    pub files_checked: u64,
    pub cancelled: bool,
}

#[derive(Serialize, Clone)]
struct Progress {
    stage: String,
    done: u64,
    total: u64,
}

fn skipped(name: &std::ffi::OsStr) -> bool {
    let n = name.to_string_lossy().to_lowercase();
    SKIP.contains(&n.as_str())
}

/// Hash of the first and last 64 KB: a quick way to rule out files that only share a size.
fn edge_hash(p: &Path, size: u64) -> Option<[u8; 32]> {
    let mut f = std::fs::File::open(p).ok()?;
    let mut buf = vec![0u8; EDGE];
    let mut h = Sha256::new();
    let n = f.read(&mut buf).ok()?;
    h.update(&buf[..n]);
    if size > (EDGE * 2) as u64 {
        f.seek(SeekFrom::End(-(EDGE as i64))).ok()?;
        f.read_exact(&mut buf).ok()?;
        h.update(&buf);
    }
    Some(h.finalize().into())
}

fn full_hash(p: &Path, cancel: &AtomicBool) -> Option<[u8; 32]> {
    let mut f = std::fs::File::open(p).ok()?;
    let mut buf = vec![0u8; 1 << 20];
    let mut h = Sha256::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().into())
}

/// Split `paths` into groups that hash the same, keeping groups of two or more.
fn split_by<F: FnMut(&Path) -> Option<[u8; 32]>>(paths: Vec<PathBuf>, mut f: F) -> Vec<Vec<PathBuf>> {
    let mut by: HashMap<[u8; 32], Vec<PathBuf>> = HashMap::new();
    for p in paths {
        if let Some(h) = f(&p) {
            by.entry(h).or_default().push(p);
        }
    }
    by.into_values().filter(|g| g.len() > 1).collect()
}

/// Drop extra names of the same file (hard links), which take no extra space.
fn distinct_files(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen: Vec<same_file::Handle> = Vec::new();
    let mut out = Vec::new();
    for p in paths {
        match same_file::Handle::from_path(&p) {
            Ok(h) if seen.contains(&h) => {}
            Ok(h) => {
                seen.push(h);
                out.push(p);
            }
            Err(_) => {}
        }
    }
    out
}

/// OneDrive and other cloud files that aren't on this PC yet. Reading one to compare it
/// would make Windows download it, so they are skipped.
fn cloud_only(m: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS
        m.file_attributes() & (0x1000 | 0x4_0000 | 0x40_0000) != 0
    }
    #[cfg(not(windows))]
    {
        let _ = m;
        false
    }
}

pub fn find(roots: &[PathBuf], min: u64, cancel: &AtomicBool, mut progress: impl FnMut(&str, u64, u64)) -> DupesResult {
    let mut res = DupesResult::default();
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut last = Instant::now();
    for root in roots {
        let walk = walkdir::WalkDir::new(root).follow_links(false).into_iter().filter_entry(|e| e.depth() == 0 || !(e.file_type().is_dir() && skipped(e.file_name())));
        for e in walk.filter_map(|e| e.ok()) {
            if cancel.load(Ordering::Relaxed) {
                res.cancelled = true;
                return res;
            }
            if !e.file_type().is_file() {
                continue; // links and junctions are never followed or counted
            }
            res.files_checked += 1;
            if let Ok(m) = e.metadata() {
                if m.len() >= min && !cloud_only(&m) {
                    by_size.entry(m.len()).or_default().push(e.into_path());
                }
            }
            if last.elapsed().as_millis() >= 200 {
                last = Instant::now();
                progress("Looking through your files", res.files_checked, 0);
            }
        }
    }
    let candidates: Vec<(u64, Vec<PathBuf>)> = by_size.into_iter().filter(|(_, v)| v.len() > 1).collect();
    let total = candidates.len() as u64;
    let mut groups = Vec::new();
    for (i, (size, paths)) in candidates.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            res.cancelled = true;
            break;
        }
        progress("Comparing files that might match", i as u64, total);
        let paths = distinct_files(paths);
        if paths.len() < 2 {
            continue;
        }
        for g in split_by(paths, |p| edge_hash(p, size)) {
            for g in split_by(g, |p| full_hash(p, cancel)) {
                let mut paths: Vec<String> = g.iter().map(|p| p.to_string_lossy().to_string()).collect();
                paths.sort();
                groups.push(Group { size, wasted: size * (paths.len() as u64 - 1), paths });
            }
        }
    }
    groups.sort_by(|a, b| b.wasted.cmp(&a.wasted).then(a.paths.cmp(&b.paths)));
    res.wasted = groups.iter().map(|g| g.wasted).sum();
    groups.truncate(MAX_GROUPS);
    res.groups = groups;
    res
}

/// The user's own files plus every other drive.
fn roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let profile = crate::util::env("USERPROFILE");
    if !profile.is_empty() {
        out.push(PathBuf::from(profile));
    }
    let sys = crate::util::env("SystemDrive").to_uppercase();
    for c in b'A'..=b'Z' {
        let root = format!("{}:\\", c as char);
        if root.starts_with(&sys) && !sys.is_empty() {
            continue;
        }
        if crate::util::disk_space(&root).1 > 0 {
            out.push(PathBuf::from(root));
        }
    }
    out
}

#[tauri::command]
pub async fn dupes_scan(app: tauri::AppHandle) -> Result<DupesResult, String> {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err("A duplicate search is already running".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    let res = tauri::async_runtime::spawn_blocking(move || {
        find(&roots(), MIN_SIZE, &CANCEL, |stage, done, total| {
            let _ = app.emit("dupes-progress", Progress { stage: stage.into(), done, total });
        })
    })
    .await;
    RUNNING.store(false, Ordering::SeqCst);
    res.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn dupes_cancel() {
    CANCEL.store(true, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_real_duplicates_only() {
        let dir = std::env::temp_dir().join(format!("telemetry-dupes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::create_dir_all(dir.join("b")).unwrap();
        std::fs::create_dir_all(dir.join("AppData")).unwrap();
        let big: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        std::fs::write(dir.join("a/video.mp4"), &big).unwrap();
        std::fs::write(dir.join("b/video copy.mp4"), &big).unwrap();
        std::fs::write(dir.join("AppData/cache.bin"), &big).unwrap(); // skipped folder
        // Same size and same start and end, different middle: not a duplicate.
        let mut other = big.clone();
        other[150_000] ^= 1;
        std::fs::write(dir.join("b/almost.mp4"), &other).unwrap();
        // A hard link is the same file, not a copy.
        std::fs::hard_link(dir.join("a/video.mp4"), dir.join("a/link.mp4")).unwrap();
        // Too small to matter.
        std::fs::write(dir.join("a/small.txt"), b"hi").unwrap();
        std::fs::write(dir.join("b/small.txt"), b"hi").unwrap();

        let cancel = AtomicBool::new(false);
        let r = find(&[dir.clone()], 1000, &cancel, |_, _, _| {});
        assert_eq!(r.groups.len(), 1, "{:?}", r.groups);
        let g = &r.groups[0];
        assert_eq!(g.size, 300_000);
        assert_eq!(g.paths.len(), 2);
        assert!(g.paths.iter().any(|p| p.ends_with("video copy.mp4")));
        assert!(!g.paths.iter().any(|p| p.contains("AppData") || p.contains("almost")));
        assert_eq!(r.wasted, 300_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn skip_names() {
        assert!(skipped(std::ffi::OsStr::new("Program Files")));
        assert!(skipped(std::ffi::OsStr::new("steamapps")));
        assert!(!skipped(std::ffi::OsStr::new("Videos")));
    }
}
