//! NVIDIA shader cache size: the same global driver setting as
//! NVIDIA App > Graphics > Global Settings > Shader Cache Size.
//!
//! Safety rules for this file:
//! - Uses NVIDIA's own driver API (nvapi64.dll, installed with the driver). On a PC
//!   without an NVIDIA driver nothing is loaded or changed.
//! - Only one setting is ever written: the shader cache size, on the global profile,
//!   and only to one of the sizes the NVIDIA App itself offers (`ALLOWED`).
//! - The value is read back after saving, so the app never claims a change that
//!   didn't stick. The user can change it again in the NVIDIA App at any time.

use crate::util::{env, size_of};
use serde::Serialize;
use std::path::Path;

/// PS_SHADERDISKCACHE_MAX_SIZE_ID from NvApiDriverSettings.h. Value is in MB.
pub const SETTING_ID: u32 = 0x00AC_8497;
pub const UNLIMITED: u32 = 0xFFFF_FFFF;
/// Sizes the NVIDIA App offers (MB) that make sense as a cap.
pub const ALLOWED: [u32; 5] = [1024, 5 * 1024, 10 * 1024, 100 * 1024, UNLIMITED];

#[derive(Serialize, Default)]
pub struct CacheInfo {
    /// An NVIDIA driver was found
    pub available: bool,
    /// Current cap in MB. None = the driver's default
    pub limit_mb: Option<u32>,
    /// What the shader cache folders hold right now
    pub used: u64,
    pub error: Option<String>,
}

fn cache_size() -> u64 {
    let l = env("LOCALAPPDATA");
    [r"NVIDIA\DXCache", r"NVIDIA\GLCache"].iter().map(|s| size_of(&Path::new(&l).join(s))).sum()
}

#[cfg(windows)]
mod nvapi {
    use std::ffi::c_void;

    // Interface ids from NVIDIA's nvapi_interface.h
    const INITIALIZE: u32 = 0x0150_E828;
    const DRS_CREATE_SESSION: u32 = 0x0694_D52E;
    const DRS_DESTROY_SESSION: u32 = 0xDAD9_CFF8;
    const DRS_LOAD_SETTINGS: u32 = 0x375D_BD6B;
    const DRS_SAVE_SETTINGS: u32 = 0xFCBC_7E14;
    const DRS_GET_CURRENT_GLOBAL_PROFILE: u32 = 0x617B_FF9F;
    const DRS_GET_SETTING: u32 = 0x73BF_8338;
    const DRS_SET_SETTING: u32 = 0x577D_D202;
    pub const SETTING_NOT_FOUND: i32 = -160;

    /// NVDRS_SETTING (version 1), 12320 bytes.
    #[repr(C)]
    pub struct Setting {
        version: u32,
        name: [u16; 2048],
        pub id: u32,
        kind: u32,
        location: u32,
        is_current_predefined: u32,
        is_predefined_valid: u32,
        predefined: [u8; 4100],
        current: [u8; 4100],
    }
    const _: () = assert!(std::mem::size_of::<Setting>() == 0x3020);

    impl Setting {
        pub fn new(id: u32) -> Box<Setting> {
            // Zeroed on the heap: it's 12 KB.
            let mut s: Box<Setting> = unsafe { Box::new(std::mem::zeroed()) };
            s.version = std::mem::size_of::<Setting>() as u32 | (1 << 16);
            s.id = id;
            s
        }
        pub fn value(&self) -> u32 {
            u32::from_le_bytes(self.current[0..4].try_into().unwrap())
        }
        pub fn set_value(&mut self, v: u32) {
            self.kind = 0; // NVDRS_DWORD_TYPE
            self.current[0..4].copy_from_slice(&v.to_le_bytes());
        }
    }

    type Query = unsafe extern "C" fn(u32) -> *const c_void;

    pub struct Api {
        query: Query,
        session: *mut c_void,
        profile: *mut c_void,
    }

    fn err(what: &str, code: i32) -> String {
        format!("The NVIDIA driver said no ({what}, code {code}).")
    }

    impl Api {
        unsafe fn f(&self, id: u32) -> Result<*const c_void, String> {
            let p = (self.query)(id);
            if p.is_null() { Err("This NVIDIA driver is too old for this setting.".into()) } else { Ok(p) }
        }

