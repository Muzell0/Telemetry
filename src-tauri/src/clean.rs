use crate::util::{clear_inside, disk_space, env, ps, remove_path, run, running_processes, size_of};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::Emitter;

#[derive(Serialize, Clone)]
pub struct Item {
    pub id: String,
    pub group: String,
    pub label: String,
    pub path: String,
    /// "inside" (empty the folder), "whole" (delete it), or "do" (Delivery Optimization cmdlet)
    pub kind: String,
    pub size: u64,
}

#[derive(Serialize, Clone)]
pub struct OpenApp {
    pub process: String,
    pub name: String,
}

#[derive(Serialize)]
pub struct ScanResult {
    pub items: Vec<Item>,
    pub groups: Vec<GroupInfo>,
    pub recycle_bin: u64,
    pub hiberfil: u64,
    pub windows_old: bool,
    pub open_apps: Vec<OpenApp>,
}

#[derive(Serialize)]
pub struct GroupInfo {
    pub name: String,
    pub note: String,
}

#[derive(Deserialize)]
pub struct CleanRequest {
    pub ids: Vec<String>,
    pub recycle_bin: bool,
    pub hibernation: bool,
    pub dism: bool,
    pub close_apps: bool,
}

#[derive(Serialize, Clone)]
pub struct Progress {
    pub step: usize,
    pub total: usize,
    pub label: String,
    pub freed: u64,
    pub done: bool,
}

#[derive(Serialize)]
pub struct CleanResult {
    pub free_before: u64,
    pub free_after: u64,
    pub freed_items: u64,
    pub log: Vec<(String, u64)>,
}

const G_GPU: &str = "GPU shader caches";
const G_DRIVER: &str = "Driver installer leftovers";
const G_DEV: &str = "Coding package caches";
const G_UPD: &str = "App updater leftovers";
const G_BROWSER: &str = "Browser caches";
const G_APPS: &str = "Game launcher and app caches";
const G_WIN: &str = "Windows temp files and leftovers";

fn groups() -> Vec<GroupInfo> {
    let g = |n: &str, note: &str| GroupInfo { name: n.into(), note: note.into() };
    vec![
        g(G_GPU, "Games rebuild these automatically. The first launch of each game may stutter for a minute."),
        g(G_DRIVER, "Unpacked setup files left after drivers were already installed."),
        g(G_DEV, "Downloaded copies of coding packages. They come back only if a project needs them."),
        g(G_UPD, "Old setup files that auto-updating apps keep after updating."),
        g(G_BROWSER, "Only cached page files. You stay logged in, and history, bookmarks and passwords are kept."),
        g(G_APPS, "Web caches, logs and crash files from launchers and apps. Old Roblox versions keep the newest."),
        g(G_WIN, "Temp files, crash reports and Windows Update files that were already installed."),
    ]
}

/// Known process names worth closing so their caches can be cleared.
const CLOSABLE: &[(&str, &str)] = &[
    ("steam", "Steam"),
    ("steamwebhelper", "Steam"),
    ("firefox", "Firefox"),
    ("chrome", "Chrome"),
    ("msedge", "Edge"),
    ("brave", "Brave"),
    ("opera", "Opera"),
    ("vivaldi", "Vivaldi"),
    ("discord", "Discord"),
    ("discordptb", "Discord PTB"),
    ("discordcanary", "Discord Canary"),
    ("battle.net", "Battle.net"),
    ("galaxyclient", "GOG Galaxy"),
    ("galaxyclient helper", "GOG Galaxy"),
    ("galaxycommunication", "GOG Galaxy"),
    ("overwolf", "Overwolf"),
    ("overwolfbrowser", "Overwolf"),
    ("epicgameslauncher", "Epic Games"),
    ("eadesktop", "EA app"),
    ("upc", "Ubisoft Connect"),
    ("robloxplayerbeta", "Roblox"),
    ("robloxstudiobeta", "Roblox Studio"),
    ("nvidia app", "NVIDIA App"),
    ("medal", "Medal"),
];

