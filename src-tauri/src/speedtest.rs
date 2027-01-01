//! Internet speed test against Cloudflare's public speed test servers
//! (the same ones speed.cloudflare.com uses), driven by Windows' built-in curl.exe.
//! Nothing is stored or sent besides the test data itself.

use serde::Serialize;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Emitter;

pub const SERVER: &str = "https://speed.cloudflare.com";
const DOWN_STREAMS: usize = 6;
const DOWN_BYTES: u64 = 50_000_000;
const UP_STREAMS: usize = 4;
const UP_BYTES: u64 = 10_000_000;
const SECONDS: u32 = 10;

static RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Serialize, Clone, Default, Debug)]
pub struct SpeedResult {
    /// milliseconds
    pub ping: f64,
    pub jitter: f64,
    /// megabits per second
    pub down: f64,
    pub up: f64,
    pub isp: String,
    pub server: String,
}

#[derive(Serialize, Clone)]
struct Step {
    phase: String,
    result: SpeedResult,
}

pub(crate) fn curl_path() -> String {
    #[cfg(windows)]
    {
        let root = crate::util::env("SystemRoot");
        let p = format!(r"{}\System32\curl.exe", if root.is_empty() { r"C:\Windows" } else { &root });
        // Never fall back to a bare name on Windows (see util::sys_exe).
        return p;
    }
    #[allow(unreachable_code)]
    "curl".into()
}

fn curl(args: &[&str]) -> Command {
    let mut cmd = Command::new(curl_path());
    cmd.args(["-s", "-A", "Telemetry"]).args(args).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

fn null() -> &'static str {
    if cfg!(windows) { "NUL" } else { "/dev/null" }
}

/// Parse curl's "-w" output: numbers separated by spaces.
pub fn nums(s: &str) -> Vec<f64> {
    s.split_whitespace().filter_map(|x| x.parse().ok()).collect()
}

/// Median ping and jitter (average change between back-to-back pings), in ms.
pub fn ping_stats(samples: &[f64]) -> (f64, f64) {
    if samples.is_empty() {
        return (0.0, 0.0);
    }
    let mut s = samples.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = if s.len() % 2 == 1 { s[s.len() / 2] } else { (s[s.len() / 2 - 1] + s[s.len() / 2]) / 2.0 };
    let jitter = if samples.len() > 1 {
        samples.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (samples.len() - 1) as f64
    } else {
        0.0
    };
    (median, jitter)
}

/// Megabits per second from per-stream (bytes, seconds) pairs that ran side by side.
pub fn mbps(streams: &[(f64, f64)]) -> f64 {
    let bytes: f64 = streams.iter().map(|s| s.0).sum();
    let secs = streams.iter().map(|s| s.1).fold(0.0, f64::max);
    if secs <= 0.0 { 0.0 } else { bytes * 8.0 / secs / 1_000_000.0 }
}

fn meta(base: &str) -> (String, String) {
    let out = curl(&["--max-time", "5", &format!("{base}/meta")]).output().map(|o| o.stdout).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap_or_default();
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let place = [s("city"), s("country")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
    (s("asOrganization"), place)
}

fn ping(base: &str) -> Vec<f64> {
    let url = format!("{base}/__down?bytes=0");
    (0..8)
        .filter_map(|_| {
            let o = curl(&["--max-time", "3", "-o", null(), "-w", "%{time_connect}", &url]).output().ok()?;
            let t = *nums(&String::from_utf8_lossy(&o.stdout)).first()?;
            (t > 0.0).then_some(t * 1000.0)
        })
        .collect()
}

/// Run several curl transfers at once and collect (bytes, seconds) from each.
/// Each curl prints "bytes seconds http_code"; streams the server refused are dropped.
/// While they run, `live` gets a rough current speed in Mbps from the network adapters'
/// byte counters (just for the moving number on screen; the result comes from curl).
fn parallel(cmds: Vec<Command>, upload: bool, live: &mut dyn FnMut(f64)) -> Vec<(f64, f64)> {
    let mut kids: Vec<_> = cmds.into_iter().filter_map(|mut c| c.spawn().ok()).collect();
    let mut net = sysinfo::Networks::new_with_refreshed_list().ok();
    let mut last = std::time::Instant::now();
    let mut smooth = 0.0;
    while kids.iter_mut().any(|k| matches!(k.try_wait(), Ok(None))) {
        std::thread::sleep(std::time::Duration::from_millis(400));
        if let Some(n) = net.as_mut() {
            n.refresh(true);
            let secs = last.elapsed().as_secs_f64().max(0.001);
            last = std::time::Instant::now();
            let bytes: u64 = n
                .iter()
                .filter(|(name, _)| !name.to_string_lossy().to_lowercase().contains("loopback"))
                .map(|(_, d)| if upload { d.transmitted() } else { d.received() })
                .sum();
            let now = bytes as f64 * 8.0 / secs / 1_000_000.0;
            smooth = if smooth == 0.0 { now } else { smooth * 0.5 + now * 0.5 };
            live((smooth * 10.0).round() / 10.0);
        }
    }
    kids.into_iter()
        .filter_map(|k| k.wait_with_output().ok())
        .filter_map(|o| stream(&String::from_utf8_lossy(&o.stdout)))
        .collect()
}

/// One stream's "bytes seconds http_code". None unless the server said OK.
pub fn stream(out: &str) -> Option<(f64, f64)> {
    let n = nums(out);
    (n.len() >= 3 && (200.0..300.0).contains(&n[2])).then(|| (n[0], n[1]))
}

/// Less than this many bytes in total means the test didn't really run.
const MIN_BYTES: f64 = 1_000_000.0;

fn checked(streams: &[(f64, f64)]) -> Option<f64> {
    (streams.iter().map(|s| s.0).sum::<f64>() >= MIN_BYTES).then(|| mbps(streams))
}

fn download(base: &str, live: &mut dyn FnMut(f64)) -> Option<f64> {
    let url = format!("{base}/__down?bytes={DOWN_BYTES}");
    let secs = SECONDS.to_string();
    let cmds = (0..DOWN_STREAMS).map(|_| curl(&["--max-time", &secs, "-o", null(), "-w", "%{size_download} %{time_total} %{http_code}", &url])).collect();
    checked(&parallel(cmds, false, live))
}

fn upload(base: &str, live: &mut dyn FnMut(f64)) -> Option<f64> {
    // Random bytes so nothing along the way can compress them.
    let file = std::env::temp_dir().join(format!("telemetry-speed-{}.bin", std::process::id()));
    let mut data = vec![0u8; UP_BYTES as usize];
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15 ^ std::process::id() as u64;
    for b in data.iter_mut() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = x as u8;
    }
    if std::fs::write(&file, &data).is_err() {
        return None;
    }
    let at = format!("@{}", file.to_string_lossy());
    let url = format!("{base}/__up");
    let secs = SECONDS.to_string();
    let cmds = (0..UP_STREAMS)
        .map(|_| {
            curl(&[
                "--max-time", &secs, "-X", "POST", "-H", "Content-Type: application/octet-stream", "--data-binary", &at, "-o", null(), "-w",
                "%{size_upload} %{time_total} %{http_code}", &url,
            ])
        })
        .collect();
    let r = checked(&parallel(cmds, true, live));
    let _ = std::fs::remove_file(&file);
    r
}

