//! Privacy toggles: a fixed list of Windows settings, each one a switch the Settings
//! app (or a per-user policy) also controls.
//!
//! Safety rules for this file:
//! - Only the values listed in `toggles()` are ever written or deleted, all under
//!   HKEY_CURRENT_USER. The UI sends an id, never a registry path.
//! - Every toggle can be switched back: "on" restores Windows' default value (or
//!   removes the value when Windows' default is to have none).
//! - Nothing system-wide (HKLM) or organization policy related is touched.

use serde::Serialize;

/// One registry value a toggle controls: (key under HKCU, value name, private value, Windows default).
/// A default of None means Windows normally has no value there.
type Val = (&'static str, &'static str, u32, Option<u32>);

pub struct Toggle {
    pub id: &'static str,
    pub title: &'static str,
    pub detail: &'static str,
    pub vals: &'static [Val],
}

const CDM: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";

pub fn toggles() -> &'static [Toggle] {
    &[
        Toggle {
            id: "ads",
            title: "Personalized ads in apps",
            detail: "Apps can use an advertising ID to show you ads based on what you do.",
            vals: &[(r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 0, Some(1))],
        },
        Toggle {
            id: "tailored",
            title: "Tips based on your diagnostic data",
            detail: "Microsoft uses the data your PC sends to pick tips, ads and suggestions for you.",
            vals: &[(r"Software\Microsoft\Windows\CurrentVersion\Privacy", "TailoredExperiencesWithDiagnosticDataEnabled", 0, Some(1))],
        },
        Toggle {
            id: "silent_apps",
            title: "Suggested apps install themselves",
            detail: "Windows can quietly install suggested apps and games, like the ones that appear in Start.",
            vals: &[(CDM, "SilentInstalledAppsEnabled", 0, Some(1))],
        },
        Toggle {
            id: "start_suggest",
            title: "App suggestions in Start",
            detail: "Ads for apps from the Microsoft Store in the Start menu.",
            vals: &[(CDM, "SubscribedContent-338388Enabled", 0, Some(1)), (CDM, "SystemPaneSuggestionsEnabled", 0, Some(1))],
        },
        Toggle {
            id: "settings_suggest",
            title: "Suggestions in the Settings app",
            detail: "Suggested content and offers shown inside Settings.",
            vals: &[
                (CDM, "SubscribedContent-338393Enabled", 0, Some(1)),
                (CDM, "SubscribedContent-353694Enabled", 0, Some(1)),
                (CDM, "SubscribedContent-353696Enabled", 0, Some(1)),
            ],
        },
        Toggle {
            id: "tips",
            title: "Tips and tricks pop ups",
            detail: "Notifications with tips and suggestions as you use Windows.",
            vals: &[(CDM, "SubscribedContent-338389Enabled", 0, Some(1))],
        },
        Toggle {
            id: "lock_facts",
            title: "Fun facts and tips on the lock screen",
            detail: "Extra text, tips and promotions on top of your lock screen picture.",
            vals: &[(CDM, "RotatingLockScreenOverlayEnabled", 0, Some(1)), (CDM, "SubscribedContent-338387Enabled", 0, Some(1))],
        },
        Toggle {
            id: "web_search",
            title: "Web results in Start search",
            // Only the user's own setting. The stronger switch lives under Policies, which is
            // for schools and workplaces to set, so Telemetry leaves it alone.
            detail: "Searching in Start also searches Bing and shows web results. Takes effect after you sign out. Some newer Windows 11 versions ignore this switch.",
            vals: &[(r"Software\Microsoft\Windows\CurrentVersion\Search", "BingSearchEnabled", 0, None)],
        },
        Toggle {
            id: "app_tracking",
            title: "Track which apps you open",
            detail: "Windows keeps a list of the apps you launch to improve Start and search.",
            vals: &[(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "Start_TrackProgs", 0, Some(1))],
        },
        Toggle {
            id: "language",
            title: "Websites see your language list",
            detail: "Sites can read the languages you've added to Windows to show local content.",
            vals: &[(r"Control Panel\International\User Profile", "HttpAcceptLanguageOptOut", 1, None)],
        },
        Toggle {
            id: "typing",
            title: "Learn from your typing and handwriting",
            detail: "Windows collects what you type and write to build a personal dictionary.",
            vals: &[
                (r"Software\Microsoft\InputPersonalization", "RestrictImplicitInkCollection", 1, Some(0)),
                (r"Software\Microsoft\InputPersonalization", "RestrictImplicitTextCollection", 1, Some(0)),
                (r"Software\Microsoft\InputPersonalization\TrainedDataStore", "HarvestContacts", 0, Some(1)),
                (r"Software\Microsoft\Personalization\Settings", "AcceptedPrivacyPolicy", 0, Some(1)),
            ],
        },
        Toggle {
            id: "feedback",
            title: "Windows asks for feedback",
            detail: "Pop ups asking you to rate Windows or give feedback.",
            vals: &[(r"Software\Microsoft\Siuf\Rules", "NumberOfSIUFInPeriod", 0, None)],
        },
    ]
}

