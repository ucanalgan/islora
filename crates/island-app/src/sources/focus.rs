//! Follows and drives Windows focus sessions through the Clock app.
//!
//! Windows reserves its own session API for approved apps, but the Clock app
//! accepts `ms-clock:` links and answers a service, which is how its widget works.
//! The settings record tells when anything changed, so this thread sleeps until
//! then. See `island_core::focus` for how the sources are combined.

use std::mem::size_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use island_core::focus::{self, ClockFocus, FocusRecord, FocusStatus};
use windows::ApplicationModel::AppService::{AppServiceConnection, AppServiceConnectionStatus};
use windows::Foundation::Collections::ValueSet;
use windows::Foundation::{IPropertyValue, PropertyValue, TypedEventHandler};
use windows::UI::Shell::FocusSessionManager;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WIN32_ERROR, WPARAM};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET,
    REG_NOTIFY_CHANGE_NAME, RRF_RT_REG_BINARY, RegCloseKey, RegGetValueW, RegNotifyChangeKeyValue,
    RegOpenKeyExW,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_HIDE, WM_APP};
use windows::core::{HSTRING, IInspectable, Interface, PCWSTR, Result, h, w};

use super::calendar::unix_now;

pub const MSG_FOCUS: u32 = WM_APP + 8;
/// The Clock app could not take a session. `wParam` holds its length in minutes.
pub const MSG_FOCUS_REFUSED: u32 = WM_APP + 9;

const STORE: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\CloudStore\\Store\\DefaultAccount\\Current");
const RECORD_FOLDER: PCWSTR = w!(
    "Software\\Microsoft\\Windows\\CurrentVersion\\CloudStore\\Store\\DefaultAccount\\Current\\default$windows.data.shell.focusactivesessions"
);
const RECORD: PCWSTR = w!(
    "Software\\Microsoft\\Windows\\CurrentVersion\\CloudStore\\Store\\DefaultAccount\\Current\\default$windows.data.shell.focusactivesessions\\windows.data.shell.focusactivesessions"
);
const END_LINK: &str = "ms-clock://resetfocustimer";
const CLOCK_SERVICE: &str = "ms-alarmsService";
const CLOCK_PACKAGE: &str = "Microsoft.WindowsAlarms_8wekyb3d8bbwe";
/// Windows writes the record a moment before the session counts as active.
const SETTLE: Duration = Duration::from_millis(400);
/// A stuck Clock app must not stop sessions from being followed.
const CLOCK_TIMEOUT: Duration = Duration::from_secs(8);
/// How long a session may take to begin or end. The Clock app may have to launch.
const SESSION_CHANGE_TIMEOUT: Duration = Duration::from_secs(10);
const SESSION_CHANGE_CHECK: Duration = Duration::from_millis(50);
/// What the Clock app needs between ending a session and taking the next.
const BETWEEN_SESSIONS: Duration = Duration::from_millis(300);

/// Asks Windows to run a focus session. `isAot=false` keeps Clock's floating
/// timer off the screen, since the island already shows the time. A machine
/// without the Clock app answers with `MSG_FOCUS_REFUSED`.
///
/// The Clock app starts a session with the length from the link before, and only
/// then stores the new one. Neither the order of the words nor its `endTime` word
/// changes that. So a first session stores the length and is ended at once, and
/// a second one runs with it, which takes about a second in all.
pub fn start_session(hwnd: HWND, minutes: u64) {
    let window = hwnd.0 as isize;
    let link = format!(
        "ms-clock://createfocustimer?skipBreaks=true&isAot=false&force=true&duration={minutes}"
    );
    let _ = std::thread::Builder::new()
        .name("focus-start".into())
        .spawn(move || {
            // SAFETY: Initializing WinRT MTA on this dedicated worker thread has no preconditions.
            unsafe {
                let _ = RoInitialize(RO_INIT_MULTITHREADED);
            }
            if focus_is_active() {
                end_and_wait();
            }
            if !open_link(&link) {
                // SAFETY: Posting a custom message to the app HWND is thread-safe; Windows ignores invalid handles.
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(window as _)),
                        MSG_FOCUS_REFUSED,
                        WPARAM(minutes as usize),
                        LPARAM(0),
                    );
                }
                return;
            }
            if wait_for_focus(true) {
                end_and_wait();
                open_link(&link);
            }
        });
}

fn focus_is_active() -> bool {
    FocusSessionManager::GetDefault()
        .and_then(|manager| manager.IsFocusActive())
        .unwrap_or(false)
}

/// Returns whether it got there in time.
fn wait_for_focus(active: bool) -> bool {
    let deadline = Instant::now() + SESSION_CHANGE_TIMEOUT;
    while focus_is_active() != active {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(SESSION_CHANGE_CHECK);
    }
    true
}

fn end_and_wait() {
    open_link(END_LINK);
    wait_for_focus(false);
    std::thread::sleep(BETWEEN_SESSIONS);
}

