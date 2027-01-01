//! Built-in updater, for both the installed app and the portable Telemetry.exe.
//!
//! On launch the app reads latest.json from the repo's "latest" release. If it names a
//! newer version, the UI offers an update. Installing downloads the new exe next to the
//! running one, and only uses it if:
//!   - latest.json is signed with the private key that only the repo's build has
//!     (the public half is PUBLIC_KEY below), and
//!   - the downloaded file's SHA-256 matches the signed one, and
//!   - the version is newer than this one (no downgrades).
//! Then it renames the running exe to Telemetry.old (Windows allows renaming a running
//! exe), puts the new one in its place, starts it and quits. The .old file is removed on
//! the next launch. Nothing else on the PC is touched.
//!
//! Installed copies (an uninstall.exe from the installer sits next to the exe) instead get
//! Telemetry-Setup.exe, checked the same way against its own signed hash, saved inside the
//! install folder (only admins can write there) and run in passive mode with /UPDATE, so
//! Windows' Installed apps list shows the right version. A small hidden PowerShell waits for
//! Telemetry to close, runs the installer, deletes it and opens Telemetry again.

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const BASE: &str = "https://github.com/Muzell0/Telemetry/releases/download/latest";
/// Public half of the update signing key (the private half is the TELEMETRY_UPDATE_KEY
/// repo secret, used by scripts/sign_update.py in CI).
const PUBLIC_KEY: &str = "ecb48886562d412827304421f71461bd283f5206ceac68061e908379bf956d80";

#[derive(Deserialize, Clone, Debug)]
pub struct Manifest {
    pub version: String,
    pub sha256: String,
    pub sig: String,
    /// Installer hash and signature. Missing in manifests from before 0.10.3.
    #[serde(default)]
    pub setup_sha256: String,
    #[serde(default)]
    pub setup_sig: String,
}

/// Name of the verified installer while it waits to run, inside the install folder.
pub const SETUP_NAME: &str = "update-setup.exe";

#[derive(Serialize)]
pub struct UpdateInfo {
    pub current: String,
    /// Set only when a newer, correctly signed version is out.
    pub latest: Option<String>,
}

fn base() -> String {
    std::env::var("TELEMETRY_UPDATE_URL").unwrap_or_else(|_| BASE.into())
}

/// What gets signed. Must match payload() in scripts/sign_update.py.
fn payload(version: &str, sha256: &str) -> String {
    format!("telemetry-update\n{version}\n{sha256}\n")
}

/// What gets signed for the installer. Must match setup_payload() in scripts/sign_update.py.
fn setup_payload(version: &str, sha256: &str) -> String {
    format!("telemetry-setup\n{version}\n{sha256}\n")
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

fn verify(msg: &str, sig_hex: &str, key_hex: &str) -> bool {
    let (Some(k), Some(s)) = (unhex(key_hex), unhex(sig_hex)) else { return false };
    let (Ok(k), Ok(s)) = (<[u8; 32]>::try_from(k), <[u8; 64]>::try_from(s)) else { return false };
    let Ok(vk) = VerifyingKey::from_bytes(&k) else { return false };
    vk.verify(msg.as_bytes(), &Signature::from_bytes(&s)).is_ok()
}

/// True if the manifest was signed by the key whose public half is `key_hex`.
pub fn signed(m: &Manifest, key_hex: &str) -> bool {
    verify(&payload(&m.version, &m.sha256.to_lowercase()), &m.sig, key_hex)
}

/// True if the manifest also carries a correctly signed installer hash.
pub fn setup_signed(m: &Manifest, key_hex: &str) -> bool {
    !m.setup_sha256.is_empty() && verify(&setup_payload(&m.version, &m.setup_sha256.to_lowercase()), &m.setup_sig, key_hex)
}

fn parts(v: &str) -> Option<(u64, u64, u64)> {
    let mut it = v.trim().trim_start_matches('v').split(['.', '-', '+']);
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?))
}

/// True if `a` is a newer version than `b`.
pub fn newer(a: &str, b: &str) -> bool {
    matches!((parts(a), parts(b)), (Some(x), Some(y)) if x > y)
}

