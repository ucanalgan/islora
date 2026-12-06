//! Guarded suppression of Windows 11 notification toast banners without touching
//! Do Not Disturb or Registry settings.
//!
//! Design and safety invariants:
//! - Never installs any hook or spawns a worker thread when disabled.
//! - Uses out-of-context WinEvent hooks and a worker running `ShowWindow(SW_HIDE)`
//!   to verify the visibility transition. Older builds emit `EVENT_OBJECT_SHOW`.
//!   On build 26300, Windows uncloaks a persistent window, resizes it to banner
//!   size, then cloaks it when the toast ends. Restore the hidden window on cloak
//!   so Windows can reuse it for the next toast.
//! - Matches only `ShellExperienceHost.exe` `Windows.UI.Core.CoreWindow` toast
//!   banners positioned in the bottom-right notification corner (never full-height
//!   Action Center / Quick Settings panels).
//! - Notifies the `NotificationSource` immediately on match so unpackaged polling
//!   refreshes in ~100-200 ms instead of waiting 5 seconds.
//! - Checks reader freshness every 50 ms on the hook thread and automatically
//!   disables itself (fail-open) after repeated hide failures.
//! - Only hides banners while the notification reader is healthy, and restores
//!   hidden banners when suppression stops.
//! - Drop and suppression close restore the window on normal shutdown. If Islora
//!   dies (panic=abort or kill) while a toast is hidden on build 26300, only that
//!   toast is lost. ShellExperienceHost calls `ShowWindow` on the shared window
//!   just before uncloaking the next toast, so later toasts show normally.

use std::cell::RefCell;
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, E_FAIL, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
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
    DispatchMessageW, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW,
    EVENT_OBJECT_UNCLOAKED, GetClassNameW, GetMessageW, GetWindowRect, GetWindowThreadProcessId,
    IsWindow, IsWindowVisible, KillTimer, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    SW_HIDE, SW_SHOWNOACTIVATE, SetTimer, ShowWindow, ShowWindowAsync, TranslateMessage,
    WINEVENT_OUTOFCONTEXT, WM_QUIT, WM_TIMER,
};
use windows::core::{Error, PWSTR, Result};

use crate::sources::notifications::ReaderHealth;

const MAX_HIDE_FAILURES: u8 = 3;
const HEALTH_CHECK_MS: u32 = 50;
const SHUTDOWN_WAIT: Duration = Duration::from_millis(200);
const MAX_HIDDEN_TOASTS: usize = 32;
const RESTORE_EXEMPTION: Duration = Duration::from_secs(10);

// A restore can outlive the hook that requested it when the setting is toggled.
static RESTORED_TOASTS: Mutex<RestoreExemptions> = Mutex::new(RestoreExemptions(Vec::new()));

thread_local! {
    // Out-of-context events are delivered on the thread that installed the hook.
    static TOAST_HOOK: RefCell<Option<ToastHook>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ToastWindow {
    hwnd: isize,
    thread_id: u32,
    process_id: u32,
}

impl ToastWindow {
    fn from_hwnd(hwnd: HWND) -> Option<Self> {
        let mut process_id = 0;
        let thread_id = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process_id)) };
        (thread_id != 0).then_some(Self {
            hwnd: hwnd.0 as isize,
            thread_id,
            process_id,
        })
    }

    fn hwnd(self) -> HWND {
        HWND(self.hwnd as _)
    }

    fn is_current(self) -> bool {
        (unsafe { IsWindow(Some(self.hwnd())).as_bool() })
            && Self::from_hwnd(self.hwnd()) == Some(self)
    }

    fn is_hidden(self) -> bool {
        self.is_current() && !unsafe { IsWindowVisible(self.hwnd()).as_bool() }
    }
}

#[derive(Default)]
struct HiddenToasts {
    closed: bool,
    pending: Option<ToastWindow>,
    hidden_by_us: Vec<ToastWindow>,
}

