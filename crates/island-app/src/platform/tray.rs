use std::cell::Cell;
use std::mem::size_of;

use island_core::update::Version;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

pub const MSG_TRAY: u32 = WM_APP + 1;

#[derive(Clone, Copy)]
enum ActiveMenu {
    Tray,
    Island { anchor_y: i32 },
}

thread_local! {
    static ACTIVE_MENU: Cell<Option<ActiveMenu>> = const { Cell::new(None) };
}

struct ActiveMenuGuard;

impl ActiveMenuGuard {
    fn new(menu: ActiveMenu) -> Self {
        ACTIVE_MENU.set(Some(menu));
        Self
    }
}

impl Drop for ActiveMenuGuard {
    fn drop(&mut self) {
        ACTIVE_MENU.set(None);
    }
}

pub(crate) fn menu_is_open() -> bool {
    ACTIVE_MENU.get().is_some()
}

pub(crate) struct IslandMenuBounds {
    pub target: RECT,
    pub animated_bottom: Option<i32>,
}

pub(crate) enum MenuPlacement {
    Tray,
    Island(Option<IslandMenuBounds>),
}

pub(crate) fn close_overlapped_island_menu(next_bottom: i32) {
    if let Some(ActiveMenu::Island { anchor_y }) = ACTIVE_MENU.get()
        && menu_should_close(anchor_y, next_bottom)
    {
        unsafe {
            let _ = EndMenu();
        }
    }
}

#[derive(Clone, PartialEq)]
pub enum Command {
    OpenSettings,
    ReceiveFromPhone,
    ReleaseNotes,
    Quit,
    MuteApp(String),
    Update,
}

const ID_SEPARATOR: usize = 0;
const ID_SETTINGS: usize = 1;
const ID_RELEASE_NOTES: usize = 2;
const ID_QUIT: usize = 3;
const ID_MUTE_APP: usize = 4;
const ID_UPDATE: usize = 5;
const ID_RECEIVE: usize = 6;

const RELEASE_NOTES: &str = concat!(
    "https://github.com/ucanalgan/islora/releases/tag/v",
    env!("CARGO_PKG_VERSION")
);
const BETA_RELEASE_NOTES: &str = "https://github.com/ucanalgan/islora/releases";

// Resource numbers from app.rc.
const ICON_WHITE: usize = 2;
const ICON_BLACK: usize = 3;

pub struct Tray {
    data: NOTIFYICONDATAW,
    white: HICON,
    black: HICON,
}

impl Tray {
    pub fn add(hwnd: HWND) -> Result<Self> {
        let (white, black) = (load_icon(hwnd, ICON_WHITE)?, load_icon(hwnd, ICON_BLACK)?);
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: MSG_TRAY,
            hIcon: if taskbar_is_light() { black } else { white },
            ..Default::default()
        };
        let tip: Vec<u16> = "Islora".encode_utf16().collect();
        data.szTip[..tip.len()].copy_from_slice(&tip);

        let mut tray = Self { data, white, black };
        tray.restore();
        Ok(tray)
    }

    /// A white icon would vanish on a light taskbar, and a black one on a dark.
    pub fn follow_theme(&mut self) {
        self.data.hIcon = if taskbar_is_light() {
            self.black
        } else {
            self.white
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &self.data);
        }
    }

    /// Adds the icon with the current taskbar theme. Also needed after Explorer
    /// restarts, which forgets it.
    pub fn restore(&mut self) {
        self.data.hIcon = if taskbar_is_light() {
            self.black
        } else {
            self.white
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &self.data);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
        }
    }
}

fn load_icon(hwnd: HWND, resource: usize) -> Result<HICON> {
    unsafe {
        let size = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(hwnd));
        let handle: HANDLE = LoadImageW(
            Some(GetModuleHandleW(None)?.into()),
            PCWSTR(resource as *const u16),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        )?;
        Ok(HICON(handle.0))
    }
}

fn taskbar_is_light() -> bool {
    theme_setting(w!("SystemUsesLightTheme")).is_some_and(|value| value != 0)
}

/// Whether Windows draws its own surfaces transparent. A missing value means yes.
pub fn transparency_is_on() -> bool {
    theme_setting(w!("EnableTransparency")).is_none_or(|value| value != 0)
}