pub fn pause_session() {
    open_link_later("ms-clock://pausefocustimer");
}

pub fn resume_session() {
    open_link_later("ms-clock://resumefocustimer");
}

pub fn end_session() {
    open_link_later(END_LINK);
}

/// Handing a link to its app can take a while, which the UI must not wait for.
fn open_link_later(link: &'static str) {
    let _ = std::thread::Builder::new()
        .name("focus-link".into())
        .spawn(move || {
            open_link(link);
        });
}

/// Returns whether Windows found an app for it.
fn open_link(link: &str) -> bool {
    // SAFETY: `w!("open")` and `HSTRING` are valid NUL-terminated UTF-16 strings for the call duration.
    let result =
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(link), None, None, SW_HIDE) };
    // Values up to 32 are error codes.
    result.0 as isize > 32
}

struct RegKey(HKEY);

impl Drop for RegKey {
    fn drop(&mut self) {
        // SAFETY: `self.0` was opened via `RegOpenKeyExW` and is owned exclusively by this wrapper.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

pub struct FocusWatch {
    updates: Receiver<FocusStatus>,
    changed: Option<HANDLE>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl FocusWatch {
    pub fn start(hwnd: HWND) -> Self {
        let (publish, updates) = mpsc::channel();
        let window = hwnd.0 as isize;
        let stop = Arc::new(AtomicBool::new(false));
        // SAFETY: Creating an unnamed auto-reset event with default security attributes has no preconditions.
        let changed = unsafe { CreateEventW(None, false, false, None) }.ok();
        let mut worker = None;
        if let Some(event) = changed {
            let signal = event.0 as isize;
            let worker_stop = stop.clone();
            match std::thread::Builder::new()
                .name("focus".into())
                .spawn(move || {
                    run(window, HANDLE(signal as _), worker_stop, publish);
                }) {
                Ok(handle) => worker = Some(handle),
                Err(error) => eprintln!("focus thread failed to start: {error}"),
            }
        }
        Self {
            updates,
            changed,
            stop,
            worker,
        }
    }

    pub fn latest(&self) -> Option<FocusStatus> {
        self.updates.try_iter().last()
    }

    /// Asks for a fresh report even though nothing seems to have changed.
    pub fn recheck(&self) {
        if let Some(changed) = self.changed {
            // SAFETY: `changed` is a valid event handle owned by `FocusWatch` until `Drop`.
            unsafe {
                let _ = SetEvent(changed);
            }
        }
    }
}

impl Drop for FocusWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(changed) = self.changed {
            // SAFETY: `changed` is still open and valid until after `worker` is joined below.
            unsafe {
                let _ = SetEvent(changed);
            }
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        if let Some(changed) = self.changed.take() {
            // SAFETY: The worker thread has exited, so no other thread holds or waits on `changed`.
            unsafe {
                let _ = CloseHandle(changed);
            }
        }
    }
}

fn open(path: PCWSTR) -> Option<RegKey> {
    let mut key = HKEY::default();
    let access = KEY_READ | KEY_NOTIFY;
    // SAFETY: `path` is a static NUL-terminated UTF-16 string and `key` is a valid out-pointer.
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path, None, access, &mut key) };
    status.is_ok().then_some(RegKey(key))
}

fn run(window: isize, changed: HANDLE, stop: Arc<AtomicBool>, publish: Sender<FocusStatus>) {
    // SAFETY: Initializing WinRT MTA on this dedicated worker thread has no preconditions.
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }

    // The official event catches what the record misses, and the other way round.
    let manager = FocusSessionManager::GetDefault().ok();
    let signal = changed.0 as isize;
    let cb_stop = stop.clone();
    let token = manager.as_ref().and_then(|manager| {
        manager
            .IsFocusActiveChanged(
                &TypedEventHandler::<FocusSessionManager, IInspectable>::new(move |_, _| {
                    if !cb_stop.load(Ordering::Acquire) {
                        // SAFETY: `changed` stays open until `FocusWatch::drop` joins this thread
                        // after removing the handler below.
                        unsafe {
                            let _ = SetEvent(HANDLE(signal as _));
                        }
                    }
                    Ok(())
                }),
            )
            .ok()
    });

    let mut folder: Option<RegKey> = None;
    let mut first = true;
    while !stop.load(Ordering::Acquire) {
        // The record only exists once a first session has run. Until then a new
        // key in the store is the sign to look again.
        if folder.is_none() {
            folder = open(RECORD_FOLDER);
        }
        let store = if folder.is_none() { open(STORE) } else { None };
        let armed = match (folder.as_ref(), store.as_ref()) {
            // Windows replaces the record's key rather than writing into it, so
            // the folder above it is what stays valid to watch.
            (Some(folder), _) => {
                let filter = REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET;
                // SAFETY: `folder.0` and `changed` are valid handles for this asynchronous registration.
                unsafe { RegNotifyChangeKeyValue(folder.0, true, filter, Some(changed), true) }
            }
            (None, Some(store)) => {
                // SAFETY: `store.0` and `changed` are valid handles for this asynchronous registration.
                unsafe {
                    RegNotifyChangeKeyValue(
                        store.0,
                        false,
                        REG_NOTIFY_CHANGE_NAME,
                        Some(changed),
                        true,
                    )
                }
            }
            (None, None) => break,
        };
        if armed != WIN32_ERROR(0) {
            break;
        }
        if !first {
            // Interruptible settle delay so shutdown does not stall for 400 ms.
            // SAFETY: `changed` is a valid event handle.
            unsafe {
                WaitForSingleObject(changed, SETTLE.as_millis() as u32);
            }
            if stop.load(Ordering::Acquire) {
                break;
            }
        }
        if publish.send(read_status(first)).is_err() {
            break;
        }
        first = false;
        // SAFETY: Posting to the app window and waiting on `changed` are safe; `store` drops at loop end.
        unsafe {
            let _ = PostMessageW(Some(HWND(window as _)), MSG_FOCUS, WPARAM(0), LPARAM(0));
            WaitForSingleObject(changed, INFINITE);
        }
    }

    if let (Some(manager), Some(token)) = (manager, token) {
        let _ = manager.RemoveIsFocusActiveChanged(token);
    }
}

