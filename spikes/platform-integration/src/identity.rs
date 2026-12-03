//! Windows only: the ways an unpackaged exe can tell the shell (and so the media flyout) its
//! name and icon. Each is switched on by a launch flag so the spike can compare them.

#![allow(unsafe_code)]

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantChangeType};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, SetCurrentProcessExplicitAppUserModelID, ShellLink};
use windows::core::{HSTRING, Interface};

pub const AUMID: &str = "Rejive.PlatformSpike";
const KEY: &str = "Software\\Classes\\AppUserModelId\\Rejive.PlatformSpike";

/// `PKEY_AppUserModel_ID`.
const PKEY_AUMID: PROPERTYKEY = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };

pub fn set_process_id() -> Result<(), String> {
    unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(AUMID)) }.map_err(|e| e.to_string())
}

/// The registry-only route: `HKCU\Software\Classes\AppUserModelId\<id>` with a name and icon.
pub fn write_registry(icon: &Path) -> Result<(), String> {
    let key = windows_registry::CURRENT_USER.create(KEY).map_err(|e| e.to_string())?;
    key.set_string("DisplayName", "Rejive Spike (registry)").map_err(|e| e.to_string())?;
    key.set_string("IconUri", icon.to_string_lossy()).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn registry_present() -> bool {
    windows_registry::CURRENT_USER.open(KEY).is_ok()
}

pub fn shortcut_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs\\Rejive Spike (shortcut).lnk"))
}

/// The documented route: a Start-menu shortcut to this exe that carries the same AppUserModelID.
pub fn write_shortcut() -> Result<PathBuf, String> {
    let path = shortcut_path().ok_or("no APPDATA")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        link.SetPath(&HSTRING::from(exe.as_os_str())).map_err(|e| e.to_string())?;
        link.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0).map_err(|e| e.to_string())?;
        let store: IPropertyStore = link.cast().map_err(|e| e.to_string())?;
        let bstr = PROPVARIANT::from(AUMID);
        let mut value = PROPVARIANT::default();
        PropVariantChangeType(&mut value, &bstr, Default::default(), VT_LPWSTR).map_err(|e| format!("PropVariantChangeType: {e}"))?;
        store.SetValue(&PKEY_AUMID, &value).map_err(|e| e.to_string())?;
        store.Commit().map_err(|e| e.to_string())?;
        let file: IPersistFile = link.cast().map_err(|e| e.to_string())?;
        file.Save(&HSTRING::from(path.as_os_str()), true).map_err(|e| e.to_string())?;
    }
    Ok(path)
}

pub fn cleanup() -> Vec<String> {
    let mut done = Vec::new();
    match windows_registry::CURRENT_USER.remove_tree(KEY) {
        Ok(()) => done.push(format!("removed HKCU\\{KEY}")),
        Err(e) => done.push(format!("registry key: {e}")),
    }
    if let Some(p) = shortcut_path() {
        match std::fs::remove_file(&p) {
            Ok(()) => done.push(format!("removed {}", p.display())),
            Err(e) => done.push(format!("shortcut: {e}")),
        }
    }
    done
}
