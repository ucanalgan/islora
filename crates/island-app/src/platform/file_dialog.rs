//! Native Windows Save/Open dialogs for portable JSON settings backups.
//!
//! Callers must invoke these functions outside any `RefCell` borrow of `App`,
//! because modal dialogs pump the Win32 message loop.

use std::path::PathBuf;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FileOpenDialog,
    FileSaveDialog, IFileOpenDialog, IFileSaveDialog, SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, PCWSTR, w};

struct ComGuard(bool);

impl ComGuard {
    fn init() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// Default timestamped backup filename (`islora-settings-YYYY-MM-DD-HHMM.json`).
pub fn backup_filename() -> String {
    let st = unsafe { GetLocalTime() };
    island_core::backup::suggested_filename(
        i32::from(st.wYear),
        u32::from(st.wMonth),
        u32::from(st.wDay),
        u32::from(st.wHour),
        u32::from(st.wMinute),
    )
}

pub fn pick_save_json(owner: HWND, default_name: &str) -> Option<PathBuf> {
    let _com = ComGuard::init();
    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filter = [COMDLG_FILTERSPEC {
            pszName: w!("JSON dosyaları (*.json)"),
            pszSpec: w!("*.json"),
        }];
        let _ = dialog.SetFileTypes(&filter);
        let _ = dialog.SetDefaultExtension(w!("json"));
        let name = HSTRING::from(default_name);
        let _ = dialog.SetFileName(PCWSTR(name.as_ptr()));
        let opts = dialog.GetOptions().ok()?;
        let _ =
            dialog.SetOptions(opts | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST);
        dialog.Show(Some(owner)).ok()?;
        let item = dialog.GetResult().ok()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast()));
        text.map(PathBuf::from)
    }
}

pub fn pick_open_json(owner: HWND) -> Option<PathBuf> {
    let _com = ComGuard::init();
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filter = [COMDLG_FILTERSPEC {
            pszName: w!("JSON dosyaları (*.json)"),
            pszSpec: w!("*.json"),
        }];
        let _ = dialog.SetFileTypes(&filter);
        let _ = dialog.SetDefaultExtension(w!("json"));
        let opts = dialog.GetOptions().ok()?;
        let _ =
            dialog.SetOptions(opts | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST);
        dialog.Show(Some(owner)).ok()?;
        let item = dialog.GetResult().ok()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast()));
        text.map(PathBuf::from)
    }
}
