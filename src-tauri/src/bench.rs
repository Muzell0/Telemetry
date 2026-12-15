//! Drive speed test: writes one test file, reads it back, then deletes it.
//!
//! Safety rules for this file:
//! - The only file created, written or deleted is the test file named in `TEST_NAME`
//!   at the root of the chosen drive. Nothing else on the drive is touched.
//! - The test file is deleted when the test ends, even when it fails part way.
//! - The test refuses to run unless the drive has plenty of free space left over.
//! - Windows' file cache is bypassed (no buffering, write through) so the numbers
//!   come from the drive itself, not from RAM.

use crate::util::disk_space;
use serde::Serialize;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::Emitter;

pub const TEST_NAME: &str = "Telemetry drive test (safe to delete).tmp";
const BLOCK: usize = 8 * 1024 * 1024;
const SMALL: usize = 4096;
const SEQ_LIMIT: Duration = Duration::from_secs(12);
const RAND_TIME: Duration = Duration::from_secs(5);

static RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Serialize, Clone, Default, Debug)]
pub struct BenchResult {
    /// MB/s (1 MB = 1,000,000 bytes, like other drive test tools)
    pub seq_read: f64,
    pub seq_write: f64,
    pub rand_read: f64,
    pub rand_write: f64,
    /// operations per second for the 4K tests
    pub rand_read_iops: f64,
    pub rand_write_iops: f64,
    pub test_size: u64,
}

#[derive(Serialize, Clone)]
struct Step {
    letter: String,
    phase: String,
    result: BenchResult,
}

/// A 4096-aligned buffer, which unbuffered I/O on Windows requires.
struct Aligned {
    ptr: *mut u8,
    len: usize,
}
impl Aligned {
    fn new(len: usize) -> Self {
        let layout = std::alloc::Layout::from_size_align(len, 4096).unwrap();
        let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
        assert!(!ptr.is_null(), "out of memory");
        Aligned { ptr, len }
    }
    fn slice(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}
impl Drop for Aligned {
    fn drop(&mut self) {
        unsafe { std::alloc::dealloc(self.ptr, std::alloc::Layout::from_size_align(self.len, 4096).unwrap()) }
    }
}

/// Deletes the test file when the test ends, however it ends.
struct Cleanup(PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        remove_test_file(&self.0);
    }
}

/// Remove our test file, but only if it really is a plain file (never a link).
fn remove_test_file(p: &Path) {
    if let Ok(m) = std::fs::symlink_metadata(p) {
        if m.file_type().is_file() {
            let _ = std::fs::remove_file(p);
        }
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn fill(&mut self, buf: &mut [u8]) {
        for c in buf.chunks_mut(8) {
            let v = self.next().to_le_bytes();
            c.copy_from_slice(&v[..c.len()]);
        }
    }
}

fn open(path: &Path, write: bool, create: bool) -> std::io::Result<File> {
    let mut o = OpenOptions::new();
    o.read(true).write(write);
    if create {
        o.create_new(true);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
        const FILE_FLAG_WRITE_THROUGH: u32 = 0x8000_0000;
        o.custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH);
    }
    o.open(path)
}

fn mbs(bytes: u64, t: Duration) -> f64 {
    let s = t.as_secs_f64();
    if s <= 0.0 { 0.0 } else { (bytes as f64 / s / 1_000_000.0 * 10.0).round() / 10.0 }
}

/// How big the test file should be, given the free space. None means not enough room.
pub fn pick_size(free: u64) -> Option<u64> {
    const GB: u64 = 1024 * 1024 * 1024;
    if free >= 8 * GB {
        Some(GB)
    } else if free >= 2 * GB {
        Some(256 * 1024 * 1024)
    } else {
        None
    }
}

