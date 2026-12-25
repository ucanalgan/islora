//! Finds the Chrome window or the tab that is already open, for a Chrome
//! notification that cannot be clicked itself and for what plays in a tab.

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationSelectionItemPattern, TreeScope_Descendants,
    UIA_ControlTypePropertyId, UIA_SelectionItemPatternId, UIA_TabItemControlTypeId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, SW_RESTORE, SetForegroundWindow,
    ShowWindow,
};
use windows::core::{BOOL, PWSTR, Result};

pub const WHATSAPP_SITE: &str = "https://web.whatsapp.com";

pub fn is_chrome_notice(app_id: &str) -> bool {
    app_id.eq_ignore_ascii_case("chrome")
}

pub fn is_whatsapp_title(title: &str) -> bool {
    title.trim().eq_ignore_ascii_case("whatsapp")
}

fn is_whatsapp_tab(title: &str) -> bool {
    let mut title = title.trim();
    if let Some(rest) = title.strip_prefix('(')
        && let Some((count, rest)) = rest.split_once(')')
        && !count.is_empty()
        && count.chars().all(|c| c.is_ascii_digit())
    {
        title = rest.trim_start();
    }
    title.eq_ignore_ascii_case("whatsapp")
        || title
            .get(..9)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("whatsapp "))
}

/// Called on the shell worker's COM thread. Returns false if no tab can be selected.
pub fn open_whatsapp_tab() -> bool {
    unsafe { find_and_select(is_whatsapp_tab).unwrap_or(false) }
}

/// Selects the tab that plays `title`, which sites put in the name of the tab. Same
/// thread and result as above.
pub fn open_playing_tab(title: &str) -> bool {
    let title = title.trim().to_lowercase();
    !title.is_empty()
        && unsafe { find_and_select(|tab| tab.to_lowercase().contains(&title)).unwrap_or(false) }
}

/// Comes back from the taskbar if need be, and to the front.
pub fn raise(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Brings the Chrome window used last to the front. Returns false if none is open.
pub fn show_open_window() -> bool {
    let windows = unsafe { chrome_windows() };
    // Small helper windows have no title, but neither has a window just opened.
    let titled = |hwnd: &&HWND| unsafe { GetWindowTextLengthW(**hwnd) } > 0;
    let Some(&hwnd) = windows.iter().find(titled).or(windows.first()) else {
        return false;
    };
    raise(hwnd);
    true
}

/// The visible Chrome windows, the one on top first.
unsafe fn chrome_windows() -> Vec<HWND> {
    let mut windows: Vec<HWND> = Vec::new();
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        let mut class = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
        if String::from_utf16_lossy(&class[..len]) == "Chrome_WidgetWin_1"
            && unsafe { IsWindowVisible(hwnd) }.as_bool()
            && unsafe { is_chrome(hwnd) }
        {
            unsafe { &mut *(data.0 as *mut Vec<HWND>) }.push(hwnd);
        }
        BOOL(1)
    }
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut windows as *mut _ as isize)) };
    windows
}

unsafe fn find_and_select(wanted: impl Fn(&str) -> bool) -> Result<bool> {
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)? };
    let mut value = VARIANT::default();
    unsafe {
        (*value.Anonymous.Anonymous).vt = VT_I4;
        (*value.Anonymous.Anonymous).Anonymous.lVal = UIA_TabItemControlTypeId.0;
    }
    let condition =
        unsafe { automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &value)? };
    let mut windows = unsafe { chrome_windows() };
    // Prefer the current Chrome window when it has a matching tab.
    let foreground = unsafe { GetForegroundWindow() };
    windows.sort_by_key(|window| *window != foreground);
    for hwnd in windows {
        let Ok(root) = (unsafe { automation.ElementFromHandle(hwnd) }) else {
            continue;
        };
        let Ok(tabs) = (unsafe { root.FindAll(TreeScope_Descendants, &condition) }) else {
            continue;
        };
        for index in 0..unsafe { tabs.Length()? } {
            let Ok(tab) = (unsafe { tabs.GetElement(index) }) else {
                continue;
            };
            let Ok(name) = (unsafe { tab.CurrentName() }) else {
                continue;
            };
            if !wanted(&name.to_string()) {
                continue;
            }
            let Ok(selection) = (unsafe {
                tab.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                    UIA_SelectionItemPatternId,
                )
            }) else {
                continue;
            };
            if unsafe { IsIconic(hwnd) }.as_bool() {
                let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
            }
            if unsafe { selection.Select() }.is_ok() {
                let _ = unsafe { SetForegroundWindow(hwnd) };
                return Ok(true);
            }
        }
    }
    Ok(false)
}

unsafe fn is_chrome(hwnd: HWND) -> bool {
    program_of(hwnd).is_some_and(|path| is_program(&path, "chrome.exe"))
}

/// Whether `path` leads to a program with this file name.
pub fn is_program(path: &str, name: &str) -> bool {
    path.rsplit('\\')
        .next()
        .is_some_and(|file| file.eq_ignore_ascii_case(name))
}

/// The full path of the program a window belongs to.
pub fn program_of(hwnd: HWND) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_FORMAT(0),
            PWSTR(path.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        result.ok()?;
    }
    Some(String::from_utf16_lossy(&path[..len as usize]))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_whatsapp_chrome_notices_use_tab_selection() {
        assert!(is_chrome_notice("Chrome") && is_whatsapp_title("WhatsApp"));
        assert!(!is_whatsapp_title("Other app"));
        assert!(!is_chrome_notice("Other"));
        assert!(is_whatsapp_tab("(2) WhatsApp - Google Chrome"));
        assert!(is_whatsapp_tab("WhatsApp"));
        assert!(!is_whatsapp_tab("Search for WhatsApp"));
    }
}
