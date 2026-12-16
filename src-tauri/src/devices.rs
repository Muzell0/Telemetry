//! Devices with problems: what Device Manager marks with a yellow warning.
//! Only reads Win32_PnPEntity. Never installs, removes or changes drivers; the UI can only
//! open Device Manager (`OPENABLE` id `devices`).

use serde::{Deserialize, Serialize};

#[derive(Deserialize, Default)]
struct PsDev {
    #[serde(default)]
    name: String,
    #[serde(default)]
    class: String,
    #[serde(default)]
    code: u32,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct DeviceProblem {
    pub name: String,
    pub class: String,
    pub code: u32,
    /// Plain English: what's wrong and what to try.
    pub meaning: String,
    /// Turned off on purpose (code 22), so not really a problem.
    pub disabled: bool,
}

const SCRIPT: &str = r#"
$d = @(Get-CimInstance Win32_PnPEntity -Filter 'ConfigManagerErrorCode <> 0' -ErrorAction SilentlyContinue | ForEach-Object {
  [pscustomobject]@{ name=[string]$_.Name; class=[string]$_.PNPClass; code=[int]$_.ConfigManagerErrorCode }
})
ConvertTo-Json -InputObject $d -Compress
"#;

pub fn explain(code: u32) -> &'static str {
    match code {
        1 | 18 | 28 => "No driver is installed. Windows Update or the maker's website usually has one.",
        3 => "The driver may be damaged, or Windows is low on memory. Restarting often fixes it; if not, reinstall the driver.",
        10 => "The device couldn't start. Update its driver, or unplug it and plug it back in.",
        12 => "The device can't get the resources it needs, often because of a clash with another device.",
        14 | 21 => "Restart your PC to finish setting it up.",
        19 => "Windows' settings for this device are damaged. Reinstalling its driver usually fixes it.",
        22 => "Turned off in Device Manager.",
        24 => "The device isn't there or isn't working. Check that it's plugged in.",
        31 | 39 | 52 => "Windows can't load the driver. Get the latest driver from the maker's website.",
        37 | 41 => "The driver didn't load properly. Reinstall or update it.",
        43 => "Windows stopped it because it reported a problem. Update the driver; if that doesn't help, the device or its cable may be faulty.",
        45 => "Not connected right now.",
        _ => "Windows reports a problem with this device. Open Device Manager for details.",
    }
}

fn summarize(list: Vec<PsDev>) -> Vec<DeviceProblem> {
    let mut out: Vec<DeviceProblem> = list
        .into_iter()
        .filter(|d| d.code != 0 && d.code != 45 && !d.name.trim().is_empty())
        .map(|d| DeviceProblem {
            name: d.name.trim().to_string(),
            class: d.class,
            meaning: explain(d.code).to_string(),
            disabled: d.code == 22,
            code: d.code,
        })
        .collect();
    // Real problems first.
    out.sort_by(|a, b| a.disabled.cmp(&b.disabled).then(a.name.cmp(&b.name)));
    out
}

#[tauri::command]
pub async fn device_problems() -> Vec<DeviceProblem> {
    tauri::async_runtime::spawn_blocking(|| summarize(serde_json::from_str(&crate::util::ps(SCRIPT)).unwrap_or_default()))
        .await
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_and_filters() {
        let v: Vec<PsDev> = serde_json::from_str(
            r#"[{"name":"Old USB thing","class":"USB","code":45},{"name":"Webcam","class":"Camera","code":22},{"name":"PCI Device","class":"","code":28},{"name":" ","code":10}]"#,
        )
        .unwrap();
        let s = summarize(v);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].name, "PCI Device");
        assert!(s[0].meaning.contains("No driver"));
        assert!(s[1].disabled);
    }

    #[test]
    fn empty() {
        assert!(summarize(serde_json::from_str::<Vec<PsDev>>("[]").unwrap()).is_empty());
    }
}
