//! "Your connection" on the Speed test page: how this PC is connected, read only, plus a
//! DNS cache flush (ipconfig /flushdns), which only clears Windows' cached name lookups.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Default, Clone, PartialEq)]
pub struct Link {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub desc: String,
    /// true for Wi-Fi
    #[serde(default)]
    pub wifi: bool,
    /// bits per second
    #[serde(default)]
    pub speed: u64,
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub gateway: String,
    #[serde(default)]
    pub dns: Vec<String>,
}

#[derive(Serialize, Debug, Default, PartialEq)]
pub struct Wifi {
    pub ssid: String,
    /// 0 to 100
    pub signal: Option<u32>,
    pub radio: String,
    pub band: String,
}

#[derive(Serialize, Debug, Default)]
pub struct Connection {
    pub links: Vec<Link>,
    pub wifi: Option<Wifi>,
}

/// Pull the Wi-Fi details out of `netsh wlan show interfaces`. Labels are translated on
/// non-English Windows, so values are found by shape where possible.
pub fn parse_wlan(text: &str) -> Option<Wifi> {
    let mut w = Wifi::default();
    let mut connected = false;
    for line in text.lines() {
        let Some((k, v)) = line.split_once(" : ").or_else(|| line.split_once(": ")) else { continue };
        let (k, v) = (k.trim(), v.trim());
        let kl = k.to_lowercase();
        if kl == "ssid" {
            w.ssid = v.to_string();
            connected = true;
        } else if v.ends_with('%') && w.signal.is_none() {
            w.signal = v.trim_end_matches('%').trim().parse().ok();
        } else if v.starts_with("802.11") {
            w.radio = v.to_string();
        } else if (kl.contains("band") || kl.contains("banda") || kl.contains("bande")) && v.contains("GHz") {
            w.band = v.to_string();
        }
    }
    connected.then_some(w)
}

const SCRIPT: &str = r#"
$out = @(Get-NetIPConfiguration | ? { $_.IPv4DefaultGateway -and $_.NetAdapter.Status -eq 'Up' } | % {
  $a = $_.NetAdapter
  [pscustomobject]@{
    name = [string]$a.Name; desc = [string]$a.InterfaceDescription
    wifi = ($a.PhysicalMediaType -match '802\.11' -or $a.NdisPhysicalMedium -eq 9)
    speed = [uint64]$a.ReceiveLinkSpeed
    ip = [string]($_.IPv4Address | Select-Object -First 1).IPAddress
    gateway = [string]($_.IPv4DefaultGateway | Select-Object -First 1).NextHop
    dns = @($_.DNSServer | ? { $_.AddressFamily -eq 2 } | % { $_.ServerAddresses } | Select-Object -Unique)
  }
})
ConvertTo-Json -InputObject $out -Depth 3 -Compress
"#;

#[tauri::command]
pub async fn connection() -> Connection {
    tauri::async_runtime::spawn_blocking(|| {
        let mut links: Vec<Link> = serde_json::from_str(&crate::util::ps(SCRIPT)).unwrap_or_default();
        links.sort_by_key(|l| l.wifi); // cable first
        let wifi = if links.iter().any(|l| l.wifi) {
            parse_wlan(&crate::util::run_out("netsh", &["wlan", "show", "interfaces"]))
        } else {
            None
        };
        Connection { links, wifi }
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn flush_dns() -> bool {
    tauri::async_runtime::spawn_blocking(|| crate::util::run("ipconfig", &["/flushdns"])).await.unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: &str = "
There is 1 interface on the system:

    Name                   : Wi-Fi
    Description            : Intel(R) Wi-Fi 6E AX211 160MHz
    State                  : connected
    SSID                   : Home 5G
    BSSID                  : aa:bb:cc:dd:ee:ff
    Network type           : Infrastructure
    Radio type             : 802.11ax
    Band                   : 5 GHz
    Channel                : 44
    Receive rate (Mbps)    : 1201
    Transmit rate (Mbps)   : 1201
    Signal                 : 87%
";

    #[test]
    fn english() {
        assert_eq!(parse_wlan(EN), Some(Wifi { ssid: "Home 5G".into(), signal: Some(87), radio: "802.11ax".into(), band: "5 GHz".into() }));
    }

    #[test]
    fn german_labels() {
        let de = "    SSID                   : Zuhause\n    Funktyp                : 802.11ac\n    Band                   : 2,4 GHz\n    Signal                 : 42 %\n";
        let w = parse_wlan(de).unwrap();
        assert_eq!((w.ssid.as_str(), w.signal, w.radio.as_str()), ("Zuhause", Some(42), "802.11ac"));
    }

    #[test]
    fn not_connected() {
        assert_eq!(parse_wlan("There is 1 interface on the system:\n    State : disconnected\n"), None);
        assert_eq!(parse_wlan(""), None);
    }

    #[test]
    fn links_json() {
        let l: Vec<Link> = serde_json::from_str(r#"[{"name":"Ethernet","desc":"Realtek","wifi":false,"speed":100000000,"ip":"192.168.1.20","gateway":"192.168.1.1","dns":["1.1.1.1"]}]"#).unwrap();
        assert_eq!(l[0].speed, 100_000_000);
    }
}