/// At startup the Clock is only asked if a session seems to be on, so opening
/// the island does not wake another app for nothing.
fn read_status(at_startup: bool) -> FocusStatus {
    let active = focus_is_active();
    let record = read_record();
    let now = unix_now();
    let clock = if at_startup && !active && record.is_none_or(|record| record.ends <= now) {
        None
    } else {
        ask_clock()
    };
    focus::combine(active, record, clock, now)
}

/// Gives up after a while, leaving the waiting call on its own thread.
fn ask_clock() -> Option<ClockFocus> {
    let (reply, answer) = mpsc::channel();
    let asking = std::thread::Builder::new()
        .name("focus clock".into())
        .spawn(move || {
            // SAFETY: Initializing WinRT MTA on this dedicated worker thread has no preconditions.
            unsafe {
                let _ = RoInitialize(RO_INIT_MULTITHREADED);
            }
            let _ = reply.send(clock_state().ok().flatten());
        });
    asking.ok()?;
    answer.recv_timeout(CLOCK_TIMEOUT).ok().flatten()
}

fn read_record() -> Option<FocusRecord> {
    let key = open(RECORD)?;
    let mut record = [0_u8; 1024];
    let mut size = size_of::<[u8; 1024]>() as u32;
    // SAFETY: `key.0` is an open registry key and `record` has length `size` bytes.
    let status = unsafe {
        RegGetValueW(
            key.0,
            None,
            w!("Data"),
            RRF_RT_REG_BINARY,
            None,
            Some(record.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status != WIN32_ERROR(0) {
        return None;
    }
    focus::parse_record(record.get(..size as usize)?)
}

/// `Ok(None)` means the service answered without a usable reply. This can start
/// the Clock app, which takes seconds, so it must stay off the UI thread.
fn clock_state() -> Result<Option<ClockFocus>> {
    let connection = AppServiceConnection::new()?;
    connection.SetAppServiceName(&HSTRING::from(CLOCK_SERVICE))?;
    connection.SetPackageFamilyName(&HSTRING::from(CLOCK_PACKAGE))?;
    if connection.OpenAsync()?.join()? != AppServiceConnectionStatus::Success {
        return Err(windows::core::Error::empty());
    }

    let message = ValueSet::new()?;
    let command = PropertyValue::CreateString(h!("GetFocusSessionState"))?;
    message.Insert(h!("Command"), &command)?;
    let reply = connection.SendMessageAsync(&message)?.join()?.Message()?;
    let json = reply
        .Lookup(h!("FocusSessionJson"))?
        .cast::<IPropertyValue>()?
        .GetString()?;
    Ok(focus::parse_clock_state(&json.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reg_key_and_stop_event_lifecycle_is_clean() {
        // SAFETY: Creating an unnamed auto-reset event for testing has no preconditions.
        let event = unsafe { CreateEventW(None, false, false, None) }.unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let raw = event.0 as isize;
        let worker = std::thread::spawn(move || {
            // SAFETY: `event` stays open until after `worker.join()`.
            unsafe {
                WaitForSingleObject(HANDLE(raw as _), INFINITE);
            }
            worker_stop.load(Ordering::Acquire)
        });
        stop.store(true, Ordering::Release);
        // SAFETY: `event` is still valid.
        unsafe {
            let _ = SetEvent(event);
        }
        assert!(worker.join().unwrap());
        // SAFETY: Worker has exited; `event` is closed once.
        unsafe {
            let _ = CloseHandle(event);
        }
    }
}
