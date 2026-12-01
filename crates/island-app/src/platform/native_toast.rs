//! Guarded suppression of Windows 11 notification toast banners without touching
//! Do Not Disturb or Registry settings.
//!
//! Design and safety invariants:
//! - Never installs any hook or spawns a worker thread when disabled.
//! - Uses an out-of-context `SetWinEventHook(EVENT_OBJECT_SHOW)` and
//!   `ShowWindowAsync(SW_HIDE)` — no DLL injection, no DND, no Registry edits.
//! - Matches only `ShellExperienceHost.exe` `Windows.UI.Core.CoreWindow` toast
//!   banners positioned in the bottom-right notification corner (never full-height
//!   Action Center / Quick Settings panels).
//! - Notifies the `NotificationSource` immediately on match so unpackaged polling
//!   refreshes in ~100-200 ms instead of waiting 5 seconds.
//! - Performs a 50 ms post-hide check and automatically disables itself (fail-open)
//!   after repeated hide failures.
//! - On exit or crash, Windows destroys the out-of-context hook automatically so
//!   native Windows toasts immediately resume.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{CloseHandle, E_FAIL, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_SHOW, GetClassNameW, GetMessageW, GetWindowRect,
    GetWindowThreadProcessId, IsWindow, IsWindowVisible, KillTimer, MSG, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, SHOW_WINDOW_CMD, SetTimer, ShowWindowAsync, TranslateMessage,
    WINEVENT_OUTOFCONTEXT, WM_QUIT, WM_TIMER,
};
use windows::core::{Error, PWSTR, Result};

const MAX_HIDE_FAILURES: u8 = 3;
const POST_HIDE_VERIFY_MS: u32 = 50;

static ENABLED: AtomicBool = AtomicBool::new(false);
static SELF_DISABLED: AtomicBool = AtomicBool::new(false);
static HIDE_FAILURES: AtomicU8 = AtomicU8::new(0);
static WORKER_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static PENDING_VERIFY_HWND: AtomicIsize = AtomicIsize::new(0);
static PENDING_VERIFY_TIMER: AtomicIsize = AtomicIsize::new(0);
static ON_TOAST: Mutex<Option<Box<dyn Fn() + Send + Sync>>> = Mutex::new(None);

pub struct NativeToast {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl NativeToast {
    /// Starts the guarded toast banner watcher. `on_toast` is invoked whenever a
    /// Windows toast banner is intercepted so `NotificationSource` can refresh
    /// immediately instead of waiting for the 5-second poll interval.
    pub fn start_guarded(on_toast: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        if let Ok(mut slot) = ON_TOAST.lock() {
            *slot = Some(Box::new(on_toast));
        }
        ENABLED.store(true, Ordering::Relaxed);
        SELF_DISABLED.store(false, Ordering::Relaxed);
        HIDE_FAILURES.store(0, Ordering::Relaxed);

        let (ready, result) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("native-toast".into())
            .spawn(move || {
                // SAFETY: `GetCurrentThreadId` and `PeekMessageW` initialize this
                // thread's message queue before posting `WM_QUIT` on shutdown.
                let thread_id = unsafe { GetCurrentThreadId() };
                WORKER_THREAD_ID.store(thread_id, Ordering::Relaxed);
                let mut message = MSG::default();
                unsafe {
                    let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
                }
                // SAFETY: Out-of-context WinEvent hook only observes `EVENT_OBJECT_SHOW`
                // and calls `on_event` on this worker thread's message loop.
                let hook = unsafe {
                    SetWinEventHook(
                        EVENT_OBJECT_SHOW,
                        EVENT_OBJECT_SHOW,
                        None,
                        Some(on_event),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT,
                    )
                };
                if hook.is_invalid() {
                    WORKER_THREAD_ID.store(0, Ordering::Relaxed);
                    let _ = ready.send(Err(Error::from_thread()));
                    return;
                }
                let _ = ready.send(Ok(thread_id));
                unsafe {
                    loop {
                        let status = GetMessageW(&mut message, None, 0, 0).0;
                        if status <= 0 {
                            break;
                        }
                        if message.message == WM_TIMER {
                            let timer_id = PENDING_VERIFY_TIMER.swap(0, Ordering::Relaxed);
                            if timer_id != 0 {
                                let _ = KillTimer(None, timer_id as usize);
                            }
                            let raw_hwnd = PENDING_VERIFY_HWND.swap(0, Ordering::Relaxed);
                            if raw_hwnd != 0 {
                                let hwnd = HWND(raw_hwnd as _);
                                let hidden = !IsWindow(Some(hwnd)).as_bool()
                                    || !IsWindowVisible(hwnd).as_bool();
                                record_hide_outcome(hidden);
                            }
                            continue;
                        }
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                    let timer_id = PENDING_VERIFY_TIMER.swap(0, Ordering::Relaxed);
                    if timer_id != 0 {
                        let _ = KillTimer(None, timer_id as usize);
                    }
                    PENDING_VERIFY_HWND.store(0, Ordering::Relaxed);
                    WORKER_THREAD_ID.store(0, Ordering::Relaxed);
                    let _ = UnhookWinEvent(hook);
                }
            })
            .map_err(|error| Error::new(E_FAIL, format!("native toast worker failed: {error}")))?;

        match result.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                ENABLED.store(false, Ordering::Relaxed);
                Err(error)
            }
            Err(_) => {
                let _ = thread.join();
                ENABLED.store(false, Ordering::Relaxed);
                Err(Error::new(E_FAIL, "native toast worker stopped early"))
            }
        }
    }
}

