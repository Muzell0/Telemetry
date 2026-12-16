//! What wakes the PC: recent wake ups and their source, plus the devices allowed to wake it.
//! Only reads (the Power-Troubleshooter event log and `powercfg /devicequery wake_armed`).

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Wake {
    /// seconds since 1970
    pub when: i64,
    #[serde(default)]
    pub source: String,
}

#[derive(Serialize, Debug, Default)]
pub struct WakeInfo {
    pub wakes: Vec<Wake>,
    /// Devices Windows lets wake the PC (mouse, keyboard, network adapter...).
    pub armed: Vec<String>,
}

const SCRIPT: &str = r#"
$w = @(Get-WinEvent -FilterHashtable @{LogName='System'; ProviderName='Microsoft-Windows-Power-Troubleshooter'; Id=1} -MaxEvents 15 -ErrorAction SilentlyContinue | ForEach-Object {
  $d = ([xml]$_.ToXml()).Event.EventData.Data
  $src = ($d | Where-Object { $_.Name -eq 'WakeSourceText' }).'#text'
  [pscustomobject]@{ when=[int64](([DateTimeOffset]$_.TimeCreated.ToUniversalTime()).ToUnixTimeSeconds()); source=[string]$src }
})
ConvertTo-Json -InputObject $w -Compress
"#;

/// `powercfg /devicequery wake_armed` prints one device per line, or a single "NONE" style
/// word in the local language when there are none.
pub fn parse_armed(out: &str) -> Vec<String> {
    let lines: Vec<String> = out.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    if lines.len() == 1 && !lines[0].contains(' ') && lines[0].chars().all(|c| c.is_alphabetic()) {
        return vec![]; // "NONE", "KEINE", "AUCUN"...
    }
    let mut v: Vec<String> = Vec::new();
    for l in lines {
        if !v.contains(&l) {
            v.push(l);
        }
    }
    v
}

#[tauri::command]
pub async fn wake_info() -> WakeInfo {
    tauri::async_runtime::spawn_blocking(|| {
        let wakes: Vec<Wake> = serde_json::from_str(&crate::util::ps(SCRIPT)).unwrap_or_default();
        let armed = parse_armed(&crate::util::run_out("powercfg", &["/devicequery", "wake_armed"]));
        WakeInfo { wakes, armed }
    })
    .await
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn armed() {
        assert!(parse_armed("NONE\r\n").is_empty());
        assert!(parse_armed("").is_empty());
        let v = parse_armed("HID Keyboard Device\r\nHID-compliant mouse\r\nIntel(R) Ethernet Connection (17) I219-V\r\nHID Keyboard Device\r\n");
        assert_eq!(v.len(), 3);
        assert_eq!(v[1], "HID-compliant mouse");
    }

    #[test]
    fn parses_wakes() {
        // The script casts the source with [string], so a missing one arrives as "".
        let w: Vec<Wake> = serde_json::from_str(r#"[{"when":1700000000,"source":"Device -USB Composite Device"},{"when":1690000000,"source":""}]"#).unwrap();
        assert_eq!(w.len(), 2);
        assert!(w[0].source.contains("USB") && w[1].source.is_empty());
    }
}
