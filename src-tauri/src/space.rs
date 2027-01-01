//! Space map: a WizTree-style scan of one drive, kept in memory so the UI can click
//! through folders without scanning again.
//!
//! On NTFS drives it reads the Master File Table directly (mft.rs), which takes seconds.
//! Anything else, or if that read fails, falls back to a plain walkdir scan.
//!
//! Only folders are stored as nodes. Each folder keeps its own file total plus its
//! biggest files, so memory stays small even on drives with millions of files.

use serde::Serialize;
use std::cell::Cell;
use std::collections::HashMap;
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
    /// Read straight from the drive's file table (the fast way).
    pub fast: bool,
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

fn new_dir(name: String, parent: u32) -> Dir {
    Dir { name, parent, children: Vec::new(), own: 0, size: 0, files: 0, own_files: 0, top: Vec::new() }
}

/// What a scan collected, before sizes are added up.
struct Raw {
    dirs: Vec<Dir>,
    files: u64,
    skipped: u64,
    cancelled: bool,
}

/// The plain scan: walk every folder.
fn walk(root: &str, mut progress: impl FnMut(u64, u64, u64, &str)) -> Raw {
    let mut dirs: Vec<Dir> = vec![new_dir(root.to_string(), u32::MAX)];
    // stack[d] = node of the folder at depth d on the current walk path
    let mut stack: Vec<u32> = vec![0];
    let (mut files, mut bytes, mut skipped) = (0u64, 0u64, 0u64);
    let mut last = Instant::now();
    let mut cancelled = false;

    for entry in walkdir::WalkDir::new(root).follow_links(false).min_depth(1) {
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
            dirs.push(new_dir(name, parent));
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
            progress(files, dirs.len() as u64, bytes, &e.path().to_string_lossy());
        }
    }
    Raw { dirs, files, skipped, cancelled }
}

/// The fast scan: read the drive's file table (see mft.rs) and build the same tree.
fn from_mft<R: std::io::Read + std::io::Seek>(r: R, root: &str, mut progress: impl FnMut(u64, u64, u64, &str)) -> Result<Raw, String> {
    // Per MFT folder record: its name and parent, and the files directly inside it.
    let mut folders: HashMap<u32, (String, u32)> = HashMap::new();
    let mut inside: HashMap<u32, Dir> = HashMap::new();
    // Shared by both callbacks below.
    let (seen, bytes, nfolders) = (Cell::new(0u64), Cell::new(0u64), Cell::new(0u64));
    let mut last = Instant::now();
    let cancelled = crate::mft::scan(
        r,
        |it| {
            if it.dir {
                folders.insert(it.rec, (it.name, it.parent));
                nfolders.set(nfolders.get() + 1);
            } else {
                let d = inside.entry(it.parent).or_insert_with(|| new_dir(String::new(), 0));
                d.own += it.size;
                d.own_files += 1;
                insert_top(&mut d.top, it.name, it.size);
                seen.set(seen.get() + 1);
                bytes.set(bytes.get() + it.size);
            }
        },
        |done, total| {
            if last.elapsed().as_millis() >= 150 {
                last = Instant::now();
                let pct = if total > 0 { done * 100 / total } else { 0 };
                progress(seen.get(), nfolders.get(), bytes.get(), &format!("Reading the drive's file list, {pct}%"));
            }
            !CANCEL.load(Ordering::Relaxed)
        },
    )?;

    // Build the tree from the root down, so every folder comes after its parent.
    // Folders that can't be reached from the root (NTFS's own hidden system folders) are left out.
    let mut kids: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&rec, (_, parent)) in &folders {
        if rec != 5 {
            kids.entry(*parent).or_default().push(rec);
        }
    }
    let take = |inside: &mut HashMap<u32, Dir>, rec: u32, name: String, parent: u32| {
        let mut d = inside.remove(&rec).unwrap_or_else(|| new_dir(String::new(), 0));
        d.name = name;
        d.parent = parent;
        d.files = d.own_files;
        d
    };
    let mut dirs: Vec<Dir> = vec![take(&mut inside, 5, root.to_string(), u32::MAX)];
    let mut todo: std::collections::VecDeque<(u32, u32)> = std::collections::VecDeque::from([(5u32, 0u32)]);
    while let Some((rec, id)) = todo.pop_front() {
        for &k in kids.get(&rec).map(|v| v.as_slice()).unwrap_or(&[]) {
            let kid = dirs.len() as u32;
            let name = folders[&k].0.clone();
            dirs.push(take(&mut inside, k, name, id));
            dirs[id as usize].children.push(kid);
            todo.push_back((k, kid));
        }
    }
    let files = dirs.iter().map(|d| d.own_files).sum();
    Ok(Raw { dirs, files, skipped: 0, cancelled })
}

