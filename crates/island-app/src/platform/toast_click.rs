//! Clicks a Windows notification on the user's behalf, so that the app or the
//! website that sent it opens what the notification is about.
//!
//! The notification listener hides what a click would hand to the app, so it is
//! looked up in the list Windows keeps, for the clicked notification only and
//! without keeping or logging any of it. Windows does not document that list;
//! whenever something about it is not as expected, the caller falls back to
//! opening the app.

use std::ffi::{CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use windows::Data::Xml::Dom::XmlDocument;
use windows::Win32::Foundation::{HMODULE, PROPERTYKEY};
use windows::Win32::System::Com::StructuredStorage::{PropVariantToGUID, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, CLSIDFromString, CoCreateInstance, CoTaskMemFree,
    IPersistFile, STGM_READ,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::Notifications::INotificationActivationCallback;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_LocalAppData, FOLDERID_Programs, IShellLinkW,
    KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellExecuteW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::{GUID, HSTRING, Interface, PCSTR, PCWSTR, s, w};

/// `System.AppUserModel.ToastActivatorCLSID`: the class an app names in its
/// Start menu entry to be told about clicks.
const TOAST_ACTIVATOR: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 26,
};
/// `System.AppUserModel.ID`
const APP_ID: PROPERTYKEY = PROPERTYKEY {
    pid: 5,
    ..TOAST_ACTIVATOR
};
const MAX_MENU_DEPTH: usize = 3;
const MAX_PAYLOAD_BYTES: usize = 64 * 1024;

/// What a click on a notification does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Click {
    /// The app gets this text and knows what it means.
    Tell(String),
    /// Windows opens this link.
    Link(String),
}

/// What is known about a clicked notification.
pub struct Toast {
    click: Click,
}

impl Toast {
    /// Reads one notification. Blocks for a moment, so not for the island's thread.
    pub fn find(id: u32, app_id: &str) -> Option<Self> {
        let xml = payload(&list_path()?, id, app_id)?;
        Some(Self {
            click: parse(&xml)?,
        })
    }

    /// Whether a website sent it, according to the text Chrome keeps with it.
    pub fn is_from(&self, site: &str) -> bool {
        matches!(&self.click, Click::Tell(text)
            if text.split('|').any(|part| part.trim_end_matches('/') == site))
    }

    /// Returns false if the app has no way to be told, or refused.
    pub fn open(&self, app_id: &str) -> bool {
        match &self.click {
            Click::Link(link) => {
                let link = HSTRING::from(link.as_str());
                let result =
                    unsafe { ShellExecuteW(None, w!("open"), &link, None, None, SW_SHOWNORMAL) };
                result.0 as isize > 32
            }
            // An app from the Store is told in ways only Windows has. Starting it
            // with the text instead could make it do something else.
            Click::Tell(_) if app_id.contains('!') => false,
            Click::Tell(text) => activator(app_id).is_some_and(|class| unsafe {
                // The click came to the island, which passes on the right to
                // come to the front.
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                CoCreateInstance::<_, INotificationActivationCallback>(
                    &class,
                    None,
                    CLSCTX_LOCAL_SERVER,
                )
                .and_then(|app| {
                    app.Activate(&HSTRING::from(app_id), &HSTRING::from(text.as_str()), &[])
                })
                .is_ok()
            }),
        }
    }
}

/// The class an app registered to hear about clicks, in the registry or with
/// its entry in the Start menu.
fn activator(app_id: &str) -> Option<GUID> {
    registered_activator(app_id).or_else(|| {
        [&FOLDERID_CommonPrograms, &FOLDERID_Programs]
            .into_iter()
            .filter_map(known_folder)
            .find_map(|folder| shortcut_activator(&folder, app_id, 0))
    })
}