impl HiddenToasts {
    fn begin(&mut self, window: ToastWindow) -> bool {
        if self.closed || self.pending.is_some() {
            return false;
        }
        self.pending = Some(window);
        true
    }

    fn complete(
        &mut self,
        was_visible: bool,
        mut is_hidden: impl FnMut(ToastWindow) -> bool,
        show: impl FnMut(ToastWindow),
    ) -> bool {
        let Some(window) = self.pending.take() else {
            return false;
        };
        let hidden = is_hidden(window);
        if was_visible && hidden {
            if !self.hidden_by_us.contains(&window) {
                self.hidden_by_us.push(window);
            }
            if self.closed {
                self.close(is_hidden, show);
            }
        }
        hidden
    }

    fn restore_cloaked(
        &mut self,
        window: ToastWindow,
        cloaked: bool,
        show: impl FnOnce(ToastWindow) -> bool,
    ) -> bool {
        if !cloaked {
            return false;
        }
        let Some(index) = self.hidden_by_us.iter().position(|&entry| entry == window) else {
            return false;
        };
        if !show(window) {
            return false;
        }
        self.hidden_by_us.swap_remove(index);
        true
    }

    fn forget_shown(&mut self, hwnd: isize, visible_now: bool) {
        // An asynchronous restore can deliver SHOW after the next hide.
        if visible_now {
            self.hidden_by_us.retain(|window| window.hwnd != hwnd);
        }
    }

    fn close(
        &mut self,
        mut is_hidden: impl FnMut(ToastWindow) -> bool,
        mut show: impl FnMut(ToastWindow),
    ) {
        self.closed = true;
        for window in self.hidden_by_us.drain(..) {
            if is_hidden(window) {
                show(window);
            }
        }
    }
}

#[derive(Default)]
struct RestoreExemptions(Vec<(ToastWindow, Instant)>);

impl RestoreExemptions {
    fn remember(&mut self, window: ToastWindow, now: Instant) {
        self.0
            .retain(|&(entry, deadline)| entry != window && deadline > now);
        self.0.push((window, now + RESTORE_EXEMPTION));
    }

    fn is_exempt(&self, window: ToastWindow, now: Instant) -> bool {
        self.0
            .iter()
            .any(|&(entry, deadline)| entry == window && deadline > now)
    }

    fn consume_show(&mut self, window: ToastWindow, now: Instant) -> bool {
        self.0.retain(|&(_, deadline)| deadline > now);
        if let Some(index) = self.0.iter().position(|&(entry, _)| entry == window) {
            self.0.swap_remove(index);
            return true;
        }
        false
    }
}

fn restore_after_cloak(window: ToastWindow) -> bool {
    window.is_hidden() && unsafe { ShowWindowAsync(window.hwnd(), SW_SHOWNOACTIVATE).as_bool() }
}

fn restore_window(window: ToastWindow) {
    if is_cloaked(window.hwnd()) {
        restore_after_cloak(window);
        return;
    }
    if let Ok(mut restored) = RESTORED_TOASTS.lock() {
        restored.remember(window, Instant::now());
    }
    unsafe {
        let _ = ShowWindowAsync(window.hwnd(), SW_SHOWNOACTIVATE);
    }
}

struct Suppression {
    health: Arc<ReaderHealth>,
    reader_generation: u64,
    hidden: Mutex<HiddenToasts>,
    pending_drained: Condvar,
}

impl Suppression {
    fn check_gate(&self, hidden: &mut HiddenToasts, exempt: bool) -> bool {
        let reader_healthy = self.health.fresh_generation() == Some(self.reader_generation);
        if !hidden.closed && !reader_healthy {
            hidden.close(ToastWindow::is_hidden, restore_window);
        }
        should_hide(reader_healthy, !hidden.closed, exempt)
    }

    fn is_open(&self) -> bool {
        self.hidden
            .lock()
            .is_ok_and(|mut hidden| self.check_gate(&mut hidden, false))
    }

    fn close(&self) {
        if let Ok(mut hidden) = self.hidden.lock() {
            hidden.close(ToastWindow::is_hidden, restore_window);
        }
    }