fn theme_setting(name: PCWSTR) -> Option<u32> {
    let mut value = 0_u32;
    let mut size = size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    result.is_ok().then_some(value)
}

/// Decodes `WM_SETTINGCHANGE`, which Windows sends for many other settings too.
pub fn is_theme_change(lparam: LPARAM) -> bool {
    lparam.0 != 0
        && unsafe { PCWSTR(lparam.0 as *const u16).to_string() }
            .is_ok_and(|setting| setting == "ImmersiveColorSet")
}

fn menu_items(offer_mute: bool, offer_update: bool) -> Vec<usize> {
    let mut items = Vec::new();
    if offer_mute {
        items.extend([ID_MUTE_APP, ID_SEPARATOR]);
    }
    if offer_update {
        items.extend([ID_UPDATE, ID_SEPARATOR]);
    }
    items.extend([
        ID_SETTINGS,
        ID_RECEIVE,
        ID_RELEASE_NOTES,
        ID_SEPARATOR,
        ID_QUIT,
    ]);
    items
}

fn menu_anchor(cursor: POINT, target: RECT, animated_bottom: Option<i32>) -> POINT {
    POINT {
        x: cursor.x,
        y: target.bottom.max(animated_bottom.unwrap_or(target.bottom)),
    }
}

fn menu_should_close(anchor: i32, next_bottom: i32) -> bool {
    next_bottom > anchor
}

/// Blocks in a modal loop until the menu closes, so it must not be called
/// while the app state is borrowed.
pub(crate) fn track_menu(hwnd: HWND, menu: HMENU, placement: MenuPlacement) -> Option<usize> {
    if menu_is_open() {
        return None;
    }
    let mut cursor = POINT::default();
    unsafe { GetCursorPos(&mut cursor) }.ok()?;
    let (active_menu, island_popup) = match placement {
        MenuPlacement::Tray => (ActiveMenu::Tray, None),
        MenuPlacement::Island(bounds) => {
            let popup = bounds.map(|bounds| {
                let anchor = menu_anchor(cursor, bounds.target, bounds.animated_bottom);
                let exclusion = RECT {
                    bottom: anchor.y,
                    ..bounds.target
                };
                (anchor, exclusion)
            });
            let anchor_y = popup.as_ref().map_or(cursor.y, |(anchor, _)| anchor.y);
            (ActiveMenu::Island { anchor_y }, popup)
        }
    };
    let _active_menu = ActiveMenuGuard::new(active_menu);

    let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
    let chosen = unsafe {
        // Make clicks outside dismiss the popup and allow it to reopen.
        let _ = SetForegroundWindow(hwnd);
        let chosen = if let Some((anchor, exclusion)) = island_popup {
            let placement = TPMPARAMS {
                cbSize: size_of::<TPMPARAMS>() as u32,
                rcExclude: exclusion,
            };
            TrackPopupMenuEx(
                menu,
                (flags | TPM_TOPALIGN | TPM_LEFTALIGN | TPM_VERTICAL | TPM_NOANIMATION).0,
                anchor.x,
                anchor.y,
                hwnd,
                Some(&placement),
            )
        } else {
            TrackPopupMenu(menu, flags, cursor.x, cursor.y, None, hwnd, None)
        };
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        chosen.0 as usize
    };
    Some(chosen)
}

pub fn show_menu(
    hwnd: HWND,
    mute_offer: Option<String>,
    new_version: Option<Version>,
    placement: MenuPlacement,
) -> Option<Command> {
    let update_label = new_version.map(|version| {
        format!(
            "{}: {version}",
            crate::i18n::t("New version ready", "Yeni s\u{fc}r\u{fc}m haz\u{131}r")
        )
    });
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let appended = menu_items(mute_offer.is_some(), update_label.is_some())
            .into_iter()
            .try_for_each(|id| {
                let label = match id {
                    ID_MUTE_APP => crate::i18n::t("Mute this app", "Bu uygulamay\u{131} sustur"),
                    ID_UPDATE => update_label.as_deref().unwrap_or_default(),
                    ID_SETTINGS => crate::i18n::t("Settings", "Ayarlar"),
                    ID_RECEIVE => island_core::receive::title(crate::i18n::current()),
                    ID_RELEASE_NOTES => {
                        crate::i18n::t("Release notes", "S\u{fc}r\u{fc}m notlar\u{131}")
                    }
                    ID_QUIT => crate::i18n::t("Quit Islora", "Islora'dan \u{e7}\u{131}k"),
                    ID_SEPARATOR => return AppendMenuW(menu, MF_SEPARATOR, 0, None),
                    _ => unreachable!(),
                };
                AppendMenuW(menu, MF_STRING, id, &HSTRING::from(label))
            });

        let chosen = appended
            .ok()
            .and_then(|_| track_menu(hwnd, menu, placement));
        let _ = DestroyMenu(menu);
        match chosen? {
            ID_MUTE_APP => mute_offer.map(Command::MuteApp),
            ID_UPDATE => Some(Command::Update),
            ID_SETTINGS => Some(Command::OpenSettings),
            ID_RECEIVE => Some(Command::ReceiveFromPhone),
            ID_RELEASE_NOTES => Some(Command::ReleaseNotes),
            ID_QUIT => Some(Command::Quit),
            _ => None,
        }
    }
}