impl Drop for NativeToast {
    fn drop(&mut self) {
        ENABLED.store(false, Ordering::Relaxed);
        if let Ok(mut slot) = ON_TOAST.lock() {
            *slot = None;
        }
        // SAFETY: `self.thread_id` belongs to the worker thread created in `start_guarded`.
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn record_hide_outcome(hidden: bool) {
    if hidden {
        HIDE_FAILURES.store(0, Ordering::Relaxed);
        return;
    }
    let failures = HIDE_FAILURES.fetch_add(1, Ordering::Relaxed) + 1;
    if failures >= MAX_HIDE_FAILURES {
        ENABLED.store(false, Ordering::Relaxed);
        SELF_DISABLED.store(true, Ordering::Relaxed);
        eprintln!(
            "native toast suppression disabled itself after {failures} consecutive failed hides (fail-open)"
        );
    }
}

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object_id: i32,
    child_id: i32,
    _thread: u32,
    _time: u32,
) {
    if object_id != 0 || child_id != 0 || !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    if unsafe { !is_toast_banner(hwnd) } {
        return;
    }
    if let Ok(slot) = ON_TOAST.lock()
        && let Some(callback) = slot.as_ref()
    {
        callback();
    }
    unsafe {
        let _ = ShowWindowAsync(hwnd, SHOW_WINDOW_CMD(0)); // SW_HIDE
        schedule_post_hide_verify(hwnd);
    }
}

unsafe fn schedule_post_hide_verify(hwnd: HWND) {
    if WORKER_THREAD_ID.load(Ordering::Relaxed) == 0 {
        return;
    }
    let old = PENDING_VERIFY_TIMER.swap(0, Ordering::Relaxed);
    if old != 0 {
        unsafe {
            let _ = KillTimer(None, old as usize);
        }
    }
    PENDING_VERIFY_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
    let timer = unsafe { SetTimer(None, 0, POST_HIDE_VERIFY_MS, None) };
    if timer != 0 {
        PENDING_VERIFY_TIMER.store(timer as isize, Ordering::Relaxed);
    }
}

unsafe fn is_toast_banner(hwnd: HWND) -> bool {
    let mut class = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    if len == 0 || String::from_utf16_lossy(&class[..len]) != "Windows.UI.Core.CoreWindow" {
        return false;
    }
    let mut pid = 0u32;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 || unsafe { !is_shell_experience_host(pid) } {
        return false;
    }
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return false;
    }
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { !GetMonitorInfoW(monitor, &mut info).as_bool() } {
        return false;
    }
    let dpi = match unsafe { GetDpiForWindow(hwnd) } {
        0 => 96,
        dpi => dpi,
    };
    toast_banner_geometry(rect, info.rcWork, dpi)
}