pub fn run_on(path: &Path, size: u64, mut step: impl FnMut(&str, &BenchResult)) -> Result<BenchResult, String> {
    let size = size - size % BLOCK as u64;
    let mut r = BenchResult { test_size: size, ..Default::default() };
    remove_test_file(path); // a leftover from a test that was cut off
    let _cleanup = Cleanup(path.to_path_buf());
    let mut rng = Rng(0x2545_F491_4F6C_DD1D ^ size);
    let mut buf = Aligned::new(BLOCK);
    rng.fill(buf.slice());

    // 1. Big files, write
    step("seq_write", &r);
    let mut f = open(path, true, true).map_err(|e| format!("Couldn't create the test file: {e}"))?;
    let t = Instant::now();
    let mut written = 0u64;
    while written < size && t.elapsed() < SEQ_LIMIT {
        buf.slice()[0..8].copy_from_slice(&written.to_le_bytes()); // every block different
        f.write_all(buf.slice()).map_err(|e| format!("Writing failed: {e}"))?;
        written += BLOCK as u64;
    }
    f.flush().ok();
    r.seq_write = mbs(written, t.elapsed());
    drop(f);

    // 2. Big files, read
    step("seq_read", &r);
    let mut f = open(path, false, false).map_err(|e| format!("Couldn't open the test file: {e}"))?;
    let t = Instant::now();
    let mut read = 0u64;
    while read < written {
        f.read_exact(buf.slice()).map_err(|e| format!("Reading failed: {e}"))?;
        read += BLOCK as u64;
    }
    r.seq_read = mbs(read, t.elapsed());

    // 3. Small files (4K, one at a time), read
    step("rand_read", &r);
    let blocks = written / SMALL as u64;
    let mut small = Aligned::new(SMALL);
    let (mut ops, t) = (0u64, Instant::now());
    while t.elapsed() < RAND_TIME {
        for _ in 0..64 {
            f.seek(SeekFrom::Start((rng.next() % blocks) * SMALL as u64)).map_err(|e| e.to_string())?;
            f.read_exact(small.slice()).map_err(|e| format!("Reading failed: {e}"))?;
            ops += 1;
        }
    }
    let el = t.elapsed();
    r.rand_read = mbs(ops * SMALL as u64, el);
    r.rand_read_iops = (ops as f64 / el.as_secs_f64()).round();
    drop(f);

    // 4. Small files, write
    step("rand_write", &r);
    let mut f = open(path, true, false).map_err(|e| format!("Couldn't open the test file: {e}"))?;
    rng.fill(small.slice());
    let (mut ops, t) = (0u64, Instant::now());
    while t.elapsed() < RAND_TIME {
        for _ in 0..16 {
            f.seek(SeekFrom::Start((rng.next() % blocks) * SMALL as u64)).map_err(|e| e.to_string())?;
            f.write_all(small.slice()).map_err(|e| format!("Writing failed: {e}"))?;
            ops += 1;
        }
    }
    let el = t.elapsed();
    r.rand_write = mbs(ops * SMALL as u64, el);
    r.rand_write_iops = (ops as f64 / el.as_secs_f64()).round();
    drop(f);

    step("done", &r);
    Ok(r)
}

#[tauri::command]
pub async fn bench(app: tauri::AppHandle, letter: String) -> Result<BenchResult, String> {
    let l: String = letter.chars().filter(|c| c.is_ascii_alphabetic()).take(1).collect::<String>().to_uppercase();
    if l.is_empty() {
        return Err("No drive picked".into());
    }
    let root = format!("{l}:\\");
    let (free, total) = disk_space(&root);
    if total == 0 {
        return Err(format!("Drive {l}: isn't there."));
    }
    let size = pick_size(free).ok_or(format!("Drive {l}: needs at least 2 GB free for the test."))?;
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err("A drive test is already running.".into());
    }
    let path = Path::new(&root).join(TEST_NAME);
    let res = tauri::async_runtime::spawn_blocking(move || {
        run_on(&path, size, |phase, r| {
            let _ = app.emit("bench-progress", Step { letter: l.clone(), phase: phase.into(), result: r.clone() });
        })
    })
    .await
    .map_err(|e| e.to_string());
    RUNNING.store(false, Ordering::SeqCst);
    res?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        const GB: u64 = 1024 * 1024 * 1024;
        assert_eq!(pick_size(100 * GB), Some(GB));
        assert_eq!(pick_size(3 * GB), Some(256 * 1024 * 1024));
        assert_eq!(pick_size(GB), None);
    }

    #[test]
    fn runs_and_cleans_up() {
        let dir = std::env::temp_dir().join(format!("telemetry-bench-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(TEST_NAME);
        std::fs::write(&path, b"leftover").unwrap(); // an old leftover gets replaced
        let mut phases = vec![];
        let r = run_on(&path, 64 * 1024 * 1024, |p, _| phases.push(p.to_string())).unwrap();
        println!("{r:?}");
        assert_eq!(phases, ["seq_write", "seq_read", "rand_read", "rand_write", "done"]);
        assert!(r.seq_write > 0.0 && r.seq_read > 0.0 && r.rand_read > 0.0 && r.rand_write > 0.0);
        assert!(!path.exists(), "test file must be deleted");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