/// Opens the release page of `version` in the browser, for a newer release.
pub fn open_release_page(version: Version) {
    std::thread::spawn(move || unsafe {
        let url = format!("https://github.com/ucanalgan/islora/releases/tag/v{version}");
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            None,
            None,
            SW_SHOWNORMAL,
        );
    });
}

/// Opens this version's notes in the browser. The app itself fetches nothing.
pub fn open_release_notes() {
    // Handing a link to the browser can take a while, which the UI must not wait for.
    std::thread::spawn(|| unsafe {
        let url = if env!("CARGO_PKG_VERSION").contains('-') {
            BETA_RELEASE_NOTES
        } else {
            RELEASE_NOTES
        };
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            None,
            None,
            SW_SHOWNORMAL,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_anchor_uses_compact_pill_bottom() {
        let cursor = POINT { x: 960, y: 14 };
        let visible = RECT {
            left: 855,
            top: 6,
            right: 1065,
            bottom: 42,
        };

        let anchor = menu_anchor(cursor, visible, None);

        assert_eq!(anchor.x, cursor.x);
        assert_eq!(anchor.y, visible.bottom);
    }

    #[test]
    fn menu_anchor_uses_expanded_panel_bottom_on_an_offset_monitor() {
        let cursor = POINT { x: -960, y: 214 };
        let visible = RECT {
            left: -1160,
            top: 206,
            right: -760,
            bottom: 376,
        };

        let anchor = menu_anchor(cursor, visible, Some(242));

        assert_eq!(anchor.x, cursor.x);
        assert_eq!(anchor.y, visible.bottom);
    }

    #[test]
    fn menu_anchor_uses_animated_bottom_while_the_panel_shrinks() {
        let cursor = POINT { x: 960, y: 96 };
        let target = RECT {
            left: 855,
            top: 6,
            right: 1065,
            bottom: 42,
        };

        let anchor = menu_anchor(cursor, target, Some(154));

        assert_eq!(anchor.x, cursor.x);
        assert_eq!(anchor.y, 154);
    }

    #[test]
    fn menu_anchor_closes_only_when_island_growth_crosses_it() {
        assert!(!menu_should_close(154, 42));
        assert!(!menu_should_close(154, 154));
        assert!(menu_should_close(154, 155));
    }

    #[test]
    fn a_new_version_stands_apart_in_the_menu() {
        assert_eq!(
            menu_items(false, true)[..3],
            [ID_UPDATE, ID_SEPARATOR, ID_SETTINGS]
        );
        assert_eq!(
            menu_items(true, true)[..5],
            [
                ID_MUTE_APP,
                ID_SEPARATOR,
                ID_UPDATE,
                ID_SEPARATOR,
                ID_SETTINGS
            ]
        );
    }

    #[test]
    fn menu_items_offer_mute_first_only_for_a_shown_notification() {
        assert_eq!(
            menu_items(false, false),
            [
                ID_SETTINGS,
                ID_RECEIVE,
                ID_RELEASE_NOTES,
                ID_SEPARATOR,
                ID_QUIT
            ]
        );
        assert_eq!(
            menu_items(true, false),
            [
                ID_MUTE_APP,
                ID_SEPARATOR,
                ID_SETTINGS,
                ID_RECEIVE,
                ID_RELEASE_NOTES,
                ID_SEPARATOR,
                ID_QUIT,
            ]
        );
    }
}
