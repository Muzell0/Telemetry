//! Security status for the Windows page: antivirus, virus definitions, last scan, firewall.
//! Only reads (Security Center, Defender status, firewall profiles). Never changes anything.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Antivirus {
    pub name: String,
    pub on: bool,
    /// Security Center says its definitions are out of date.
    pub outdated: bool,
}

#[derive(Serialize, Debug, Default)]
pub struct Security {
    pub antivirus: Vec<Antivirus>,
    /// Microsoft Defender details, when Defender is the one running.
    pub defender_realtime: Option<bool>,
    /// When the definitions were last updated, seconds since 1970.
    pub defs_updated: Option<i64>,
    /// Newest quick or full scan, seconds since 1970.
    pub last_scan: Option<i64>,
    /// Firewall profiles (Domain, Private, Public) and whether each is on.
    pub firewall: Vec<(String, bool)>,
}

#[derive(Deserialize, Default)]
struct PsAv {
    #[serde(default)]
    name: String,
    #[serde(default)]
    state: i64,
}

#[derive(Deserialize, Default)]
struct PsFw {
    #[serde(default)]
    name: String,
    #[serde(default)]
    on: bool,
}

#[derive(Deserialize, Default)]
struct PsOut {
    #[serde(default)]
    av: Vec<PsAv>,
    #[serde(default)]
    realtime: Option<bool>,
    #[serde(default)]
    defs: Option<i64>,
    #[serde(default)]
    quick: Option<i64>,
    #[serde(default)]
    full: Option<i64>,
    #[serde(default)]
    fw: Vec<PsFw>,
}

const SCRIPT: &str = r#"
function secs($d) { if ($d -and $d.Year -gt 2000) { [int64](([DateTimeOffset]$d.ToUniversalTime()).ToUnixTimeSeconds()) } else { $null } }
$av = @(Get-CimInstance -Namespace root/SecurityCenter2 -ClassName AntiVirusProduct -ErrorAction SilentlyContinue | ForEach-Object { [pscustomobject]@{ name=[string]$_.displayName; state=[int64]$_.productState } })
$mp = Get-MpComputerStatus -ErrorAction SilentlyContinue
$fw = @(Get-NetFirewallProfile -ErrorAction SilentlyContinue | ForEach-Object { [pscustomobject]@{ name=[string]$_.Name; on=[bool]$_.Enabled } })
$o = [ordered]@{ av=$av; fw=$fw }
if ($mp) { $o.realtime = [bool]$mp.RealTimeProtectionEnabled; $o.defs = secs $mp.AntivirusSignatureLastUpdated; $o.quick = secs $mp.QuickScanEndTime; $o.full = secs $mp.FullScanEndTime }
[pscustomobject]$o | ConvertTo-Json -Depth 3 -Compress
"#;

/// Security Center's productState: bit 0x1000 means scanning is on, bit 0x10 means
/// the definitions are out of date.
fn decode(state: i64) -> (bool, bool) {
    (state & 0x1000 != 0, state & 0x10 != 0)
}

fn summarize(o: PsOut) -> Security {
    let mut antivirus: Vec<Antivirus> = Vec::new();
    for a in o.av {
        let name = a.name.trim().to_string();
        if name.is_empty() || antivirus.iter().any(|x| x.name.eq_ignore_ascii_case(&name)) {
            continue;
        }
        let (on, outdated) = decode(a.state);
        antivirus.push(Antivirus { name, on, outdated });
    }
    // Running ones first.
    antivirus.sort_by_key(|a| !a.on);
    Security {
        antivirus,
        defender_realtime: o.realtime,
        defs_updated: o.defs.filter(|&t| t > 0),
        last_scan: o.quick.into_iter().chain(o.full).filter(|&t| t > 0).max(),
        firewall: o.fw.into_iter().filter(|f| !f.name.is_empty()).map(|f| (f.name, f.on)).collect(),
    }
}

#[tauri::command]
pub async fn security() -> Security {
    tauri::async_runtime::spawn_blocking(|| {
        let out = crate::util::ps(SCRIPT);
        summarize(serde_json::from_str(&out).unwrap_or_default())
    })
    .await
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_states() {
        assert_eq!(decode(397568), (true, false)); // Defender on, up to date
        assert_eq!(decode(393472), (false, false)); // off
        assert_eq!(decode(397584), (true, true)); // on, old definitions
    }

    #[test]
    fn summarizes() {
        let o: PsOut = serde_json::from_str(
            r#"{"av":[{"name":"Windows Defender","state":393472},{"name":"Bitdefender","state":397312},{"name":"Windows Defender","state":393472}],"fw":[{"name":"Domain","on":true},{"name":"Public","on":false}],"realtime":false,"defs":1700000000,"quick":1700001000,"full":1690000000}"#,
        )
        .unwrap();
        let s = summarize(o);
        assert_eq!(s.antivirus.len(), 2);
        assert_eq!(s.antivirus[0].name, "Bitdefender");
        assert!(s.antivirus[0].on && !s.antivirus[1].on);
        assert_eq!(s.last_scan, Some(1700001000));
        assert_eq!(s.firewall[1], ("Public".to_string(), false));
    }

    #[test]
    fn empty() {
        let s = summarize(serde_json::from_str("{}").unwrap());
        assert!(s.antivirus.is_empty() && s.firewall.is_empty() && s.last_scan.is_none());
    }
}