    fn wait_for_pending(&self) {
        if let Ok(hidden) = self.hidden.lock() {
            drop(
                self.pending_drained
                    .wait_timeout_while(hidden, SHUTDOWN_WAIT, |hidden| hidden.pending.is_some()),
            );
        }
    }
}

struct ToastHook {
    suppression: Arc<Suppression>,
    requests: mpsc::SyncSender<ToastWindow>,
}

pub struct NativeToast {
    suppression: Arc<Suppression>,
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl NativeToast {
    /// Watches for toast banners while the reader has a fresh list. Matching
    /// banners trigger a reader refresh ahead of the normal poll interval.
    pub fn start_guarded(
        health: Arc<ReaderHealth>,
        reader_generation: u64,
        on_toast: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        let suppression = Arc::new(Suppression {
            health,
            reader_generation,
            hidden: Mutex::new(HiddenToasts::default()),
            pending_drained: Condvar::new(),
        });
        let worker = Arc::clone(&suppression);
        let (ready, result) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("native-toast".into())
            .spawn(move || {
                let thread_id = unsafe { GetCurrentThreadId() };
                let mut message = MSG::default();
                // Initialize the queue before a caller can post WM_QUIT.
                unsafe {
                    let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
                }
                let timer = unsafe { SetTimer(None, 0, HEALTH_CHECK_MS, None) };
                if timer == 0 {
                    let _ = ready.send(Err(Error::from_thread()));
                    return;
                }
                let hooks = match install_hooks() {
                    Ok(hooks) => hooks,
                    Err(error) => {
                        unsafe {
                            let _ = KillTimer(None, timer);
                        }
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let (requests, inbox) = mpsc::sync_channel(MAX_HIDDEN_TOASTS);
                let hide_worker = Arc::clone(&worker);
                // A synchronous hide can wait on ShellExperienceHost. Keep it
                // off the hook's watchdog loop so it can finish during teardown.
                let started = std::thread::Builder::new()
                    .name("native-toast-hide".into())
                    .spawn(move || run_hides(hide_worker, inbox, on_toast));
                match started {
                    Ok(_hide_thread) => {
                        TOAST_HOOK.with(|slot| {
                            slot.replace(Some(ToastHook {
                                suppression: Arc::clone(&worker),
                                requests,
                            }));
                        });
                        if ready.send(Ok(thread_id)).is_ok() {
                            while worker.is_open()
                                && unsafe { GetMessageW(&mut message, None, 0, 0).0 } > 0
                            {
                                if message.message != WM_TIMER || message.wParam.0 != timer {
                                    unsafe {
                                        let _ = TranslateMessage(&message);
                                        DispatchMessageW(&message);
                                    }
                                }
                            }
                        }
                    }
                    Err(error) => {
                        let _ = ready.send(Err(Error::new(
                            E_FAIL,
                            format!("native toast hide worker failed: {error}"),
                        )));
                    }
                }
                worker.close();
                TOAST_HOOK.with(|slot| {
                    slot.replace(None);
                });
                unsafe {
                    let _ = KillTimer(None, timer);
                }
                unhook_all(hooks);
                // The hide worker retains the shared state if ShowWindow outlasts this wait.
                worker.wait_for_pending();
            })
            .map_err(|error| Error::new(E_FAIL, format!("native toast worker failed: {error}")))?;

        match result.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                suppression,
                thread_id,
                thread: Some(thread),
            }),
            outcome => {
                let _ = thread.join();
                Err(outcome
                    .ok()
                    .and_then(Result::err)
                    .unwrap_or_else(|| Error::new(E_FAIL, "native toast worker stopped early")))
            }
        }
    }

    pub fn reader_generation(&self) -> u64 {
        self.suppression.reader_generation
    }
}

