//! Battery health for laptops, from Windows' own battery report (powercfg /batteryreport).
//! Read only: the report is written to a temp file, read, then deleted.

use serde::Serialize;

#[derive(Serialize, Debug, Default, PartialEq)]
pub struct Battery {
    pub name: String,
    pub maker: String,
    pub chemistry: String,
    /// milliwatt hours
    pub design: u64,
    pub full: u64,
    pub cycles: Option<u64>,
    /// full / design, in percent
    pub health: u32,
}

#[derive(Serialize, Debug, Default)]
pub struct BatteryInfo {
    pub batteries: Vec<Battery>,
    /// Current charge in percent, if known.
    pub charge: Option<u32>,
    pub plugged_in: Option<bool>,
}

/// Text of every <tag>...</tag> inside `xml`, in order.
fn tags<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(a) = rest.find(&open) {
        let after = &rest[a + open.len()..];
        let Some(b) = after.find(&close) else { break };
        out.push(&after[..b]);
        rest = &after[b + close.len()..];
    }
    out
}

fn first(xml: &str, tag: &str) -> String {
    tags(xml, tag).first().map(|s| s.trim().to_string()).unwrap_or_default()
}

pub fn parse_report(xml: &str) -> Vec<Battery> {
    let Some(list) = tags(xml, "Batteries").into_iter().next() else { return vec![] };
    tags(list, "Battery")
        .into_iter()
        .filter_map(|b| {
            let design: u64 = first(b, "DesignCapacity").parse().ok()?;
            let full: u64 = first(b, "FullChargeCapacity").parse().ok()?;
            if design == 0 {
                return None;
            }
            let cycles = first(b, "CycleCount").parse().ok().filter(|&c| c > 0);
            Some(Battery {
                name: first(b, "Id"),
                maker: first(b, "Manufacturer"),
                chemistry: first(b, "Chemistry"),
                design,
                full,
                cycles,
                health: ((full as f64 / design as f64) * 100.0).round().min(100.0) as u32,
            })
        })
        .collect()
}

#[tauri::command]
pub async fn battery() -> BatteryInfo {
    tauri::async_runtime::spawn_blocking(|| {
        let path = std::env::temp_dir().join(format!("telemetry-battery-{}.xml", std::process::id()));
        let p = path.to_string_lossy().to_string();
        crate::util::run("powercfg", &["/batteryreport", "/xml", "/output", &p]);
        let xml = std::fs::read(&path).map(|b| decode(&b)).unwrap_or_default();
        let _ = std::fs::remove_file(&path);
        let batteries = parse_report(&xml);
        if batteries.is_empty() {
            return BatteryInfo::default();
        }
        let live = crate::util::ps("$b = Get-CimInstance Win32_Battery | Select-Object -First 1; \"$($b.EstimatedChargeRemaining) $($b.BatteryStatus)\"");
        let mut it = live.split_whitespace();
        let charge = it.next().and_then(|x| x.parse().ok());
        // BatteryStatus 2 = on AC power, 1 = discharging
        let plugged_in = it.next().and_then(|x| x.parse::<u32>().ok()).map(|s| s != 1);
        BatteryInfo { batteries, charge, plugged_in }
    })
    .await
    .unwrap_or_default()
}

/// The report is UTF-16 (with a byte order mark) on most PCs, UTF-8 on some.
fn decode(b: &[u8]) -> String {
    if b.len() >= 2 && b[0] == 0xFF && b[1] == 0xFE {
        let u: Vec<u16> = b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u)
    } else {
        String::from_utf8_lossy(b).trim_start_matches('\u{feff}').to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<BatteryReport xmlns="http://schemas.microsoft.com/battery/2012">
  <Batteries>
    <Battery>
      <Id>DELL 9JRV083</Id>
      <Manufacturer>SMP</Manufacturer>
      <SerialNumber>123</SerialNumber>
      <Chemistry>LiP</Chemistry>
      <LongTerm>1</LongTerm>
      <DesignCapacity>56000</DesignCapacity>
      <FullChargeCapacity>41720</FullChargeCapacity>
      <CycleCount>312</CycleCount>
    </Battery>
  </Batteries>
  <RuntimeEstimates><FullChargeCapacity>1</FullChargeCapacity></RuntimeEstimates>
</BatteryReport>"#;

    #[test]
    fn parses_report() {
        let b = parse_report(SAMPLE);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].name, "DELL 9JRV083");
        assert_eq!((b[0].design, b[0].full, b[0].cycles, b[0].health), (56000, 41720, Some(312), 75));
    }

    #[test]
    fn desktop_has_none() {
        assert!(parse_report("<BatteryReport><Batteries></Batteries></BatteryReport>").is_empty());
        assert!(parse_report("").is_empty());
    }

    #[test]
    fn utf16_report() {
        let mut b = vec![0xFF, 0xFE];
        for u in SAMPLE.encode_utf16() {
            b.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(parse_report(&decode(&b))[0].health, 75);
    }
}
