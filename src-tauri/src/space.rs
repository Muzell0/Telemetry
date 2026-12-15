//! Space map: a WizTree-style scan of one drive, kept in memory so the UI can click
//! through folders without scanning again.
//!
//! v0.2 walks the drive with walkdir (plain recursive scan). Reading the NTFS Master
//! File Table directly would be much faster and is the planned speed-up for later.
//!
//! Only folders are stored as nodes. Each folder keeps its own file total plus its
//! biggest files, so memory stays small even on drives with millions of files.

use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use tauri::Emitter;

/// Biggest files kept per folder. The biggest files of any folder (and the whole drive)
/// are always among these, so the "Biggest files" list is exact up to this many.
const TOP_FILES: usize = 50;

struct Dir {
    name: String,
    parent: u32,
    children: Vec<u32>,
    /// Size of files directly in this folder.
    own: u64,
    /// Size of everything inside, filled in after the walk.
    size: u64,
    /// Files inside, counting subfolders (filled in after the walk).
    files: u64,
    /// Files directly in this folder.
    own_files: u64,
    /// Biggest files directly in this folder, biggest first.
    top: Vec<(String, u64)>,
}

struct Tree {
    dirs: Vec<Dir>,
}

static TREE: Mutex<Option<Tree>> = Mutex::new(None);
static CANCEL: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Serialize, Clone)]
struct Progress {
    files: u64,
    folders: u64,
    bytes: u64,
    current: String,
}

#[derive(Serialize)]
pub struct ScanSummary {
    pub root: String,
    pub size: u64,
    pub files: u64,
    pub folders: u64,
    pub skipped: u64,
    pub seconds: f64,
    pub free: u64,
    pub total: u64,
    pub cancelled: bool,
}

#[derive(Serialize)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub size: u64,
    /// "dir", "file" or "rest" (all the smaller files in a folder, lumped together)
    pub kind: String,
    pub files: u64,
    /// For folders: their biggest children, so the map can draw one level deeper.
    pub kids: Vec<Entry>,
}

#[derive(Serialize)]
pub struct FolderView {
    pub path: String,
    pub size: u64,
    pub files: u64,
    pub items: Vec<Entry>,
}

#[derive(Serialize)]
pub struct BigFile {
    pub name: String,
    pub path: String,
    pub size: u64,
}

/// "C", "C:", "C:\" -> "C:\"
fn drive_root(drive: &str) -> Option<String> {
    let c = drive.chars().next()?.to_ascii_uppercase();
    if !c.is_ascii_alphabetic() {
        return None;
    }
    Some(format!("{c}:\\"))
}

fn insert_top(top: &mut Vec<(String, u64)>, name: String, size: u64) {
    if top.len() >= TOP_FILES && top.last().map(|t| t.1 >= size).unwrap_or(false) {
        return;
    }
    let pos = top.iter().position(|t| t.1 < size).unwrap_or(top.len());
    top.insert(pos, (name, size));
    top.truncate(TOP_FILES);
}