impl Drop for NativeToast {
    fn drop(&mut self) {
        self.suppression.close();
        // SAFETY: The hook thread initialized its queue before returning its ID.
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn install_hooks() -> Result<Vec<HWINEVENTHOOK>> {
    let ranges = [
        (EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW),
        (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
        (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
    ];
    let mut hooks = Vec::with_capacity(ranges.len());
    for (first, last) in ranges {
        // SAFETY: The callback runs on the installing worker's message loop.
        let hook = unsafe {
            SetWinEventHook(
                first,
                last,
                None,
                Some(on_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if hook.is_invalid() {
            let error = Error::from_thread();
            unhook_all(hooks);
            return Err(error);
        }
        hooks.push(hook);
    }
    Ok(hooks)
}

fn unhook_all(hooks: Vec<HWINEVENTHOOK>) {
    for hook in hooks {
        unsafe {
            let _ = UnhookWinEvent(hook);
        }
    }
}

fn should_hide(reader_healthy: bool, suppression_enabled: bool, exempt: bool) -> bool {
    reader_healthy && suppression_enabled && !exempt
}

fn reached_hide_failure_limit(failures: &mut u8, hidden: bool) -> bool {
    if hidden {
        *failures = 0;
    } else {
        *failures += 1;
    }
    *failures >= MAX_HIDE_FAILURES
}

fn run_hides(
    suppression: Arc<Suppression>,
    inbox: mpsc::Receiver<ToastWindow>,
    on_toast: impl Fn(),
) {
    let mut failures = 0;
    for window in inbox {
        if !suppression.is_open() {
            break;
        }
        let hwnd = window.hwnd();
        if !unsafe { is_toast_banner(hwnd) } {
            continue;
        }
        on_toast();
        let Ok(mut tracked) = suppression.hidden.lock() else {
            return;
        };
        tracked.hidden_by_us.retain(|window| window.is_hidden());
        if tracked.hidden_by_us.len() >= MAX_HIDDEN_TOASTS
            || !window.is_current()
            || !unsafe { IsWindowVisible(hwnd).as_bool() }
            || !suppression.check_gate(&mut tracked, false)
            || !tracked.begin(window)
        {
            continue;
        }
        drop(tracked);

        // ShowWindow completes on the target thread and reports prior visibility.
        let was_visible = unsafe { ShowWindow(hwnd, SW_HIDE).as_bool() };
        let Ok(mut tracked) = suppression.hidden.lock() else {
            return;
        };
        suppression.check_gate(&mut tracked, false);
        let is_hidden = tracked.complete(was_visible, ToastWindow::is_hidden, restore_window);
        // CLOAKED can arrive before the worker has recorded its hide.
        if was_visible && is_hidden {
            tracked.restore_cloaked(window, is_cloaked(hwnd), restore_after_cloak);
        }
        suppression.pending_drained.notify_all();
        drop(tracked);

        if !is_hidden && window.is_current() && reached_hide_failure_limit(&mut failures, false) {
            suppression.close();
            eprintln!(
                "native toast suppression disabled itself after {failures} consecutive failed hides (fail-open)"
            );
            break;
        }
        if was_visible && is_hidden {
            reached_hide_failure_limit(&mut failures, true);
        }
    }
}

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object_id: i32,
    child_id: i32,
    _thread: u32,
    _time: u32,
) {
    if object_id != 0 || child_id != 0 {
        return;
    }
    if event == EVENT_OBJECT_LOCATIONCHANGE && !is_core_window(hwnd) {
        return;
    }
    TOAST_HOOK.with(|slot| {
        let Ok(slot) = slot.try_borrow() else {
            return;
        };
        let Some(hook) = slot.as_ref() else {
            return;
        };
        let Ok(mut hidden) = hook.suppression.hidden.lock() else {
            return;
        };
        if event == EVENT_OBJECT_SHOW {
            hidden.forget_shown(hwnd.0 as isize, unsafe { IsWindowVisible(hwnd).as_bool() });
        }
        let Some(window) = ToastWindow::from_hwnd(hwnd) else {
            return;
        };
        if event == EVENT_OBJECT_CLOAKED {
            hidden.restore_cloaked(window, true, restore_after_cloak);
            return;
        }
        let exempt = RESTORED_TOASTS.lock().is_ok_and(|mut restored| {
            let now = Instant::now();
            if event == EVENT_OBJECT_SHOW {
                restored.consume_show(window, now)
            } else {
                restored.is_exempt(window, now)
            }
        });
        let can_hide = hook.suppression.check_gate(&mut hidden, exempt);
        drop(hidden);
        if can_hide && unsafe { IsWindowVisible(hwnd).as_bool() && is_toast_banner(hwnd) } {
            let _ = hook.requests.try_send(window);
        }
    });
}

fn is_core_window(hwnd: HWND) -> bool {
    let mut class = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    class[..len]
        .iter()
        .copied()
        .eq("Windows.UI.Core.CoreWindow".bytes().map(u16::from))
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let result = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    result.is_err() || cloaked != 0
}

unsafe fn is_toast_banner(hwnd: HWND) -> bool {
    if !is_core_window(hwnd) || is_cloaked(hwnd) {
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

    fn window(hwnd: isize) -> ToastWindow {
        ToastWindow {
            hwnd,
            thread_id: 1,
            process_id: 1,
        }
    }

    #[test]
    fn toast_fail_open_hide_decision_requires_health_suppression_and_no_exemption() {
        assert!(!should_hide(false, true, false), "unhealthy reader");
        assert!(
            should_hide(true, true, false),
            "healthy reader with suppression"
        );
        assert!(!should_hide(true, false, false), "suppression off");
        assert!(!should_hide(true, true, true), "restored window exemption");
    }

    #[test]
    fn toast_fail_open_new_show_invalidates_previous_hide() {
        let mut hidden = HiddenToasts::default();
        let shown_again = window(1);
        let still_hidden = window(2);
        for window in [shown_again, still_hidden] {
            assert!(hidden.begin(window));
            hidden.complete(true, |_| true, |_| panic!("gate is open"));
        }

        hidden.forget_shown(shown_again.hwnd, true);
        let mut restored = Vec::new();
        hidden.close(|_| true, |window| restored.push(window));
        assert_eq!(restored, [still_hidden]);
    }

    #[test]
    fn toast_fail_open_stale_show_keeps_newer_hide_record() {
        let mut hidden = HiddenToasts::default();
        let toast = window(1);
        assert!(hidden.begin(toast));
        hidden.complete(true, |_| true, |_| panic!("gate is open"));
        assert!(hidden.restore_cloaked(toast, true, |_| true));

        assert!(hidden.begin(toast));
        hidden.complete(true, |_| true, |_| panic!("gate is open"));
        hidden.forget_shown(toast.hwnd, false);

        let mut restored = Vec::new();
        hidden.close(|_| true, |window| restored.push(window));
        assert_eq!(restored, [toast]);
    }

    #[test]
    fn toast_fail_open_already_hidden_window_is_not_recorded() {
        let mut hidden = HiddenToasts::default();
        assert!(hidden.begin(window(1)));

        hidden.complete(false, |_| true, |_| panic!("Windows hid this window"));
        hidden.close(|_| true, |_| panic!("Windows hid this window"));
        assert!(hidden.pending.is_none());
        assert!(hidden.hidden_by_us.is_empty());
    }

    #[test]
    fn toast_fail_open_restores_only_verified_hides() {
        let mut hidden = HiddenToasts::default();
        for (hwnd, was_visible, is_hidden) in [
            (1, true, true),
            (2, false, true), // Already hidden by Windows.
            (3, true, false), // Hide did not take effect.
            (4, true, true),  // Later closed by Windows.
            (1, true, true),
        ] {
            assert!(hidden.begin(window(hwnd)));
            hidden.complete(was_visible, |_| is_hidden, |_| panic!("gate is open"));
        }

        let mut checked = Vec::new();
        let mut restored = Vec::new();
        hidden.close(
            |window| {
                checked.push(window);
                window.hwnd != 4
            },
            |window| restored.push(window),
        );
        assert_eq!(checked, [window(1), window(4)]);
        assert_eq!(restored, [window(1)]);
        assert!(hidden.hidden_by_us.is_empty());
    }

    #[test]
    fn toast_fail_open_close_waits_for_pending_hide_confirmation() {
        let mut hidden = HiddenToasts::default();
        let pending = window(1);
        assert!(hidden.begin(pending));

        hidden.close(
            |_| panic!("pending windows cannot be restored yet"),
            |_| panic!("the hide has not completed"),
        );
        assert_eq!(hidden.pending, Some(pending));
        assert!(!hidden.begin(window(2)));

        let mut restored = Vec::new();
        hidden.complete(true, |_| true, |window| restored.push(window));
        assert_eq!(restored, [pending]);
        assert!(hidden.pending.is_none());
        assert!(hidden.hidden_by_us.is_empty());
    }

    #[test]
    fn toast_fail_open_cloak_restores_window_hidden_by_us() {
        let mut hidden = HiddenToasts::default();
        let toast = window(1);
        assert!(hidden.begin(toast));
        hidden.complete(true, |_| true, |_| panic!("gate is open"));

        assert!(!hidden.restore_cloaked(window(2), true, |_| panic!("window is untracked")));
        assert!(hidden.restore_cloaked(toast, true, |_| true));
        assert!(!hidden.restore_cloaked(toast, true, |_| panic!("window was restored")));
        assert!(hidden.hidden_by_us.is_empty());
    }

    #[test]
    fn toast_fail_open_hide_completing_after_cloak_is_restored() {
        let mut hidden = HiddenToasts::default();
        let toast = window(1);
        assert!(hidden.begin(toast));
        assert!(!hidden.restore_cloaked(toast, true, |_| panic!("hide is pending")));

        assert!(hidden.complete(true, |_| true, |_| panic!("gate is open")));
        assert!(!hidden.restore_cloaked(toast, false, |_| panic!("window is uncloaked")));
        assert!(hidden.restore_cloaked(toast, true, |_| true));
        assert!(hidden.hidden_by_us.is_empty());
    }

    #[test]
    fn toast_fail_open_failed_cloak_restore_keeps_record() {
        let mut hidden = HiddenToasts::default();
        let toast = window(1);
        assert!(hidden.begin(toast));
        hidden.complete(true, |_| true, |_| panic!("gate is open"));

        hidden.restore_cloaked(toast, true, |_| false);

        let mut restored = Vec::new();
        hidden.close(|_| true, |window| restored.push(window));
        assert_eq!(restored, [toast]);
    }

    #[test]
    fn toast_fail_open_restored_window_skips_its_next_show() {
        let mut restored = RestoreExemptions::default();
        let now = Instant::now();
        let other = window(2);
        let window = window(1);
        restored.remember(window, now);

        assert!(!restored.consume_show(other, now));
        assert!(restored.consume_show(window, now));
        assert!(!restored.consume_show(window, now));

        restored.remember(window, now);
        assert!(!restored.consume_show(window, now + RESTORE_EXEMPTION));
    }

    #[test]
    fn toast_restore_exemption_peek_does_not_consume() {
        let mut restored = RestoreExemptions::default();
        let now = Instant::now();
        let toast = window(1);
        restored.remember(toast, now);

        assert!(!restored.is_exempt(window(2), now));
        assert!(!restored.is_exempt(toast, now + RESTORE_EXEMPTION));
        assert!(restored.is_exempt(toast, now));
        assert!(restored.is_exempt(toast, now));
        assert!(restored.consume_show(toast, now));
        assert!(!restored.is_exempt(toast, now));
    }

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
        let mut failures = 0;

        assert!(!reached_hide_failure_limit(&mut failures, false));
        assert!(!reached_hide_failure_limit(&mut failures, false));
        assert!(!reached_hide_failure_limit(&mut failures, true));
        assert!(!reached_hide_failure_limit(&mut failures, false));
        assert!(!reached_hide_failure_limit(&mut failures, false));
        assert!(reached_hide_failure_limit(&mut failures, false));
    }
}