fn curl() -> Command {
    let mut cmd = Command::new(crate::speedtest::curl_path());
    cmd.args(["-s", "-f", "-L", "-A", "Telemetry"]).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

/// The newest signed release, if it is newer than `current`.
fn check(base: &str, current: &str, key: &str) -> Option<Manifest> {
    let out = curl().args(["--max-time", "15", &format!("{base}/latest.json")]).output().ok()?;
    if !out.status.success() {
        return None; // offline, or downloads aren't public yet
    }
    let m: Manifest = serde_json::from_slice(&out.stdout).ok()?;
    (signed(&m, key) && newer(&m.version, current)).then_some(m)
}

fn sha256_file(p: &Path) -> Option<String> {
    let bytes = std::fs::read(p).ok()?;
    Some(Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect())
}

/// Download the update next to `exe`, check it and swap it in. Returns the new version.
fn install(base: &str, exe: &Path, current: &str, key: &str) -> Result<String, String> {
    let m = check(base, current, key).ok_or("No newer version was found. Check your internet and try again.")?;
    let tmp = exe.with_extension("download");
    let _ = std::fs::remove_file(&tmp);
    let ok = curl()
        .args(["--max-time", "600", "-o"])
        .arg(&tmp)
        .arg(format!("{base}/Telemetry.exe"))
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let good = ok && sha256_file(&tmp).is_some_and(|h| h.eq_ignore_ascii_case(m.sha256.trim()));
    if !good {
        let _ = std::fs::remove_file(&tmp);
        return Err(if ok {
            "The download didn't match the signed release, so it wasn't used. Try again later.".into()
        } else {
            "Couldn't download the update. Check your internet and try again.".into()
        });
    }
    let old = exe.with_extension("old");
    let _ = std::fs::remove_file(&old);
    if let Err(e) = std::fs::rename(exe, &old) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Couldn't replace Telemetry in its folder: {e}"));
    }
    if let Err(e) = std::fs::rename(&tmp, exe) {
        let _ = std::fs::rename(&old, exe); // put the old one back
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Couldn't replace Telemetry in its folder: {e}"));
    }
    Ok(m.version)
}

/// True when Telemetry was put here by the installer.
pub fn installed(exe: &Path) -> bool {
    exe.parent().is_some_and(|d| d.join("uninstall.exe").is_file())
}

/// Download the installer into the install folder and check it. Returns its path and version.
fn fetch_setup(base: &str, exe: &Path, current: &str, key: &str) -> Result<Option<(PathBuf, String)>, String> {
    let m = check(base, current, key).ok_or("No newer version was found. Check your internet and try again.")?;
    if !setup_signed(&m, key) {
        return Ok(None); // an older release without a signed installer: use the exe swap
    }
    let dir = exe.parent().ok_or("Couldn't find Telemetry's folder.")?;
    let setup = dir.join(SETUP_NAME);
    let _ = std::fs::remove_file(&setup);
    let ok = curl()
        .args(["--max-time", "600", "-o"])
        .arg(&setup)
        .arg(format!("{base}/Telemetry-Setup.exe"))
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok && sha256_file(&setup).is_some_and(|h| h.eq_ignore_ascii_case(m.setup_sha256.trim())) {
        return Ok(Some((setup, m.version)));
    }
    let _ = std::fs::remove_file(&setup);
    Err(if ok {
        "The download didn't match the signed release, so it wasn't used. Try again later.".into()
    } else {
        "Couldn't download the update. Check your internet and try again.".into()
    })
}

/// Hidden helper: wait for Telemetry to close, run the installer quietly, clean up, reopen.
fn run_setup(setup: &Path, exe: &Path) -> Result<(), String> {
    use crate::util::psq;
    let script = format!(
        "Wait-Process -Id {pid} -Timeout 60 -ErrorAction SilentlyContinue; \
         Start-Process -FilePath {setup} -ArgumentList '/P','/UPDATE' -Wait; \
         Remove-Item -LiteralPath {setup} -Force -ErrorAction SilentlyContinue; \
         Start-Process -FilePath {exe}",
        pid = std::process::id(),
        setup = psq(&setup.to_string_lossy()),
        exe = psq(&exe.to_string_lossy()),
    );
    let mut cmd = Command::new(crate::util::sys_exe("powershell.exe"));
    cmd.args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_0008); // CREATE_NO_WINDOW | DETACHED_PROCESS
    }
    cmd.spawn().map(|_| ()).map_err(|e| format!("Couldn't start the installer: {e}"))
}

fn this_exe() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

/// Remove the previous version left behind by an update. It may still be closing, so retry.
pub fn cleanup() {
    let Some(old) = this_exe().map(|e| e.with_extension("old")) else { return };
    if !old.exists() {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..20 {
            if std::fs::remove_file(&old).is_ok() || !old.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    });
}