fn do_scan(app: tauri::AppHandle, root: String) -> ScanSummary {
    let started = Instant::now();
    let mut dirs: Vec<Dir> = vec![Dir {
        name: root.clone(),
        parent: u32::MAX,
        children: Vec::new(),
        own: 0,
        size: 0,
        files: 0,
        own_files: 0,
        top: Vec::new(),
    }];
    // stack[d] = node of the folder at depth d on the current walk path
    let mut stack: Vec<u32> = vec![0];
    let (mut files, mut bytes, mut skipped) = (0u64, 0u64, 0u64);
    let mut last = Instant::now();
    let mut cancelled = false;

    for entry in walkdir::WalkDir::new(&root).follow_links(false).min_depth(1) {
        if CANCEL.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        let Ok(e) = entry else {
            skipped += 1;
            continue;
        };
        let depth = e.depth();
        stack.truncate(depth);
        let Some(&parent) = stack.last() else { continue };
        let ft = e.file_type();
        let name = e.file_name().to_string_lossy().to_string();
        if ft.is_dir() {
            let id = dirs.len() as u32;
            dirs.push(Dir { name, parent, children: Vec::new(), own: 0, size: 0, files: 0, own_files: 0, top: Vec::new() });
            dirs[parent as usize].children.push(id);
            stack.push(id);
        } else if ft.is_file() {
            let len = e.metadata().map(|m| m.len()).unwrap_or(0);
            let d = &mut dirs[parent as usize];
            d.own += len;
            d.files += 1;
            d.own_files += 1;
            insert_top(&mut d.top, name, len);
            files += 1;
            bytes += len;
        }
        // symlinks and junctions are skipped (never followed, never counted)

        if last.elapsed().as_millis() >= 150 {
            last = Instant::now();
            let _ = app.emit(
                "space-progress",
                Progress { files, folders: dirs.len() as u64, bytes, current: e.path().to_string_lossy().to_string() },
            );
        }
    }

    // Children always come after their parent, so one backwards pass adds sizes up.
    // Before this pass `size` holds only what the subfolders added.
    for i in (0..dirs.len()).rev() {
        let total = dirs[i].own + dirs[i].size;
        dirs[i].size = total;
        let p = dirs[i].parent;
        if p != u32::MAX {
            let (sz, fc) = (dirs[i].size, dirs[i].files);
            dirs[p as usize].size += sz;
            dirs[p as usize].files += fc;
        }
    }
    let size = dirs[0].size;
    let folders = dirs.len() as u64 - 1;
    let (free, total) = crate::util::disk_space(&root);

    *TREE.lock().unwrap() = Some(Tree { dirs });

    let _ = app.emit("space-progress", Progress { files, folders, bytes, current: String::new() });
    ScanSummary { root, size, files, folders, skipped, seconds: started.elapsed().as_secs_f64(), free, total, cancelled }
}