fn do_scan(app: tauri::AppHandle, root: String) -> ScanSummary {
    let started = Instant::now();
    let emit = |files, folders, bytes, current: &str| {
        let _ = app.emit("space-progress", Progress { files, folders, bytes, current: current.to_string() });
    };
    #[allow(unused_mut)]
    let mut fast = None;
    #[cfg(windows)]
    if let Ok(vol) = std::fs::File::open(format!("\\\\.\\{}", root.trim_end_matches('\\'))) {
        fast = from_mft(vol, &root, emit).ok();
    }
    let is_fast = fast.is_some();
    let Raw { dirs, files, skipped, cancelled } = match fast {
        Some(r) => r,
        None => walk(&root, emit),
    };
    let (dirs, size) = add_up(dirs);
    let folders = dirs.len() as u64 - 1;
    let (free, total) = crate::util::disk_space(&root);

    *TREE.lock().unwrap() = Some(Tree { dirs });

    emit(files, folders, size, "");
    ScanSummary { root, size, files, folders, skipped, seconds: started.elapsed().as_secs_f64(), free, total, cancelled, fast: is_fast }
}

/// Fill in each folder's total size and file count. Returns the tree and the drive total.
fn add_up(mut dirs: Vec<Dir>) -> (Vec<Dir>, u64) {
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
    (dirs, size)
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
        let mut cmd = std::process::Command::new(crate::util::sys_exe("explorer.exe"));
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Every folder's path with its total size and file count.
    fn flatten(dirs: &[Dir]) -> BTreeMap<String, (u64, u64)> {
        let t = Tree { dirs: dirs.iter().map(|d| Dir { name: d.name.clone(), parent: d.parent, children: d.children.clone(), own: d.own, size: d.size, files: d.files, own_files: d.own_files, top: d.top.clone() }).collect() };
        (0..t.dirs.len() as u32).map(|i| (path_of(&t, i).replace('/', "\\"), (t.dirs[i as usize].size, t.dirs[i as usize].files))).collect()
    }

    /// Compare the fast file-table read with the plain walk on a real NTFS image.
    /// Set TELEMETRY_NTFS_IMAGE to the image and TELEMETRY_NTFS_MOUNT to where it is
    /// mounted (read only) with ntfs-3g.
    #[test]
    fn mft_matches_walk() {
        let (Ok(img), Ok(mnt)) = (std::env::var("TELEMETRY_NTFS_IMAGE"), std::env::var("TELEMETRY_NTFS_MOUNT")) else {
            eprintln!("skipped: no NTFS image");
            return;
        };
        let root = format!("{}/", mnt.trim_end_matches('/'));
        let fast = from_mft(std::fs::File::open(&img).unwrap(), &root, |_, _, _, _| {}).unwrap();
        let slow = walk(&root, |_, _, _, _| {});
        assert!(!fast.cancelled && !slow.cancelled);
        let (fd, fsize) = add_up(fast.dirs);
        let (sd, ssize) = add_up(slow.dirs);
        let (f, s) = (flatten(&fd), flatten(&sd));
        eprintln!("fast: {} folders, {} files, {fsize} bytes; walk: {} folders, {} files, {ssize} bytes", f.len(), fast.files, s.len(), slow.files);
        // A file with several hard links is one file on disk. The walk meets it once per
        // name; the file table counts it once (the true space used). Only the root and a
        // "Links" folder, if the image has one, may differ because of that.
        let links = s.keys().find(|k| k.ends_with("\\Links")).cloned();
        let differs = |k: &str| k == root.replace('/', "\\") || links.as_deref() == Some(k);
        for (k, v) in &s {
            if !differs(k) {
                assert_eq!(f.get(k), Some(v), "folder {k}");
            }
        }
        assert_eq!(f.len(), s.len(), "extra folders: {:?}", f.keys().filter(|k| !s.contains_key(*k)).collect::<Vec<_>>());
        if let Some(l) = &links {
            let (fl, sl) = (f[l], s[l]);
            eprintln!("Links folder: fast {fl:?}, walk {sl:?}");
            assert_eq!(fl.1, 1, "hard linked file counted once");
            assert_eq!(sl.0 / sl.1, fl.0, "walk counted the same file once per name");
            assert_eq!(ssize - fsize, sl.0 - fl.0);
        } else {
            assert_eq!((fsize, fast.files), (ssize, slow.files));
        }
        // Biggest files agree too.
        assert_eq!(fd[0].top.len(), sd[0].top.len());
    }
}
