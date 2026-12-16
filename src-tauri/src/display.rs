//! Displays: each screen's resolution and refresh rate, and the highest refresh rate it
//! supports at that resolution. Catches the common "144 Hz monitor running at 60 Hz" mistake.
//! Only reads display modes. It never changes them; the UI opens Windows' own settings.

use serde::Serialize;

#[derive(Serialize, Debug, Clone, PartialEq, Default)]
pub struct Display {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub hz: u32,
    /// Highest refresh rate Windows offers at the current resolution.
    pub max_hz: u32,
    pub primary: bool,
}

/// Highest refresh rate among modes that match the current resolution.
fn max_at(modes: &[(u32, u32, u32)], width: u32, height: u32) -> u32 {
    modes.iter().filter(|m| m.0 == width && m.1 == height).map(|m| m.2).max().unwrap_or(0)
}

#[cfg(windows)]
fn read() -> Vec<Display> {
    use windows_sys::Win32::Graphics::Gdi::*;
    fn wstr(s: &[u16]) -> String {
        let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
        String::from_utf16_lossy(&s[..n]).trim().to_string()
    }
    let mut out = Vec::new();
    unsafe {
        let mut i = 0u32;
        loop {
            let mut dd: DISPLAY_DEVICEW = std::mem::zeroed();
            dd.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
            if EnumDisplayDevicesW(std::ptr::null(), i, &mut dd, 0) == 0 {
                break;
            }
            i += 1;
            if dd.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP == 0 {
                continue;
            }
            let dev = dd.DeviceName;
            let mut cur: DEVMODEW = std::mem::zeroed();
            cur.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
            if EnumDisplaySettingsW(dev.as_ptr(), ENUM_CURRENT_SETTINGS, &mut cur) == 0 {
                continue;
            }
            let mut modes = Vec::new();
            let mut m = 0u32;
            loop {
                let mut dm: DEVMODEW = std::mem::zeroed();
                dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
                if EnumDisplaySettingsW(dev.as_ptr(), m, &mut dm) == 0 || m > 5000 {
                    break;
                }
                modes.push((dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency));
                m += 1;
            }
            // The monitor's own name, when Windows knows it.
            let mut mon: DISPLAY_DEVICEW = std::mem::zeroed();
            mon.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
            let name = if EnumDisplayDevicesW(dev.as_ptr(), 0, &mut mon, 0) != 0 { wstr(&mon.DeviceString) } else { String::new() };
            let name = if name.is_empty() || name.eq_ignore_ascii_case("Generic PnP Monitor") { format!("Screen {}", out.len() + 1) } else { name };
            out.push(Display {
                name,
                width: cur.dmPelsWidth,
                height: cur.dmPelsHeight,
                hz: cur.dmDisplayFrequency,
                max_hz: max_at(&modes, cur.dmPelsWidth, cur.dmPelsHeight).max(cur.dmDisplayFrequency),
                primary: dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE != 0,
            });
        }
    }
    out.sort_by_key(|d| !d.primary);
    out
}

#[cfg(not(windows))]
fn read() -> Vec<Display> {
    Vec::new()
}

#[tauri::command]
pub async fn displays() -> Vec<Display> {
    tauri::async_runtime::spawn_blocking(read).await.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_at_current_resolution() {
        let modes = [(2560, 1440, 60), (2560, 1440, 144), (2560, 1440, 165), (1920, 1080, 240), (2560, 1440, 120)];
        assert_eq!(max_at(&modes, 2560, 1440), 165);
        assert_eq!(max_at(&modes, 1920, 1080), 240);
        assert_eq!(max_at(&modes, 800, 600), 0);
    }
}
