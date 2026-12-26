//! The entry the installer made in Windows' list of installed apps. An update
//! from inside the app replaces only the exe, so the app itself brings the
//! version in that list up to date.

use std::io::{Error, Result};
use std::iter::once;
use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{HSTRING, PCWSTR, w};

/// The `AppId` of `installer/islora.iss`, with the ending Inno Setup adds.
const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\\
    {AE535796-F903-4877-8D05-D3931D46433F}_is1";
const VERSION: PCWSTR = w!("DisplayVersion");
const FOLDER: PCWSTR = w!("InstallLocation");
const LONGEST_VALUE: usize = 1024;

/// Writes `version` to the list if `exe` is the installed copy. A copy that was
/// only downloaded, or another one beside the installed one, changes nothing.
pub fn refresh(exe: &Path, version: &str) {
    if let Err(error) = refresh_at(UNINSTALL_KEY, exe, version) {
        eprintln!("the version in the list of installed apps was not updated: {error}");
    }
}

/// `refresh` with the key passed in, for tests. Whether it wrote.
fn refresh_at(key: &str, exe: &Path, version: &str) -> Result<bool> {
    let key = HSTRING::from(key);
    let Some(folder) = read(&key, FOLDER)? else {
        return Ok(false);
    };
    if !is_installed(exe, &folder) || read(&key, VERSION)?.as_deref() == Some(version) {
        return Ok(false);
    }
    write(&key, VERSION, version)?;
    Ok(true)
}

/// Whether `exe` is the `islora.exe` the installer put in `folder`, which it
/// writes with a backslash at the end.
fn is_installed(exe: &Path, folder: &str) -> bool {
    let installed = format!("{}\\islora.exe", folder.trim_end_matches('\\'));
    exe.to_str()
        .is_some_and(|exe| exe.to_lowercase() == installed.to_lowercase())
}

fn read(key: &HSTRING, name: PCWSTR) -> Result<Option<String>> {
    let mut text = [0_u16; LONGEST_VALUE];
    let mut size = size_of_val(&text) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if status != ERROR_SUCCESS {
        return Err(Error::from_raw_os_error(status.0 as i32));
    }
    let units = (size as usize / size_of::<u16>()).saturating_sub(1);
    Ok(Some(String::from_utf16_lossy(&text[..units])))
}

fn write(key: &HSTRING, name: PCWSTR, value: &str) -> Result<()> {
    let text: Vec<u16> = value.encode_utf16().chain(once(0)).collect();
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            REG_SZ.0,
            Some(text.as_ptr().cast()),
            size_of_val(text.as_slice()) as u32,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(Error::from_raw_os_error(status.0 as i32));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::RegDeleteTreeW;

    /// A key of its own under HKCU, gone again when the test ends.
    struct TestKey(String);

    impl TestKey {
        fn new(tag: &str) -> Self {
            Self(format!("Software\\IsloraTest-{}-{tag}", std::process::id()))
        }

        fn set(&self, name: PCWSTR, value: &str) {
            write(&HSTRING::from(&self.0), name, value).unwrap();
        }

        fn version(&self) -> Option<String> {
            read(&HSTRING::from(&self.0), VERSION).unwrap()
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.0)) };
        }
    }

    const EXE: &str = r"C:\Users\Çağrı\AppData\Local\Programs\Islora\islora.exe";
    const HERE: &str = r"c:\users\çağrı\appdata\local\programs\islora\";

    #[test]
    fn the_installed_copy_updates_its_version_once() {
        let key = TestKey::new("installed");
        key.set(FOLDER, HERE);
        key.set(VERSION, "1.5.0");
        assert!(refresh_at(&key.0, Path::new(EXE), "1.6.0").unwrap());
        assert_eq!(key.version().as_deref(), Some("1.6.0"));
        assert!(!refresh_at(&key.0, Path::new(EXE), "1.6.0").unwrap());
    }

    #[test]
    fn another_copy_leaves_the_entry_alone() {
        let key = TestKey::new("other");
        key.set(FOLDER, HERE);
        key.set(VERSION, "1.5.0");
        for exe in [
            r"C:\Users\Çağrı\Downloads\islora.exe",
            r"C:\Users\Çağrı\AppData\Local\Programs\Islora\sub\islora.exe",
            r"C:\Users\Çağrı\AppData\Local\Programs\Islora\islora-old.exe",
        ] {
            assert!(!refresh_at(&key.0, Path::new(exe), "1.6.0").unwrap());
        }
        assert_eq!(key.version().as_deref(), Some("1.5.0"));
    }

    #[test]
    fn without_an_installer_nothing_is_created() {
        let key = TestKey::new("none");
        assert!(!refresh_at(&key.0, Path::new(EXE), "1.6.0").unwrap());
        assert_eq!(key.version(), None);
    }

    #[test]
    fn the_key_belongs_to_the_installer() {
        let script = include_str!("../../../../installer/islora.iss");
        let id = script
            .lines()
            .find_map(|line| line.strip_prefix("AppId={"))
            .unwrap();
        assert!(UNINSTALL_KEY.ends_with(&format!("\\{}_is1", id.trim())));
        // The setup looks the same entry up before it installs.
        assert!(script.contains(&format!("UninstallKey = '{UNINSTALL_KEY}';")));
    }
}
