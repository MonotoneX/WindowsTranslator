/// Manages launching WindowsTranslator automatically on Windows user login
/// via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (no admin rights required).

#[cfg(target_os = "windows")]
pub fn sync_autostart(enabled: bool) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };

    const SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const VALUE_NAME: &str = "WindowsTranslator";

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    let subkey_w = to_wide(SUBKEY);
    let value_name_w = to_wide(VALUE_NAME);

    unsafe {
        let mut hkey = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        );
        if status.is_err() {
            return Err(format!("Failed to open Windows Run registry key: {status:?}"));
        }

        let res = if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Failed to resolve executable path: {e}"))?;
            let command = format!("\"{}\" --minimized", exe.display());
            let data_w = to_wide(&command);
            let byte_slice = std::slice::from_raw_parts(
                data_w.as_ptr() as *const u8,
                data_w.len() * std::mem::size_of::<u16>(),
            );
            let set_status = RegSetValueExW(
                hkey,
                PCWSTR(value_name_w.as_ptr()),
                0,
                REG_SZ,
                Some(byte_slice),
            );
            if set_status.is_err() {
                Err(format!("Failed to enable startup registry entry: {set_status:?}"))
            } else {
                Ok(())
            }
        } else {
            let del_status = RegDeleteValueW(hkey, PCWSTR(value_name_w.as_ptr()));
            if del_status.is_err() && del_status != ERROR_FILE_NOT_FOUND {
                Err(format!("Failed to remove startup registry entry: {del_status:?}"))
            } else {
                Ok(())
            }
        };

        let _ = RegCloseKey(hkey);
        res
    }
}

#[cfg(not(target_os = "windows"))]
pub fn sync_autostart(_enabled: bool) -> Result<(), String> {
    Ok(())
}
