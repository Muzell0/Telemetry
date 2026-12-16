//! How long Windows took to start, from its own Diagnostics-Performance log (event 100).
//! Read only.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Boot {
    /// seconds since 1970
    pub when: i64,
    /// total start time, milliseconds (power on to a usable desktop)
    pub ms: u64,
    /// the part after sign in (startup apps loading), milliseconds
    #[serde(default)]
    pub after_ms: u64,
}

const SCRIPT: &str = r#"
$epoch = [DateTime]'1970-01-01'
$out = @(Get-WinEvent -FilterHashtable @{ LogName='Microsoft-Windows-Diagnostics-Performance/Operational'; Id=100 } -MaxEvents 10 | % {
  $x = [xml]$_.ToXml(); $d = @{}; $x.Event.EventData.Data | % { $d[$_.Name] = $_.'#text' }
  [pscustomobject]@{ when=[long]($_.TimeCreated.ToUniversalTime() - $epoch).TotalSeconds; ms=[uint64]$d['BootTime']; after_ms=[uint64]$d['BootPostBootTime'] }
})
ConvertTo-Json -InputObject $out -Compress
"#;

/// Newest first, junk readings dropped.
pub fn clean(mut v: Vec<Boot>) -> Vec<Boot> {
    v.retain(|b| b.ms > 0 && b.ms < 30 * 60 * 1000);
    v.sort_by(|a, b| b.when.cmp(&a.when));
    v
}

#[tauri::command]
pub async fn boot_times() -> Vec<Boot> {
    tauri::async_runtime::spawn_blocking(|| clean(serde_json::from_str(&crate::util::ps(SCRIPT)).unwrap_or_default()))
        .await
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_and_drops_junk() {
        let v: Vec<Boot> = serde_json::from_str(r#"[{"when":1,"ms":40000,"after_ms":9000},{"when":3,"ms":0},{"when":2,"ms":35000,"after_ms":5000},{"when":4,"ms":99999999}]"#).unwrap();
        let c = clean(v);
        assert_eq!(c.iter().map(|b| b.when).collect::<Vec<_>>(), vec![2, 1]);
    }
}