fn registered_activator(app_id: &str) -> Option<GUID> {
    // It is one key name, not a path to some other key.
    if app_id.contains('\\') {
        return None;
    }
    let key = HSTRING::from(format!("AppUserModelId\\{app_id}"));
    let mut text = [0u16; 64];
    let mut size = size_of_val(&text) as u32;
    unsafe {
        RegGetValueW(
            HKEY_CLASSES_ROOT,
            &key,
            w!("CustomActivator"),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .ok()
        .ok()?;
        CLSIDFromString(PCWSTR(text.as_ptr())).ok()
    }
}

fn shortcut_activator(folder: &Path, app_id: &str, depth: usize) -> Option<GUID> {
    let mut folders = Vec::new();
    for entry in std::fs::read_dir(folder).ok()?.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            folders.push(path);
        } else if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
            && let Some(class) = activator_of(&path, app_id)
        {
            return Some(class);
        }
    }
    if depth >= MAX_MENU_DEPTH {
        return None;
    }
    folders
        .iter()
        .find_map(|folder| shortcut_activator(folder, app_id, depth + 1))
}

fn activator_of(shortcut: &Path, app_id: &str) -> Option<GUID> {
    unsafe {
        // Reading the file alone is much faster than asking for a shell item.
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>()
            .ok()?
            .Load(&HSTRING::from(shortcut.as_os_str()), STGM_READ)
            .ok()?;
        let properties: IPropertyStore = link.cast().ok()?;
        let owner = PropVariantToStringAlloc(&properties.GetValue(&APP_ID).ok()?).ok()?;
        let same = owner
            .to_string()
            .is_ok_and(|owner| owner.eq_ignore_ascii_case(app_id));
        CoTaskMemFree(Some(owner.0.cast()));
        if !same {
            return None;
        }
        PropVariantToGUID(&properties.GetValue(&TOAST_ACTIVATOR).ok()?).ok()
    }
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast()));
        path.map(PathBuf::from)
    }
}

fn parse(xml: &str) -> Option<Click> {
    let document = XmlDocument::new().ok()?;
    document.LoadXml(&HSTRING::from(xml)).ok()?;
    let toast = document.DocumentElement().ok()?;
    let attribute = |name: &str| {
        toast
            .GetAttribute(&HSTRING::from(name))
            .map(|value| value.to_string())
            .unwrap_or_default()
    };
    let launch = attribute("launch");
    if attribute("activationType").eq_ignore_ascii_case("protocol") {
        return is_link(&launch).then_some(Click::Link(launch));
    }
    // Without a text the app still learns about the click.
    Some(Click::Tell(launch))
}

/// A link has a scheme. Without this check a path to a program would run it.
fn is_link(text: &str) -> bool {
    text.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
            && !scheme.eq_ignore_ascii_case("file")
            && !scheme.eq_ignore_ascii_case("shell")
    })
}

fn list_path() -> Option<PathBuf> {
    let local = known_folder(&FOLDERID_LocalAppData)?;
    Some(local.join(r"Microsoft\Windows\Notifications\wpndatabase.db"))
}

type Handle = *mut c_void;

/// The few functions needed from the SQLite that is part of Windows.
struct Sqlite {
    open: unsafe extern "C" fn(*const c_char, *mut Handle, c_int, *const c_char) -> c_int,
    close: unsafe extern "C" fn(Handle) -> c_int,
    busy_timeout: unsafe extern "C" fn(Handle, c_int) -> c_int,
    prepare: unsafe extern "C" fn(
        Handle,
        *const c_char,
        c_int,
        *mut Handle,
        *mut *const c_char,
    ) -> c_int,
    bind_int64: unsafe extern "C" fn(Handle, c_int, i64) -> c_int,
    bind_text: unsafe extern "C" fn(Handle, c_int, *const c_char, c_int, isize) -> c_int,
    step: unsafe extern "C" fn(Handle) -> c_int,
    column_blob: unsafe extern "C" fn(Handle, c_int) -> *const u8,
    column_bytes: unsafe extern "C" fn(Handle, c_int) -> c_int,
    finalize: unsafe extern "C" fn(Handle) -> c_int,
}

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_OPEN_READONLY: c_int = 1;