fn build_items() -> Vec<Item> {
    let l = env("LOCALAPPDATA");
    let r = env("APPDATA");
    let pd = env("ProgramData");
    let pf86 = env("ProgramFiles(x86)");
    let temp = env("TEMP");
    let mut items: Vec<Item> = Vec::new();
    // Folders that must never be a clean target themselves, whatever an env var says.
    let never: Vec<String> = ["SystemRoot", "USERPROFILE", "LOCALAPPDATA", "APPDATA", "ProgramData", "ProgramFiles", "ProgramFiles(x86)", "PUBLIC"]
        .iter()
        .map(|k| env(k).trim_end_matches('\\').to_lowercase())
        .filter(|v| !v.is_empty())
        .collect();
    let mut add = |group: &str, label: &str, path: PathBuf, kind: &str| {
        // A missing env var makes a relative path (the current folder). Refuse those, drive
        // roots and the main system and profile folders.
        let low = path.to_string_lossy().trim_end_matches('\\').to_lowercase();
        let unsafe_target = !path.is_absolute() || path.parent().is_none() || low.ends_with(':') || never.contains(&low) || low.ends_with(r"\users");
        if !unsafe_target && path.exists() {
            let p = path.to_string_lossy().to_string();
            if !items.iter().any(|i| i.id == p) {
                items.push(Item { id: p.clone(), group: group.into(), label: label.into(), path: p, kind: kind.into(), size: 0 });
            }
        }
    };
    let j = |base: &str, rest: &str| Path::new(base).join(rest);

    // GPU shader caches
    add(G_GPU, "NVIDIA DirectX shader cache", j(&l, r"NVIDIA\DXCache"), "inside");
    add(G_GPU, "NVIDIA OpenGL shader cache", j(&l, r"NVIDIA\GLCache"), "inside");
    add(G_GPU, "NVIDIA shared cache", j(&pd, r"NVIDIA Corporation\NV_Cache"), "inside");
    add(G_GPU, "AMD DirectX shader cache", j(&l, r"AMD\DxCache"), "inside");
    add(G_GPU, "AMD DXC shader cache", j(&l, r"AMD\DxcCache"), "inside");
    add(G_GPU, "AMD Vulkan shader cache", j(&l, r"AMD\VkCache"), "inside");
    add(G_GPU, "AMD OpenGL shader cache", j(&l, r"AMD\GLCache"), "inside");
    add(G_GPU, "Intel shader cache", j(&l, r"Intel\ShaderCache"), "inside");
    add(G_GPU, "Windows DirectX shader cache", j(&l, "D3DSCache"), "inside");
    add(G_GPU, "Steam per-game shader cache", j(&pf86, r"Steam\steamapps\shadercache"), "inside");

    // Driver leftovers
    add(G_DRIVER, r"C:\NVIDIA (unpacked driver installers)", PathBuf::from(r"C:\NVIDIA"), "whole");
    add(G_DRIVER, r"C:\AMD (unpacked driver installers)", PathBuf::from(r"C:\AMD"), "whole");
    add(G_DRIVER, "NVIDIA App old driver downloads", j(&pd, r"NVIDIA Corporation\NVIDIA App\UpdateFramework\ota-artifacts"), "inside");
    add(G_DRIVER, "NVIDIA downloader cache", j(&pd, r"NVIDIA Corporation\Downloader"), "inside");

    // Coding caches
    add(G_DEV, "uv cache", j(&l, r"uv\cache"), "inside");
    add(G_DEV, "pip cache", j(&l, r"pip\cache"), "inside");
    add(G_DEV, "npm cache", j(&l, "npm-cache"), "inside");
    add(G_DEV, "Yarn cache", j(&l, r"Yarn\Cache"), "inside");
    add(G_DEV, "NuGet download cache", j(&l, r"NuGet\v3-cache"), "inside");
    add(G_DEV, "Go build cache", j(&l, "go-build"), "inside");

    // Updater leftovers: any %LOCALAPPDATA%\*-updater folder
    if let Ok(rd) = std::fs::read_dir(&l) {
        let mut ups: Vec<_> = rd.filter_map(|e| e.ok()).filter(|e| e.path().is_dir()).collect();
        ups.sort_by_key(|e| e.file_name());
        for e in ups {
            let name = e.file_name().to_string_lossy().to_string();
            if name.to_lowercase().ends_with("-updater") {
                add(G_UPD, &name, e.path(), "inside");
            }
        }
    }

    // Browsers (Chromium family)
    for (name, ud) in [
        ("Chrome", j(&l, r"Google\Chrome\User Data")),
        ("Edge", j(&l, r"Microsoft\Edge\User Data")),
        ("Brave", j(&l, r"BraveSoftware\Brave-Browser\User Data")),
        ("Vivaldi", j(&l, r"Vivaldi\User Data")),
    ] {
        if !ud.exists() {
            continue;
        }
        add(G_BROWSER, &format!("{name} shader cache"), ud.join("ShaderCache"), "inside");
        add(G_BROWSER, &format!("{name} GPU shader cache"), ud.join("GrShaderCache"), "inside");
        if let Ok(rd) = std::fs::read_dir(&ud) {
            for e in rd.filter_map(|e| e.ok()) {
                let pname = e.file_name().to_string_lossy().to_string();
                if pname == "Default" || pname.starts_with("Profile ") {
                    for c in ["Cache", "Code Cache", "GPUCache"] {
                        add(G_BROWSER, &format!("{name} {c} ({pname})"), e.path().join(c), "inside");
                    }
                }
            }
        }
    }
    if let Ok(rd) = std::fs::read_dir(j(&l, "Opera Software")) {
        for e in rd.filter_map(|e| e.ok()) {
            let n = e.file_name().to_string_lossy().to_string();
            add(G_BROWSER, &format!("{n} cache"), e.path().join("Cache"), "inside");
        }
    }
    if let Ok(rd) = std::fs::read_dir(j(&l, r"Mozilla\Firefox\Profiles")) {
        for e in rd.filter_map(|e| e.ok()) {
            let n = e.file_name().to_string_lossy().to_string();
            add(G_BROWSER, &format!("Firefox cache ({n})"), e.path().join("cache2"), "inside");
        }
    }

    // Launchers and apps
    for d in ["discord", "discordptb", "discordcanary"] {
        for c in ["Cache", "Code Cache", "GPUCache"] {
            add(G_APPS, &format!("Discord {c} ({d})"), j(&r, &format!(r"{d}\{c}")), "inside");
        }
    }
    add(G_APPS, "Steam web cache", j(&l, r"Steam\htmlcache"), "inside");
    if let Ok(rd) = std::fs::read_dir(j(&l, r"EpicGamesLauncher\Saved")) {
        for e in rd.filter_map(|e| e.ok()) {
            let n = e.file_name().to_string_lossy().to_string();
            if n.to_lowercase().starts_with("webcache") {
                add(G_APPS, &format!("Epic launcher {n}"), e.path(), "inside");
            }
        }
    }
    add(G_APPS, "Battle.net cache", j(&l, r"Battle.net\Cache"), "inside");
    add(G_APPS, "Battle.net browser cache", j(&l, r"Battle.net\BrowserCaches"), "inside");
    add(G_APPS, "Battle.net agent cache", j(&pd, r"Battle.net\Agent\data\cache"), "inside");
    add(G_APPS, "GOG Galaxy logs", j(&pd, r"GOG.com\Galaxy\logs"), "inside");
    add(G_APPS, "GOG Galaxy web cache", j(&pd, r"GOG.com\Galaxy\webcache"), "inside");
    add(G_APPS, "Overwolf temp", j(&pd, r"Overwolf\Temp"), "inside");
    add(G_APPS, "Overwolf logs", j(&l, r"Overwolf\Log"), "inside");
    add(G_APPS, "Overwolf crash dumps", j(&l, r"Overwolf\CrashDumps"), "inside");
    add(G_APPS, "Overwolf browser cache", j(&l, r"Overwolf\CefBrowserCache\Default\Cache"), "inside");
    add(G_APPS, "Overwolf code cache", j(&l, r"Overwolf\CefBrowserCache\Default\Code Cache"), "inside");
    add(G_APPS, "Medal temp files", PathBuf::from(r"C:\Medal\Temp"), "inside");
    add(G_APPS, "Visual Studio installer cache", j(&pd, r"Microsoft\VisualStudio\Packages"), "inside");

    // Old Roblox versions: keep the newest Player and newest Studio
    if let Ok(rd) = std::fs::read_dir(j(&l, r"Roblox\Versions")) {
        let dirs: Vec<_> = rd.filter_map(|e| e.ok()).filter(|e| e.path().is_dir()).collect();
        let newest = |exe: &str| {
            dirs.iter()
                .filter(|d| d.path().join(exe).exists())
                .max_by_key(|d| d.metadata().and_then(|m| m.modified()).ok())
                .map(|d| d.path())
        };
        let keep: Vec<PathBuf> = [newest("RobloxPlayerBeta.exe"), newest("RobloxStudioBeta.exe")].into_iter().flatten().collect();
        if !keep.is_empty() {
            for d in &dirs {
                if !keep.contains(&d.path()) {
                    add(G_APPS, &format!("Old Roblox version {}", d.file_name().to_string_lossy()), d.path(), "whole");
                }
            }
        }
    }

    // Windows
    if !temp.is_empty() {
        add(G_WIN, "Your Temp folder", PathBuf::from(&temp), "inside");
    }
    add(G_WIN, "Windows Temp folder", PathBuf::from(r"C:\Windows\Temp"), "inside");
    add(G_WIN, "App crash dumps", j(&l, "CrashDumps"), "inside");
    add(G_WIN, "Windows crash minidumps", PathBuf::from(r"C:\Windows\Minidump"), "inside");
    add(G_WIN, "Windows error reports (archive)", j(&pd, r"Microsoft\Windows\WER\ReportArchive"), "inside");
    add(G_WIN, "Windows error reports (queue)", j(&pd, r"Microsoft\Windows\WER\ReportQueue"), "inside");
    add(G_WIN, "Windows Update downloads (already installed)", PathBuf::from(r"C:\Windows\SoftwareDistribution\Download"), "inside");
    add(
        G_WIN,
        "Delivery Optimization (Windows sharing updates with other PCs)",
        PathBuf::from(r"C:\Windows\ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache"),
        "do",
    );
    items
}