/// Scan a whole drive ("C", "D:" ...). Streams "space-progress" events while it runs.
#[tauri::command]
pub async fn space_scan(app: tauri::AppHandle, drive: String) -> Result<ScanSummary, String> {
    let root = drive_root(&drive).ok_or("Pick a drive first")?;
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err("A scan is already running".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    let res = tauri::async_runtime::spawn_blocking(move || do_scan(app, root)).await;
    RUNNING.store(false, Ordering::SeqCst);
    res.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn space_cancel() {
    CANCEL.store(true, Ordering::SeqCst);
}

fn path_of(t: &Tree, mut id: u32) -> String {
    let mut parts: Vec<&str> = Vec::new();
    while id != 0 && id != u32::MAX {
        parts.push(&t.dirs[id as usize].name);
        id = t.dirs[id as usize].parent;
    }
    parts.reverse();
    format!("{}{}", t.dirs[0].name, parts.join("\\"))
}

fn find(t: &Tree, path: &str) -> Option<u32> {
    let root = &t.dirs[0].name; // like "C:\"
    let rest = if path.len() >= root.len() && path[..root.len()].eq_ignore_ascii_case(root) {
        &path[root.len()..]
    } else if path.len() + 1 == root.len() && root.to_ascii_lowercase().starts_with(&path.to_ascii_lowercase()) {
        ""
    } else {
        return None;
    };
    let mut id = 0u32;
    for part in rest.split('\\').filter(|s| !s.is_empty()) {
        id = *t.dirs[id as usize]
            .children
            .iter()
            .find(|&&c| t.dirs[c as usize].name.eq_ignore_ascii_case(part))?;
    }
    Some(id)
}

/// Children of one folder, biggest first: subfolders, its biggest files, and the
/// smaller files lumped into one entry.
fn entries(t: &Tree, id: u32, depth: u8) -> Vec<Entry> {
    let d = &t.dirs[id as usize];
    let base = path_of(t, id);
    let join = |name: &str| if base.ends_with('\\') { format!("{base}{name}") } else { format!("{base}\\{name}") };
    let mut subs: Vec<u32> = d.children.clone();
    subs.sort_by_key(|&c| std::cmp::Reverse(t.dirs[c as usize].size));
    let mut out: Vec<Entry> = subs
        .iter()
        .enumerate()
        .map(|(rank, &c)| {
            let cd = &t.dirs[c as usize];
            // Only the bigger folders get drawn with their insides, so skip the rest.
            let mut kids = if depth > 0 && rank < 60 { entries(t, c, depth - 1) } else { Vec::new() };
            kids.truncate(12);
            Entry { name: cd.name.clone(), path: join(&cd.name), size: cd.size, kind: "dir".into(), files: cd.files, kids }
        })
        .collect();
    let shown_files = d.top.len().min(25);
    let mut shown_bytes = 0u64;
    for (name, size) in d.top.iter().take(shown_files) {
        shown_bytes += size;
        out.push(Entry { name: name.clone(), path: join(name), size: *size, kind: "file".into(), files: 1, kids: Vec::new() });
    }
    let rest_count = d.own_files.saturating_sub(shown_files as u64);
    let rest_bytes = d.own.saturating_sub(shown_bytes);
    if rest_count > 0 && rest_bytes > 0 {
        out.push(Entry {
            name: format!("{rest_count} smaller files"),
            path: base.clone(),
            size: rest_bytes,
            kind: "rest".into(),
            files: rest_count,
            kids: Vec::new(),
        });
    }
    out.sort_by_key(|e| std::cmp::Reverse(e.size));
    out
}

/// What's inside one folder of the last scan. Empty path means the drive root.
#[tauri::command]
pub fn space_folder(path: String) -> Result<FolderView, String> {
    let guard = TREE.lock().unwrap();
    let t = guard.as_ref().ok_or("Scan a drive first")?;
    let id = if path.is_empty() { 0 } else { find(t, &path).ok_or("That folder isn't in the last scan")? };
    let mut items = entries(t, id, 1);
    items.truncate(400);
    let d = &t.dirs[id as usize];
    Ok(FolderView { path: path_of(t, id), size: d.size, files: d.files, items })
}

/// The biggest files anywhere inside a folder of the last scan.
#[tauri::command]
pub fn space_biggest(path: String, count: Option<usize>) -> Result<Vec<BigFile>, String> {
    let guard = TREE.lock().unwrap();
    let t = guard.as_ref().ok_or("Scan a drive first")?;
    let start = if path.is_empty() { 0 } else { find(t, &path).ok_or("That folder isn't in the last scan")? };
    let want = count.unwrap_or(TOP_FILES).min(TOP_FILES);
    let mut best: Vec<(u64, u32, usize)> = Vec::new(); // (size, dir, index in top)
    let mut todo = vec![start];
    while let Some(id) = todo.pop() {
        let d = &t.dirs[id as usize];
        for (i, (_, size)) in d.top.iter().enumerate() {
            if best.len() >= want && best.last().map(|b| b.0 >= *size).unwrap_or(false) {
                break; // this folder's list is sorted, the rest are smaller
            }
            let pos = best.iter().position(|b| b.0 < *size).unwrap_or(best.len());
            best.insert(pos, (*size, id, i));
            best.truncate(want);
        }
        todo.extend(d.children.iter().copied());
    }
    Ok(best
        .into_iter()
        .map(|(size, id, i)| {
            let name = t.dirs[id as usize].top[i].0.clone();
            let base = path_of(t, id);
            let path = if base.ends_with('\\') { format!("{base}{name}") } else { format!("{base}\\{name}") };
            BigFile { name, path, size }
        })
        .collect())
}

/// Show a file or folder in File Explorer (selected in its parent folder).
#[tauri::command]
pub fn reveal(path: String) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    if path.is_empty() || std::fs::symlink_metadata(p).is_err() {
        return Err("That file or folder is gone".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new("explorer.exe");
        // Explorer wants the path quoted inside the switch, so pass the raw text.
        if p.is_dir() && p.parent().is_none() {
            cmd.raw_arg(format!("\"{}\"", path));
        } else {
            cmd.raw_arg(format!("/select,\"{}\"", path));
        }
        cmd.spawn().map_err(|e| e.to_string())?;
    }
    Ok(())
}