fn sqlite_module() -> Option<HMODULE> {
    unsafe { LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.ok()
}

impl Sqlite {
    fn load() -> Option<Self> {
        let module = sqlite_module()?;
        /// # Safety
        /// `F` has to be the type of the function called `name`.
        unsafe fn function<F: Copy>(module: HMODULE, name: PCSTR) -> Option<F> {
            let found = unsafe { GetProcAddress(module, name) }?;
            assert_eq!(size_of::<F>(), size_of_val(&found));
            Some(unsafe { std::mem::transmute_copy(&found) })
        }
        unsafe {
            Some(Self {
                open: function(module, s!("sqlite3_open_v2"))?,
                close: function(module, s!("sqlite3_close"))?,
                busy_timeout: function(module, s!("sqlite3_busy_timeout"))?,
                prepare: function(module, s!("sqlite3_prepare_v2"))?,
                bind_int64: function(module, s!("sqlite3_bind_int64"))?,
                bind_text: function(module, s!("sqlite3_bind_text"))?,
                step: function(module, s!("sqlite3_step"))?,
                column_blob: function(module, s!("sqlite3_column_blob"))?,
                column_bytes: function(module, s!("sqlite3_column_bytes"))?,
                finalize: function(module, s!("sqlite3_finalize"))?,
            })
        }
    }
}

/// The XML of one notification of one app.
fn payload(list: &Path, id: u32, app_id: &str) -> Option<String> {
    let sqlite = Sqlite::load()?;
    let path = CString::new(list.to_str()?).ok()?;
    let app_id = CString::new(app_id).ok()?;
    let query = c"SELECT n.Payload FROM Notification n \
        JOIN NotificationHandler h ON n.HandlerId = h.RecordId \
        WHERE n.Id = ?1 AND n.Type = 'toast' AND h.PrimaryId = ?2 COLLATE NOCASE";
    unsafe {
        let mut database = null_mut();
        let mut found = None;
        let flags = SQLITE_OPEN_READONLY;
        if (sqlite.open)(path.as_ptr(), &mut database, flags, std::ptr::null()) == SQLITE_OK {
            (sqlite.busy_timeout)(database, 300);
            let mut statement = null_mut();
            let text = query.as_ptr();
            if (sqlite.prepare)(database, text, -1, &mut statement, null_mut()) == SQLITE_OK
                && (sqlite.bind_int64)(statement, 1, id.into()) == SQLITE_OK
                // 0: the text stays where it is until the statement is done.
                && (sqlite.bind_text)(statement, 2, app_id.as_ptr(), -1, 0) == SQLITE_OK
                && (sqlite.step)(statement) == SQLITE_ROW
            {
                let bytes = (sqlite.column_blob)(statement, 0);
                let length = (sqlite.column_bytes)(statement, 0).max(0) as usize;
                if !bytes.is_null() && (1..=MAX_PAYLOAD_BYTES).contains(&length) {
                    let bytes = std::slice::from_raw_parts(bytes, length);
                    found = std::str::from_utf8(bytes).ok().map(str::to_owned);
                }
            }
            (sqlite.finalize)(statement);
        }
        // Even a list that could not be opened has to be closed.
        (sqlite.close)(database);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHROME: &str = r#"<toast launch="0|0|Default|0|https://web.whatsapp.com/|p#https://web.whatsapp.com/#01"><visual><binding template="ToastGeneric"><text>Someone</text><text>Hello</text></binding></visual></toast>"#;

    /// Creates a list with the parts of the real one that are used.
    fn list_with(name: &str, rows: &[(u32, &str, &str, &str)]) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("islora-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("list.db");
        let mut script = String::from(
            "CREATE TABLE NotificationHandler(RecordId INTEGER, PrimaryId TEXT);\
             CREATE TABLE Notification(Id INTEGER, HandlerId INTEGER, Type TEXT, Payload BLOB);",
        );
        for (row, (id, app, kind, xml)) in rows.iter().enumerate() {
            script += &format!(
                "INSERT INTO NotificationHandler VALUES({row}, '{app}');\
                 INSERT INTO Notification VALUES({id}, {row}, '{kind}', CAST('{xml}' AS BLOB));"
            );
        }
        type Exec =
            unsafe extern "C" fn(Handle, *const c_char, Handle, Handle, *mut *mut c_char) -> c_int;
        let sqlite = Sqlite::load().unwrap();
        let (file, script) = (
            CString::new(path.to_str().unwrap()).unwrap(),
            CString::new(script).unwrap(),
        );
        unsafe {
            let exec = GetProcAddress(sqlite_module().unwrap(), s!("sqlite3_exec")).unwrap();
            let exec: Exec = std::mem::transmute(exec);
            let mut database = null_mut();
            // Read, write and create.
            assert_eq!(
                (sqlite.open)(file.as_ptr(), &mut database, 6, std::ptr::null()),
                SQLITE_OK
            );
            let done = exec(
                database,
                script.as_ptr(),
                null_mut(),
                null_mut(),
                null_mut(),
            );
            assert_eq!(done, SQLITE_OK);
            assert_eq!((sqlite.close)(database), SQLITE_OK);
        }
        path
    }

    #[test]
    fn only_the_clicked_notification_of_that_app_is_read() {
        let path = list_with(
            "rows",
            &[
                (7, "Chrome", "toast", CHROME),
                (8, "Other", "toast", "<toast launch=\"other\"/>"),
                (9, "Chrome", "tile", "<tile/>"),
            ],
        );
        assert_eq!(payload(&path, 7, "chrome").as_deref(), Some(CHROME));
        assert_eq!(payload(&path, 8, "Chrome"), None);
        assert_eq!(payload(&path, 9, "Chrome"), None);
        assert_eq!(payload(&path, 10, "Chrome"), None);
        assert_eq!(payload(&path, 7, "x' OR '1'='1"), None);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_list_that_is_missing_or_different_is_no_notification() {
        let folder = std::env::temp_dir().join(format!("islora-odd-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let missing = folder.join("missing.db");
        assert_eq!(payload(&missing, 7, "Chrome"), None);
        assert!(!missing.exists());
        let odd = folder.join("odd.db");
        std::fs::write(&odd, "not a database").unwrap();
        assert_eq!(payload(&odd, 7, "Chrome"), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_click_tells_the_app_or_opens_a_link() {
        let toast = Toast {
            click: parse(CHROME).unwrap(),
        };
        assert!(matches!(&toast.click, Click::Tell(text) if text.starts_with("0|0|Default|")));
        assert!(toast.is_from("https://web.whatsapp.com"));
        assert!(!toast.is_from("https://whatsapp.com"));
        assert_eq!(
            parse(r#"<toast activationType="protocol" launch="mailto:a@b.c"/>"#),
            Some(Click::Link("mailto:a@b.c".into()))
        );
        assert_eq!(parse("<toast/>"), Some(Click::Tell(String::new())));
        assert_eq!(
            parse(r#"<toast activationType="protocol" launch="C:\a.exe"/>"#),
            None
        );
        assert_eq!(parse("not xml"), None);
    }

    #[test]
    fn a_link_never_starts_a_program_by_its_path() {
        for text in [
            r"C:\Windows\notepad.exe",
            "notepad.exe",
            "file:///C:/Windows/notepad.exe",
            "shell:AppsFolder",
            r"\\server\share\a.exe",
            "",
        ] {
            assert!(!is_link(text), "{text}");
        }
        assert!(is_link("https://example.com"));
        assert!(is_link("ms-settings:display"));
    }

    #[test]
    fn a_store_app_is_left_to_the_caller() {
        let toast = Toast {
            click: Click::Tell("chat=1".into()),
        };
        assert!(!toast.open("Some.App_123!App"));
    }

    /// `cargo test -p island-app -- --ignored chrome_names`, on a machine with Chrome.
    #[test]
    #[ignore]
    fn chrome_names_a_class_for_clicks() {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let started = std::time::Instant::now();
        let class = activator("Chrome").unwrap();
        eprintln!("found in {:?}", started.elapsed());
        assert_eq!(activator("No.Such.App"), None);
        eprintln!("both in {:?}", started.elapsed());
        assert_eq!(
            class,
            GUID::from_u128(0xa2c6cb58_c076_425c_acb7_6d19d64428cd)
        );
    }
}