/// Only this account's Recycle Bin on C: (a folder named after the account's SID). As admin
/// Telemetry can read every account's folder, but Clear-RecycleBin only empties ours.
fn recycle_bin_size() -> u64 {
    let sid = ps("[Security.Principal.WindowsIdentity]::GetCurrent().User.Value");
    if sid.is_empty() || sid.contains(['\\', '/', '.']) {
        return 0;
    }
    size_of(&Path::new(r"C:\$Recycle.Bin").join(sid.trim()))
}

fn hiberfil_size() -> u64 {
    // Read from the directory listing; opening hiberfil.sys directly is blocked.
    std::fs::read_dir(r"C:\")
        .ok()
        .and_then(|rd| {
            rd.filter_map(|e| e.ok())
                .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case("hiberfil.sys"))
                .and_then(|e| e.metadata().ok())
                .map(|m| m.len())
        })
        .unwrap_or(0)
}

fn open_apps() -> Vec<OpenApp> {
    let running = running_processes();
    let mut out: Vec<OpenApp> = Vec::new();
    for (proc_name, label) in CLOSABLE {
        if running.iter().any(|p| p == proc_name) && !out.iter().any(|o| o.name == *label) {
            out.push(OpenApp { process: proc_name.to_string(), name: label.to_string() });
        }
    }
    out
}