        pub fn open() -> Result<Api, String> {
            use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
            unsafe {
                let name: Vec<u16> = "nvapi64.dll".encode_utf16().chain(std::iter::once(0)).collect();
                let lib = LoadLibraryW(name.as_ptr());
                if lib.is_null() {
                    return Err("No NVIDIA graphics driver found on this PC.".into());
                }
                let q = GetProcAddress(lib, c"nvapi_QueryInterface".as_ptr() as *const u8).ok_or("This NVIDIA driver can't be used.")?;
                let mut api = Api { query: std::mem::transmute::<unsafe extern "system" fn() -> isize, Query>(q), session: std::ptr::null_mut(), profile: std::ptr::null_mut() };
                let init: extern "C" fn() -> i32 = std::mem::transmute(api.f(INITIALIZE)?);
                let r = init();
                if r != 0 {
                    return Err(err("start", r));
                }
                let create: extern "C" fn(*mut *mut c_void) -> i32 = std::mem::transmute(api.f(DRS_CREATE_SESSION)?);
                let r = create(&mut api.session);
                if r != 0 {
                    return Err(err("open settings", r));
                }
                let load: extern "C" fn(*mut c_void) -> i32 = std::mem::transmute(api.f(DRS_LOAD_SETTINGS)?);
                let r = load(api.session);
                if r != 0 {
                    return Err(err("load settings", r));
                }
                let global: extern "C" fn(*mut c_void, *mut *mut c_void) -> i32 = std::mem::transmute(api.f(DRS_GET_CURRENT_GLOBAL_PROFILE)?);
                let r = global(api.session, &mut api.profile);
                if r != 0 {
                    return Err(err("find global settings", r));
                }
                Ok(api)
            }
        }

        /// Ok(None) when the setting isn't set, which means the driver's default.
        pub fn get(&self, id: u32) -> Result<Option<u32>, String> {
            unsafe {
                let get: extern "C" fn(*mut c_void, *mut c_void, u32, *mut Setting) -> i32 = std::mem::transmute(self.f(DRS_GET_SETTING)?);
                let mut s = Setting::new(id);
                match get(self.session, self.profile, id, &mut *s) {
                    0 => Ok(Some(s.value())),
                    SETTING_NOT_FOUND => Ok(None),
                    r => Err(err("read", r)),
                }
            }
        }

        pub fn set(&self, id: u32, v: u32) -> Result<(), String> {
            unsafe {
                let set: extern "C" fn(*mut c_void, *mut c_void, *mut Setting) -> i32 = std::mem::transmute(self.f(DRS_SET_SETTING)?);
                let save: extern "C" fn(*mut c_void) -> i32 = std::mem::transmute(self.f(DRS_SAVE_SETTINGS)?);
                let mut s = Setting::new(id);
                s.set_value(v);
                let r = set(self.session, self.profile, &mut *s);
                if r != 0 {
                    return Err(err("change", r));
                }
                let r = save(self.session);
                if r != 0 {
                    return Err(err("save", r));
                }
                Ok(())
            }
        }
    }

    impl Drop for Api {
        fn drop(&mut self) {
            unsafe {
                if !self.session.is_null() {
                    if let Ok(f) = self.f(DRS_DESTROY_SESSION) {
                        let destroy: extern "C" fn(*mut c_void) -> i32 = std::mem::transmute(f);
                        destroy(self.session);
                    }
                }
            }
        }
    }
}

#[cfg(windows)]
fn read_limit() -> Result<Option<u32>, String> {
    nvapi::Api::open()?.get(SETTING_ID)
}
#[cfg(not(windows))]
fn read_limit() -> Result<Option<u32>, String> {
    Err("No NVIDIA graphics driver found on this PC.".into())
}

#[cfg(windows)]
fn write_limit(mb: u32) -> Result<(), String> {
    nvapi::Api::open()?.set(SETTING_ID, mb)
}
#[cfg(not(windows))]
fn write_limit(_: u32) -> Result<(), String> {
    Err("No NVIDIA graphics driver found on this PC.".into())
}

fn info() -> CacheInfo {
    let used = cache_size();
    match read_limit() {
        Ok(limit_mb) => CacheInfo { available: true, limit_mb, used, error: None },
        Err(e) => CacheInfo { available: false, limit_mb: None, used, error: Some(e) },
    }
}

#[tauri::command]
pub async fn nv_cache() -> CacheInfo {
    tauri::async_runtime::spawn_blocking(info).await.unwrap_or_default()
}

#[tauri::command]
pub async fn nv_cache_set(mb: u32) -> Result<CacheInfo, String> {
    if !ALLOWED.contains(&mb) {
        return Err("That size isn't one of the choices.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        write_limit(mb)?;
        let now = info();
        if now.limit_mb != Some(mb) {
            return Err("The driver didn't keep the change. Set it in the NVIDIA App instead: Graphics > Global Settings > Shader Cache Size.".into());
        }
        Ok(now)
    })
    .await
    .map_err(|e| e.to_string())?
}
