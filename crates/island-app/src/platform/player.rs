//! Brings the app that plays the music to the front.

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, EnumWindows, GW_OWNER, GetWindow, GetWindowTextLengthW,
    IsWindowVisible, SW_SHOWNORMAL,
};
use windows::core::{BOOL, HSTRING, w};

use super::{browser, shell};

/// Shows the player with this app id. In Chrome, the tab whose name has `title` in
/// it is selected too, if there is one. Looking for it can take a moment, so all of
/// it happens away from the caller's thread.
pub fn show(app_id: String, title: String) {
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        if is_chrome(&app_id) && (browser::open_playing_tab(&title) || browser::show_open_window())
        {
            return;
        }
        let Some(program) = program_name(&app_id) else {
            shell::activate(&app_id);
            return;
        };
        match find(program) {
            Found::Window(hwnd) => browser::raise(hwnd),
            // Closed to the notification area. Started again, it shows the copy
            // that runs.
            Found::Hidden(path) => unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let path = HSTRING::from(path);
                ShellExecuteW(None, w!("open"), &path, None, None, SW_SHOWNORMAL);
            },
            Found::Nothing => shell::activate(&app_id),
        }
    });
}

/// Chrome adds the profile to its id, except for the first one. A site installed as
/// an app has an id of its own kind, and is one to Windows.
fn is_chrome(app_id: &str) -> bool {
    let id = app_id.to_ascii_lowercase();
    id == "chrome" || (id.starts_with("chrome.") && !id.contains("_crx_"))
}

/// The program behind an id. Apps without an id of their own, such as Spotify from
/// its website, go by the name of their file.
fn program_name(app_id: &str) -> Option<&str> {
    if app_id.eq_ignore_ascii_case("msedge") {
        return Some("msedge.exe");
    }
    app_id
        .to_ascii_lowercase()
        .ends_with(".exe")
        .then(|| app_id.rsplit('\\').next().unwrap_or(app_id))
}

enum Found {
    Window(HWND),
    /// It runs without a window to see. Holds the path of the program.
    Hidden(String),
    Nothing,
}

struct Search<'a> {
    program: &'a str,
    found: Found,
}

/// Looks for the topmost window of the program.
fn find(program: &str) -> Found {
    let mut search = Search {
        program,
        found: Found::Nothing,
    };
    // Stopping early reports an error, which means nothing here.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
    search.found
}

unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `find` passes its own `Search`, which outlives the enumeration.
    let search = unsafe { &mut *(data.0 as *mut Search) };
    let Some(path) = browser::program_of(hwnd) else {
        return BOOL(1);
    };
    if !browser::is_program(&path, search.program) {
        return BOOL(1);
    }
    let is_main = unsafe {
        IsWindowVisible(hwnd).as_bool()
            && GetWindowTextLengthW(hwnd) > 0
            && GetWindow(hwnd, GW_OWNER).is_err()
    };
    if is_main {
        search.found = Found::Window(hwnd);
        return BOOL(0);
    }
    search.found = Found::Hidden(path);
    BOOL(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_browser_itself_is_chrome() {
        assert!(is_chrome("Chrome"));
        assert!(is_chrome("Chrome.UserData.Profile1"));
        assert!(!is_chrome("Chrome._crx_abcdef"));
        assert!(!is_chrome("Spotify.exe"));
    }

    #[test]
    fn an_app_without_an_id_goes_by_its_file() {
        assert_eq!(program_name("Spotify.exe"), Some("Spotify.exe"));
        assert_eq!(program_name("C:\\Apps\\Player.EXE"), Some("Player.EXE"));
        assert_eq!(program_name("MSEdge"), Some("msedge.exe"));
        assert_eq!(
            program_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
            None
        );
    }

    #[test]
    fn a_program_that_does_not_run_is_not_found() {
        assert!(matches!(find("islora-no-such-player.exe"), Found::Nothing));
    }
}
