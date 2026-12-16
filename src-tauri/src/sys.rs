use crate::util::{disk_space, ps};
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
pub struct DriveSpace {
    pub letter: String,
    pub free: u64,
    pub total: u64,
}

#[derive(Serialize)]
pub struct Overview {
    pub drives: Vec<DriveSpace>,
}

/// Free and total space for every drive letter that exists.
#[tauri::command]
pub fn overview() -> Overview {
    let mut drives = Vec::new();
    for c in b'C'..=b'Z' {
        let root = format!("{}:\\", c as char);
        let (free, total) = disk_space(&root);
        if total > 0 {
            drives.push(DriveSpace { letter: format!("{}:", c as char), free, total });
        }
    }
    Overview { drives }
}

fn json(script: &str) -> Value {
    let out = ps(script);
    serde_json::from_str(&out).unwrap_or(Value::Null)
}

const SPECS_PS: &str = r#"
$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1 @{n='name';e={$_.Name.Trim()}}, @{n='cores';e={$_.NumberOfCores}}, @{n='threads';e={$_.NumberOfLogicalProcessors}}, @{n='maxMhz';e={$_.MaxClockSpeed}}, @{n='socket';e={$_.SocketDesignation}}
$vram = @{}
Get-ChildItem 'HKLM:\SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}' | ForEach-Object {
  $p = Get-ItemProperty $_.PSPath
  if ($p.DriverDesc -and $p.'HardwareInformation.qwMemorySize') { $vram[$p.DriverDesc] = [int64]$p.'HardwareInformation.qwMemorySize' }
}
$gpu = @(Get-CimInstance Win32_VideoController | ForEach-Object {
  $mem = [int64]$_.AdapterRAM; if ($vram.ContainsKey($_.Name)) { $mem = $vram[$_.Name] }
  [pscustomobject]@{ name=$_.Name; driver=$_.DriverVersion; driverDate=$(if ($_.DriverDate) { $_.DriverDate.ToString('yyyy-MM-dd') }); vram=$mem; width=$_.CurrentHorizontalResolution; height=$_.CurrentVerticalResolution; hz=$_.CurrentRefreshRate }
})
$ram = @(Get-CimInstance Win32_PhysicalMemory | ForEach-Object {
  [pscustomobject]@{ slot=$_.DeviceLocator; maker=$_.Manufacturer; part=([string]$_.PartNumber).Trim(); size=[int64]$_.Capacity; speed=$_.Speed; configured=$_.ConfiguredClockSpeed }
})
$slots = (Get-CimInstance Win32_PhysicalMemoryArray | Measure-Object MemoryDevices -Sum).Sum
$board = Get-CimInstance Win32_BaseBoard | Select-Object -First 1 @{n='maker';e={$_.Manufacturer}}, @{n='model';e={$_.Product}}
$bios = Get-CimInstance Win32_BIOS | Select-Object -First 1 @{n='version';e={$_.SMBIOSBIOSVersion}}, @{n='date';e={ if ($_.ReleaseDate) { $_.ReleaseDate.ToString('yyyy-MM-dd') } }}
$os = Get-CimInstance Win32_OperatingSystem | Select-Object -First 1 @{n='name';e={$_.Caption}}, @{n='version';e={$_.Version}}, @{n='build';e={$_.BuildNumber}}, @{n='installed';e={$_.InstallDate.ToString('yyyy-MM-dd')}}, @{n='bootedHours';e={ [int]((Get-Date) - $_.LastBootUpTime).TotalHours }}
$cs = Get-CimInstance Win32_ComputerSystem | Select-Object -First 1 @{n='name';e={$_.Name}}, @{n='maker';e={$_.Manufacturer}}, @{n='model';e={$_.Model}}, @{n='ram';e={[int64]$_.TotalPhysicalMemory}}
[pscustomobject]@{ cpu=$cpu; gpu=$gpu; ram=$ram; ramSlots=$slots; board=$board; bios=$bios; os=$os; computer=$cs } | ConvertTo-Json -Depth 4 -Compress
"#;

#[tauri::command]
pub async fn specs() -> Value {
    tauri::async_runtime::spawn_blocking(|| json(SPECS_PS)).await.unwrap_or(Value::Null)
}

const DRIVES_PS: &str = r#"
$out = @(Get-PhysicalDisk | Sort-Object DeviceId | ForEach-Object {
  $r = $_ | Get-StorageReliabilityCounter
  $letters = @(Get-Partition -DiskNumber $_.DeviceId | Where-Object DriveLetter | ForEach-Object { "$($_.DriveLetter):" })
  [pscustomobject]@{
    id=$_.DeviceId; name=$_.FriendlyName; media=[string]$_.MediaType; bus=[string]$_.BusType; size=[int64]$_.Size
    health=[string]$_.HealthStatus; status=(@($_.OperationalStatus) -join ', '); serial=([string]$_.SerialNumber).Trim(); firmware=$_.FirmwareVersion
    letters=$letters; temp=$r.Temperature; tempMax=$r.TemperatureMax; wear=$r.Wear; hours=$r.PowerOnHours
    readErrors=$r.ReadErrorsTotal; writeErrors=$r.WriteErrorsTotal; startStops=$r.StartStopCycleCount
  }
})
ConvertTo-Json -InputObject $out -Depth 3 -Compress
"#;

#[tauri::command]
pub async fn drives() -> Value {
    tauri::async_runtime::spawn_blocking(|| json(DRIVES_PS)).await.unwrap_or(Value::Null)
}

/// Send TRIM to an SSD volume (letter like "C").
#[tauri::command]
pub async fn trim(letter: String) -> Result<String, String> {
    let l: String = letter.chars().filter(|c| c.is_ascii_alphabetic()).take(1).collect();
    if l.is_empty() {
        return Err("No drive letter".into());
    }
    let script = format!("Optimize-Volume -DriveLetter {l} -ReTrim -Verbose 4>&1 | Out-String");
    let out = tauri::async_runtime::spawn_blocking(move || ps(&script)).await.map_err(|e| e.to_string())?;
    Ok(out)
}
