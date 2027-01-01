//! The few entries the app keeps in the user's part of the Windows registry.

/// What Windows files the notifications and the taskbar button under.
pub const APP_ID: &str = "dev.megumii.icyteru";
const NAME: &str = "Icyteru";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Shown for files of every kind.
const MENU: &str = r"Software\Classes\*\shell\Icyteru";

#[cfg(windows)]
mod system {
    use windows::{
        Win32::{Foundation::WIN32_ERROR, System::Registry::*},
        core::HSTRING,
    };

    pub fn set(key: &str, name: &str, value: &str) -> Result<(), String> {
        let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
        let size = (wide.len() * 2) as u32;
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        let data = Some(wide.as_ptr().cast());
        let done = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_SZ.0, data, size) };
        done.ok().map_err(|error| error.message())
    }

    pub fn has(key: &str, name: &str) -> bool {
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_SZ, None, None, None) };
        found == WIN32_ERROR(0)
    }

    pub fn remove_tree(key: &str) {
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
    }

    pub fn remove(key: &str, name: &str) {
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name) };
    }
}

#[cfg(not(windows))]
mod system {
    pub fn set(_key: &str, _name: &str, _value: &str) -> Result<(), String> {
        Err("Only Windows has this.".into())
    }
    pub fn has(_key: &str, _name: &str) -> bool {
        false
    }
    pub fn remove(_key: &str, _name: &str) {}
    pub fn remove_tree(_key: &str) {}
}

fn this_app() -> Result<String, String> {
    std::env::current_exe().map(|path| format!("\"{}\"", path.display())).map_err(|error| error.to_string())
}

/// Such as "Windows 26200.1234".
pub fn system_version() -> String {
    #[cfg(windows)]
    {
        use windows::{
            Win32::System::Registry::*,
            core::{HSTRING, w},
        };
        let key = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        let mut build = [0u16; 32];
        let mut size = size_of_val(&build) as u32;
        let to = Some(build.as_mut_ptr().cast());
        let read = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key,
                w!("CurrentBuild"),
                RRF_RT_REG_SZ,
                None,
                to,
                Some(&mut size),
            )
        };
        let (mut patch, mut size) = (0u32, 4u32);
        let to = Some((&raw mut patch).cast());
        let _ = unsafe {
            RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("UBR"), RRF_RT_REG_DWORD, None, to, Some(&mut size))
        };
        if read.is_ok() {
            return format!(
                "Windows {}.{patch}",
                HSTRING::from_wide(&build).to_string_lossy().trim_end_matches('\0')
            );
        }
    }
    std::env::consts::OS.into()
}

/// Megabytes of memory only this app uses.
pub fn memory_in_use() -> Option<usize> {
    #[cfg(windows)]
    {
        use windows::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
        let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = size_of_val(&counters) as u32;
        unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut counters).cast(), size) }.ok()?;
        Some(counters.PrivateUsage >> 20)
    }
    #[cfg(not(windows))]
    None
}

pub fn starts_with_windows() -> bool {
    system::has(RUN, NAME)
}

pub fn start_with_windows(on: bool) -> Result<(), String> {
    if on {
        return system::set(RUN, NAME, &format!("{} --hidden", this_app()?));
    }
    system::remove(RUN, NAME);
    Ok(())
}

pub fn in_explorer() -> bool {
    system::has(&format!(r"{MENU}\command"), "")
}

pub fn show_in_explorer(on: bool) -> Result<(), String> {
    if on {
        let app = this_app()?;
        system::set(MENU, "", "Send to Icyteru")?;
        system::set(MENU, "Icon", &app)?;
        return system::set(&format!(r"{MENU}\command"), "", &format!("{app} --send-file \"%1\""));
    }
    system::remove_tree(MENU);
    Ok(())
}

/// Tell Windows who sends the notifications and what opens their links. Also
/// corrects the other entries when the app has moved.
pub fn introduce() {
    #[cfg(windows)]
    {
        use windows::{Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID, core::HSTRING};
        let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_ID)) };
        std::thread::spawn(|| {
            let write = || -> Result<(), String> {
                let link = format!(r"Software\Classes\{}", crate::instance::SCHEME);
                system::set(&link, "", "URL:Icyteru")?;
                system::set(&link, "URL Protocol", "")?;
                system::set(&format!(r"{link}\shell\open\command"), "", &format!("{} \"%1\"", this_app()?))?;
                let sender = format!(r"Software\Classes\AppUserModelId\{APP_ID}");
                system::set(&sender, "DisplayName", NAME)?;
                if let Some(icon) = crate::settings::home().map(|home| home.join("icon.png")) {
                    let _ = icon.parent().map(std::fs::create_dir_all);
                    if std::fs::write(&icon, include_bytes!("../assets/icon.png")).is_ok() {
                        system::set(&sender, "IconUri", &icon.to_string_lossy())?;
                    }
                }
                // Leftovers of Icyteru Native, so it never starts with Windows again.
                system::remove(RUN, "Icyteru Native");
                system::remove_tree(r"Software\Classes\icyteru-native");
                system::remove_tree(r"Software\Classes\*\shell\IcyteruNative");
                if starts_with_windows() {
                    start_with_windows(true)?;
                }
                if in_explorer() {
                    show_in_explorer(true)?;
                }
                Ok(())
            };
            if let Err(error) = write() {
                crate::report::note("registry", &error);
            }
        });
    }
}