#[derive(Serialize)]
pub struct ToggleState {
    pub id: String,
    pub title: String,
    pub detail: String,
    /// true = the feature is on (Windows' default). false = turned off for privacy.
    pub on: bool,
}

/// A feature counts as off only when every value it uses is set to the private value.
pub fn is_on(current: &[Option<u32>], vals: &[Val]) -> bool {
    !current.iter().zip(vals).all(|(c, v)| *c == Some(v.2))
}

#[cfg(windows)]
pub(crate) mod reg {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
    use winreg::RegKey;

    pub fn get(key: &str, name: &str) -> Option<u32> {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(key, KEY_READ).ok()?.get_value::<u32, _>(name).ok()
    }

    pub fn set(key: &str, name: &str, v: Option<u32>) -> Result<(), String> {
        let hk = RegKey::predef(HKEY_CURRENT_USER);
        match v {
            Some(v) => {
                let (k, _) = hk.create_subkey_with_flags(key, KEY_READ | KEY_SET_VALUE).map_err(|e| e.to_string())?;
                k.set_value(name, &v).map_err(|e| e.to_string())
            }
            None => match hk.open_subkey_with_flags(key, KEY_SET_VALUE) {
                Ok(k) => match k.delete_value(name) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                    _ => Ok(()),
                },
                Err(_) => Ok(()), // no key, so no value: already the default
            },
        }
    }
}

#[cfg(not(windows))]
pub(crate) mod reg {
    pub fn get(_: &str, _: &str) -> Option<u32> {
        None
    }
    pub fn set(_: &str, _: &str, _: Option<u32>) -> Result<(), String> {
        Err("Only works on Windows".into())
    }
}

fn state(t: &Toggle) -> ToggleState {
    let current: Vec<Option<u32>> = t.vals.iter().map(|v| reg::get(v.0, v.1)).collect();
    ToggleState { id: t.id.into(), title: t.title.into(), detail: t.detail.into(), on: is_on(&current, t.vals) }
}

fn privacy_list_now() -> Vec<ToggleState> {
    toggles().iter().map(state).collect()
}

/// Turn a feature on (Windows' default) or off (private). Returns the new state.
fn privacy_set_now(id: String, on: bool) -> Result<bool, String> {
    let t = toggles().iter().find(|t| t.id == id).ok_or("Unknown setting")?;
    if !crate::util::same_user() {
        return Err(crate::util::OTHER_USER.into());
    }
    for (key, name, private, default) in t.vals {
        let v = if on { *default } else { Some(*private) };
        reg::set(key, name, v).map_err(|e| format!("Windows would not save the change: {e}"))?;
    }
    Ok(state(t).on)
}

/// Runs off the UI thread: the registry reads can take a moment.
#[tauri::command]
pub async fn privacy_list() -> Vec<ToggleState> {
    tauri::async_runtime::spawn_blocking(privacy_list_now).await.unwrap_or_default()
}

/// Runs off the UI thread: the account check and registry work can take a moment.
#[tauri::command]
pub async fn privacy_set(id: String, on: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || privacy_set_now(id, on)).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_off_rule() {
        let t = &toggles()[3]; // two values
        assert!(is_on(&[None, None], t.vals));
        assert!(is_on(&[Some(0), Some(1)], t.vals));
        assert!(!is_on(&[Some(0), Some(0)], t.vals));
    }

    #[test]
    fn list_is_safe() {
        let mut ids = std::collections::HashSet::new();
        for t in toggles() {
            assert!(ids.insert(t.id), "duplicate id {}", t.id);
            assert!(!t.vals.is_empty());
            for v in t.vals {
                // never anything machine-wide, never an em or en dash in the UI text
                assert!(!v.0.to_uppercase().starts_with("HKEY") && !v.0.to_uppercase().starts_with("SYSTEM"));
                assert_ne!(Some(v.2), v.3, "{}: private value equals the default", t.id);
            }
            for s in [t.title, t.detail] {
                assert!(!s.contains('\u{2014}') && !s.contains('\u{2013}'));
            }
        }
    }
}