pub(crate) fn do_scan() -> ScanResult {
    let mut items = build_items();
    for it in items.iter_mut() {
        it.size = size_of(Path::new(&it.path));
    }
    items.retain(|i| i.size >= 1024 * 1024);
    ScanResult {
        items,
        groups: groups(),
        recycle_bin: recycle_bin_size(),
        hiberfil: hiberfil_size(),
        windows_old: Path::new(r"C:\Windows.old").exists(),
        open_apps: open_apps(),
    }
}

#[tauri::command]
pub async fn scan() -> Result<ScanResult, String> {
    tauri::async_runtime::spawn_blocking(do_scan).await.map_err(|e| e.to_string())
}

fn close_apps() {
    let running = running_processes();
    let targets: Vec<&str> = CLOSABLE.iter().map(|(p, _)| *p).filter(|p| running.iter().any(|r| r == p)).collect();
    // Only this session's apps, never another signed-in account's. No /T on the force pass:
    // that would also kill games a launcher started, without a chance to save.
    let session = crate::util::session_filter();
    for p in &targets {
        run("taskkill.exe", &["/FI", &session, "/IM", &format!("{p}.exe")]);
    }
    std::thread::sleep(std::time::Duration::from_secs(5));
    for p in &targets {
        run("taskkill.exe", &["/F", "/FI", &session, "/IM", &format!("{p}.exe")]);
    }
    std::thread::sleep(std::time::Duration::from_secs(2));
}