/// True when this copy was put in place by the installer (shown in Settings and the report).
#[tauri::command]
pub fn app_installed() -> bool {
    this_exe().is_some_and(|e| installed(&e))
}

#[tauri::command]
pub async fn app_update_check(app: tauri::AppHandle) -> UpdateInfo {
    let current = app.package_info().version.to_string();
    let c = current.clone();
    let latest = tauri::async_runtime::spawn_blocking(move || check(&base(), &c, PUBLIC_KEY).map(|m| m.version))
        .await
        .ok()
        .flatten();
    UpdateInfo { current, latest }
}

#[tauri::command]
pub async fn app_update_install(app: tauri::AppHandle) -> Result<(), String> {
    let current = app.package_info().version.to_string();
    let exe = this_exe().ok_or("Couldn't find where Telemetry is running from.")?;
    let e = exe.clone();
    let c = current.clone();
    if installed(&exe) {
        let got = tauri::async_runtime::spawn_blocking(move || fetch_setup(&base(), &e, &c, PUBLIC_KEY))
            .await
            .map_err(|e| e.to_string())??;
        if let Some((setup, _)) = got {
            run_setup(&setup, &exe)?;
            app.exit(0);
            return Ok(());
        }
    }
    let e = exe.clone();
    tauri::async_runtime::spawn_blocking(move || install(&base(), &e, &current, PUBLIC_KEY))
        .await
        .map_err(|e| e.to_string())??;
    Command::new(&exe).spawn().map_err(|e| format!("Updated, but couldn't restart. Open Telemetry again. ({e})"))?;
    app.exit(0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }
    fn test_key() -> (SigningKey, String) {
        let k = SigningKey::from_bytes(&[7u8; 32]);
        let p = hex(k.verifying_key().as_bytes());
        (k, p)
    }
    fn manifest(k: &SigningKey, version: &str, sha: &str) -> Manifest {
        Manifest {
            version: version.into(),
            sha256: sha.into(),
            sig: hex(&k.sign(payload(version, sha).as_bytes()).to_bytes()),
            setup_sha256: String::new(),
            setup_sig: String::new(),
        }
    }
    fn with_setup(k: &SigningKey, mut m: Manifest, sha: &str) -> Manifest {
        m.setup_sig = hex(&k.sign(setup_payload(&m.version, sha).as_bytes()).to_bytes());
        m.setup_sha256 = sha.into();
        m
    }

    #[test]
    fn setup_signatures() {
        let (k, p) = test_key();
        let m = manifest(&k, "0.11.0", "ab");
        assert!(!setup_signed(&m, &p)); // old manifests have none
        let m = with_setup(&k, m, "cd");
        assert!(setup_signed(&m, &p) && signed(&m, &p));
        // The exe signature can't stand in for the installer's, or the other way round.
        assert!(!setup_signed(&Manifest { setup_sig: m.sig.clone(), setup_sha256: m.sha256.clone(), ..m.clone() }, &p));
        assert!(!setup_signed(&Manifest { setup_sha256: "ef".into(), ..m.clone() }, &p));
        assert!(!setup_signed(&m, PUBLIC_KEY));
        // Old manifests without the new fields still parse.
        let old: Manifest = serde_json::from_str(r#"{"version":"0.9.0","sha256":"ab","sig":"00"}"#).unwrap();
        assert!(old.setup_sha256.is_empty());
    }

    #[test]
    fn installed_detection() {
        let d = std::env::temp_dir().join(format!("telemetry-inst-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let exe = d.join("telemetry.exe");
        assert!(!installed(&exe));
        std::fs::write(d.join("uninstall.exe"), b"x").unwrap();
        assert!(installed(&exe));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn versions() {
        assert!(newer("0.5.1", "0.5.0"));
        assert!(newer("1.0.0", "0.9.9"));
        assert!(newer("0.10.0", "0.9.0"));
        assert!(!newer("0.5.0", "0.5.0"));
        assert!(!newer("0.4.9", "0.5.0"));
        assert!(!newer("junk", "0.5.0"));
    }

    #[test]
    fn signatures() {
        let (k, p) = test_key();
        let m = manifest(&k, "0.6.0", "ab");
        assert!(signed(&m, &p));
        // Changing the version or hash breaks the signature.
        assert!(!signed(&Manifest { version: "9.9.9".into(), ..m.clone() }, &p));
        assert!(!signed(&Manifest { sha256: "cd".into(), ..m.clone() }, &p));
        // Another key's signature isn't accepted.
        assert!(!signed(&m, PUBLIC_KEY));
        assert!(!signed(&Manifest { sig: "zz".into(), ..m }, &p));
    }

    /// Full update against a local web server. Set TELEMETRY_UPDATE_TEST_DIR to an empty
    /// folder served at TELEMETRY_UPDATE_TEST_URL (python3 -m http.server).
    #[test]
    fn end_to_end() {
        let (Ok(dir), Ok(url)) = (std::env::var("TELEMETRY_UPDATE_TEST_DIR"), std::env::var("TELEMETRY_UPDATE_TEST_URL")) else {
            return;
        };
        let (k, p) = test_key();
        let dir = Path::new(&dir);
        let new_exe = b"new version bytes".repeat(1000);
        std::fs::write(dir.join("Telemetry.exe"), &new_exe).unwrap();
        let sha = hex(&Sha256::digest(&new_exe));
        let write = |m: &Manifest| {
            std::fs::write(
                dir.join("latest.json"),
                format!(
                    r#"{{"version":"{}","sha256":"{}","sig":"{}","setup_sha256":"{}","setup_sig":"{}"}}"#,
                    m.version, m.sha256, m.sig, m.setup_sha256, m.setup_sig
                ),
            )
            .unwrap()
        };
        let app = std::env::temp_dir().join(format!("telemetry-upd-{}", std::process::id()));
        std::fs::create_dir_all(&app).unwrap();
        let exe = app.join("Telemetry.exe");

        // Same version: nothing offered.
        write(&manifest(&k, "0.5.0", &sha));
        assert!(check(&url, "0.5.0", &p).is_none());
        // Signed with another key: refused.
        write(&manifest(&SigningKey::from_bytes(&[9u8; 32]), "0.6.0", &sha));
        assert!(check(&url, "0.5.0", &p).is_none());
        // Signed, but the file on the server isn't the signed one: refused, old exe kept.
        std::fs::write(&exe, b"old").unwrap();
        write(&manifest(&k, "0.6.0", &"0".repeat(64)));
        assert!(install(&url, &exe, "0.5.0", &p).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        assert!(!exe.with_extension("download").exists());
        // The real thing.
        write(&manifest(&k, "0.6.0", &sha));
        assert_eq!(install(&url, &exe, "0.5.0", &p).unwrap(), "0.6.0");
        assert_eq!(std::fs::read(&exe).unwrap(), new_exe);
        assert_eq!(std::fs::read(exe.with_extension("old")).unwrap(), b"old");

        // Installed copy: the installer is fetched and checked instead.
        let setup_bytes = b"installer bytes".repeat(500);
        std::fs::write(dir.join("Telemetry-Setup.exe"), &setup_bytes).unwrap();
        let ssha = hex(&Sha256::digest(&setup_bytes));
        // No signed installer in the manifest: falls back to the exe swap.
        write(&manifest(&k, "0.7.0", &sha));
        assert!(fetch_setup(&url, &exe, "0.6.0", &p).unwrap().is_none());
        // Wrong installer hash: refused and nothing left behind.
        write(&with_setup(&k, manifest(&k, "0.7.0", &sha), &"0".repeat(64)));
        assert!(fetch_setup(&url, &exe, "0.6.0", &p).is_err());
        assert!(!app.join(SETUP_NAME).exists());
        // The real thing.
        write(&with_setup(&k, manifest(&k, "0.7.0", &sha), &ssha));
        let (path, v) = fetch_setup(&url, &exe, "0.6.0", &p).unwrap().unwrap();
        assert_eq!((path, v.as_str()), (app.join(SETUP_NAME), "0.7.0"));
        assert_eq!(std::fs::read(app.join(SETUP_NAME)).unwrap(), setup_bytes);
        let _ = std::fs::remove_dir_all(&app);
    }

    /// Checks a latest.json made by scripts/sign_update.py against the real public key.
    /// Set TELEMETRY_UPDATE_SIGNED_JSON to its path.
    #[test]
    fn real_key_matches_ci_script() {
        let Ok(p) = std::env::var("TELEMETRY_UPDATE_SIGNED_JSON") else { return };
        let m: Manifest = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
        // TELEMETRY_UPDATE_TEST_KEY=1 means it was signed with the test key (07 repeated).
        let key = if std::env::var("TELEMETRY_UPDATE_TEST_KEY").is_ok() { test_key().1 } else { PUBLIC_KEY.to_string() };
        assert!(signed(&m, &key));
        if !m.setup_sha256.is_empty() {
            assert!(setup_signed(&m, &key));
        }
    }
}