unsafe fn is_shell_experience_host(pid: u32) -> bool {
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
    else {
        return false;
    };
    let mut buffer = [0u16; 260];
    let mut len = buffer.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        )
        .is_ok()
    };
    unsafe {
        let _ = CloseHandle(process);
    }
    if !ok || len == 0 {
        return false;
    }
    let path = String::from_utf16_lossy(&buffer[..len as usize]);
    path.rsplit('\\')
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case("ShellExperienceHost.exe"))
}

/// Toast banners sit near the bottom-right corner of the monitor work area with
/// compact banner dimensions; full-height Notification Center panels are excluded.
fn toast_banner_geometry(rect: RECT, work: RECT, dpi: u32) -> bool {
    let scale = f32::from(dpi as u16) / 96.0;
    if scale <= 0.0 {
        return false;
    }
    let width = (rect.right - rect.left) as f32 / scale;
    let height = (rect.bottom - rect.top) as f32 / scale;
    let right_gap = (work.right - rect.right) as f32 / scale;
    let bottom_gap = (work.bottom - rect.bottom) as f32 / scale;
    (280.0..=460.0).contains(&width)
        && (56.0..=360.0).contains(&height)
        && (-16.0..=48.0).contains(&right_gap)
        && (-16.0..=160.0).contains(&bottom_gap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_bottom_right_toast_and_rejects_full_height_action_center() {
        for dpi in [96, 120, 144, 192] {
            let scale = dpi as i32;
            let work = RECT {
                left: 0,
                top: 0,
                right: 1920 * scale / 96,
                bottom: 1032 * scale / 96,
            };
            let toast = RECT {
                left: work.right - (364 + 12) * scale / 96,
                top: work.bottom - (124 + 12) * scale / 96,
                right: work.right - 12 * scale / 96,
                bottom: work.bottom - 12 * scale / 96,
            };
            assert!(toast_banner_geometry(toast, work, dpi));

            // Full-height Notification Center must NOT be hidden.
            let action_center = RECT {
                left: work.right - 380 * scale / 96,
                top: work.top + 12 * scale / 96,
                right: work.right - 12 * scale / 96,
                bottom: work.bottom - 12 * scale / 96,
            };
            assert!(!toast_banner_geometry(action_center, work, dpi));

            // Top-left window must NOT be hidden.
            let top_left = RECT {
                left: 12 * scale / 96,
                top: 12 * scale / 96,
                right: 376 * scale / 96,
                bottom: 136 * scale / 96,
            };
            assert!(!toast_banner_geometry(top_left, work, dpi));
        }
    }

    #[test]
    fn repeated_hide_failures_self_disable_fail_open() {
        ENABLED.store(true, Ordering::Relaxed);
        SELF_DISABLED.store(false, Ordering::Relaxed);
        HIDE_FAILURES.store(0, Ordering::Relaxed);

        record_hide_outcome(false);
        record_hide_outcome(false);
        assert!(ENABLED.load(Ordering::Relaxed));
        record_hide_outcome(true);
        record_hide_outcome(false);
        record_hide_outcome(false);
        assert!(ENABLED.load(Ordering::Relaxed));
        record_hide_outcome(false);
        assert!(!ENABLED.load(Ordering::Relaxed));
        assert!(SELF_DISABLED.load(Ordering::Relaxed));

        SELF_DISABLED.store(false, Ordering::Relaxed);
        HIDE_FAILURES.store(0, Ordering::Relaxed);
    }
}
