#[cfg(windows)]
mod imp {
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegCreateKeyExW,
        RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE_NAME: &str = "Wallper";

    struct Key(HKEY);

    impl Drop for Key {
        fn drop(&mut self) {
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn os_error(action: &str, code: u32) -> String {
        format!(
            "{action} failed: {}",
            std::io::Error::from_raw_os_error(code as i32)
        )
    }

    fn open_run_key(sam: u32) -> Result<Key, u32> {
        let subkey = wide(RUN_KEY);
        let mut hkey: HKEY = std::ptr::null_mut();
        let code = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                sam,
                &mut hkey,
            )
        };
        if code == ERROR_SUCCESS {
            Ok(Key(hkey))
        } else {
            Err(code)
        }
    }

    fn create_run_key(sam: u32) -> Result<Key, u32> {
        let subkey = wide(RUN_KEY);
        let mut hkey: HKEY = std::ptr::null_mut();
        let mut disposition = 0u32;
        let code = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                std::ptr::null(),
                0,
                sam,
                std::ptr::null(),
                &mut hkey,
                &mut disposition,
            )
        };
        if code == ERROR_SUCCESS {
            Ok(Key(hkey))
        } else {
            Err(code)
        }
    }

    pub fn is_autostart_enabled() -> bool {
        let Ok(key) = open_run_key(KEY_READ) else {
            return false;
        };
        let name = wide(VALUE_NAME);
        let mut data = [0u16; 1024];
        let mut size = (data.len() * 2) as u32;
        let mut kind = 0u32;
        let code = unsafe {
            RegQueryValueExW(
                key.0,
                name.as_ptr(),
                std::ptr::null(),
                &mut kind,
                data.as_mut_ptr() as *mut u8,
                &mut size,
            )
        };
        code == ERROR_SUCCESS && size > 2 && data[0] != 0
    }

    fn target_exe() -> Result<PathBuf, String> {
        let current = std::env::current_exe()
            .map_err(|err| format!("Failed to resolve executable path: {err}"))?;
        if let Some(dir) = current.parent() {
            let core = dir.join("wallper-core.exe");
            if core.is_file() {
                return Ok(core);
            }
        }
        Ok(current)
    }

    pub fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
        if enabled {
            let exe = target_exe()?;
            let command = format!("\"{}\"", exe.display());
            let data: Vec<u16> = wide(&command);
            let name = wide(VALUE_NAME);
            let key = create_run_key(KEY_SET_VALUE)
                .map_err(|code| os_error("Opening startup registry key", code))?;
            let code = unsafe {
                RegSetValueExW(
                    key.0,
                    name.as_ptr(),
                    0,
                    REG_SZ,
                    data.as_ptr() as *const u8,
                    (data.len() * 2) as u32,
                )
            };
            if code != ERROR_SUCCESS {
                return Err(os_error("Enabling auto-start", code));
            }
            return Ok(());
        }

        let key = match open_run_key(KEY_SET_VALUE) {
            Ok(key) => key,
            Err(ERROR_FILE_NOT_FOUND) => return Ok(()),
            Err(code) => return Err(os_error("Opening startup registry key", code)),
        };
        let name = wide(VALUE_NAME);
        let code = unsafe { RegDeleteValueW(key.0, name.as_ptr()) };
        match code {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            other => Err(os_error("Disabling auto-start", other)),
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::fs;
    use std::path::PathBuf;

    const PLIST_NAME: &str = "com.arthur101.wallper.plist";

    fn plist_path() -> Option<PathBuf> {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join("Library")
                .join("LaunchAgents")
                .join(PLIST_NAME),
        )
    }

    fn target_exe() -> Result<PathBuf, String> {
        let current = std::env::current_exe()
            .map_err(|err| format!("Failed to resolve executable path: {err}"))?;
        if let Some(dir) = current.parent() {
            let core = dir.join("wallper-core");
            if core.is_file() {
                return Ok(core);
            }
        }
        Ok(current)
    }

    pub fn is_autostart_enabled() -> bool {
        plist_path().map(|p| p.is_file()).unwrap_or(false)
    }

    pub fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
        let path = plist_path().ok_or_else(|| "Could not resolve HOME directory.".to_string())?;
        if !enabled {
            if path.is_file() {
                fs::remove_file(&path)
                    .map_err(|err| format!("Failed to remove LaunchAgent: {err}"))?;
            }
            return Ok(());
        }
        let exe = target_exe()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("Failed to create LaunchAgents directory: {err}"))?;
        }
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>com.arthur101.wallper</string>
  <key>ProgramArguments</key>
  <array>
    <string>{}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
</dict>
</plist>
"#,
            exe.display()
        );
        fs::write(&path, plist).map_err(|err| format!("Failed to write LaunchAgent: {err}"))?;
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    pub fn is_autostart_enabled() -> bool {
        false
    }

    pub fn set_autostart_enabled(_enabled: bool) -> Result<(), String> {
        Ok(())
    }
}

pub use imp::{is_autostart_enabled, set_autostart_enabled};