pub fn run(base: &str, mut step: impl FnMut(&str, &SpeedResult)) -> Result<SpeedResult, String> {
    let mut r = SpeedResult::default();
    step("ping", &r);
    let (isp, server) = meta(base);
    r.isp = isp;
    r.server = server;
    let samples = ping(base);
    if samples.is_empty() {
        return Err("Couldn't reach the speed test server. Check that you're online.".into());
    }
    (r.ping, r.jitter) = ping_stats(&samples);
    r.ping = (r.ping * 10.0).round() / 10.0;
    r.jitter = (r.jitter * 10.0).round() / 10.0;
    step("down", &r);
    const BUSY: &str = "The speed test server didn't answer properly, so there's no result. Wait a minute and try again.";
    let mut tick = r.clone();
    let down = download(base, &mut |v| {
        tick.down = v;
        step("down-live", &tick);
    });
    r.down = (down.ok_or(BUSY)? * 10.0).round() / 10.0;
    step("up", &r);
    let mut tick = r.clone();
    let up = upload(base, &mut |v| {
        tick.up = v;
        step("up-live", &tick);
    });
    r.up = (up.ok_or(BUSY)? * 10.0).round() / 10.0;
    step("done", &r);
    Ok(r)
}

#[tauri::command]
pub async fn speed_test(app: tauri::AppHandle) -> Result<SpeedResult, String> {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err("A speed test is already running.".into());
    }
    let res = tauri::async_runtime::spawn_blocking(move || {
        run(SERVER, |phase, r| {
            let _ = app.emit("speed-progress", Step { phase: phase.into(), result: r.clone() });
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
    fn math() {
        assert_eq!(nums("123 0.5\n"), vec![123.0, 0.5]);
        assert_eq!(ping_stats(&[10.0, 30.0, 20.0]), (20.0, 15.0));
        assert_eq!(ping_stats(&[10.0, 20.0]).0, 15.0);
        // 2 streams of 12.5 MB in 1 s = 200 Mbps
        assert!((mbps(&[(12_500_000.0, 1.0), (12_500_000.0, 0.8)]) - 200.0).abs() < 0.01);
        assert_eq!(mbps(&[]), 0.0);
        assert_eq!(stream("50000000 2.5 200"), Some((50_000_000.0, 2.5)));
        assert_eq!(stream("120 0.01 429"), None);
        assert_eq!(stream("0 10.0 000"), None); // connection dropped
        assert_eq!(checked(&[(400.0, 0.01)]), None);
        assert!(checked(&[(2_000_000.0, 1.0)]).is_some());
    }

    /// Runs only when a local stand-in server is up (see the speed test notes in the PR).
    #[test]
    fn against_local_server() {
        let Ok(base) = std::env::var("TELEMETRY_SPEED_TEST_URL") else { return };
        let mut phases = vec![];
        let mut live = 0.0f64;
        let r = run(&base, |p, x| {
            if p.ends_with("-live") {
                live = live.max(x.down.max(x.up));
            } else {
                phases.push(p.to_string());
            }
        })
        .unwrap();
        println!("{r:?}, fastest live reading {live}");
        assert_eq!(phases, ["ping", "down", "up", "done"]);
        assert!(live > 0.0, "the moving number should move");
        assert_eq!(r.isp, "Test ISP");
        assert!(r.down > 1.0 && r.up > 1.0 && r.ping >= 0.0);
        // A server that refuses the transfers must give an error, not "very slow".
        if let Ok(busy) = std::env::var("TELEMETRY_SPEED_TEST_BUSY_URL") {
            assert!(run(&busy, |_, _| {}).is_err());
        }
    }
}