fn free_c() -> u64 {
    disk_space("C:\\").0
}

fn do_clean(app: tauri::AppHandle, req: CleanRequest) -> CleanResult {
    let free_before = free_c();
    let all = build_items();
    let chosen: Vec<Item> = all.into_iter().filter(|i| req.ids.contains(&i.id)).collect();
    let total = chosen.len() + req.close_apps as usize + req.recycle_bin as usize + req.hibernation as usize + req.dism as usize;
    let mut step = 0usize;
    let mut log: Vec<(String, u64)> = Vec::new();
    let mut freed_items = 0u64;
    let emit = |step: usize, label: &str, freed: u64, done: bool| {
        let _ = app.emit("clean-progress", Progress { step, total, label: label.to_string(), freed, done });
    };

    if req.close_apps {
        emit(step, "Closing apps", 0, false);
        close_apps();
        step += 1;
    }

    let touches_wu = chosen.iter().any(|i| i.path.to_lowercase().contains("softwaredistribution"));
    if touches_wu {
        run("net.exe", &["stop", "wuauserv"]);
        run("net.exe", &["stop", "bits"]);
    }

    for it in &chosen {
        emit(step, &it.label, 0, false);
        let p = Path::new(&it.path);
        let before = size_of(p);
        match it.kind.as_str() {
            "whole" => remove_path(p),
            "do" => {
                ps("Delete-DeliveryOptimizationCache -Force");
            }
            _ => clear_inside(p),
        }
        let after = size_of(p);
        let freed = before.saturating_sub(after);
        freed_items += freed;
        step += 1;
        emit(step, &it.label, freed, false);
        log.push((it.label.clone(), freed));
    }

    if touches_wu {
        run("net.exe", &["start", "bits"]);
        run("net.exe", &["start", "wuauserv"]);
    }

    let mut measured = |label: &str, f: &dyn Fn()| {
        emit(step, label, 0, false);
        let b = free_c();
        f();
        std::thread::sleep(std::time::Duration::from_secs(2));
        let freed = free_c().saturating_sub(b);
        step += 1;
        emit(step, label, freed, false);
        log.push((label.to_string(), freed));
    };
    if req.recycle_bin {
        measured("Recycle Bin", &|| {
            ps("Clear-RecycleBin -DriveLetter C -Force");
        });
    }
    if req.hibernation {
        measured("Hibernation file", &|| {
            run("powercfg.exe", &["-h", "off"]);
        });
    }
    if req.dism {
        measured("Old Windows update files (DISM, slow)", &|| {
            run("Dism.exe", &["/Online", "/Cleanup-Image", "/StartComponentCleanup"]);
        });
    }

    let free_after = free_c();
    emit(total, "Done", 0, true);
    CleanResult { free_before, free_after, freed_items, log }
}

#[tauri::command]
pub async fn clean(app: tauri::AppHandle, req: CleanRequest) -> Result<CleanResult, String> {
    tauri::async_runtime::spawn_blocking(move || do_clean(app, req)).await.map_err(|e| e.to_string())
}
