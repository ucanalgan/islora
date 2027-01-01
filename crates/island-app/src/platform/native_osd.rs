//! Guarded suppression of the Windows 11 shell volume/brightness flyout.
//!
//! Design and safety invariants:
//! - Never installs any hook or spawns a worker thread when disabled.
//! - Uses an out-of-context `SetWinEventHook(EVENT_OBJECT_SHOW)` and
//!   `ShowWindowAsync(SW_HIDE)` — no DLL injection or Explorer patching.
//! - Gated on an explicit Windows 11 build allowlist (`RtlGetVersion`).
//! - Performs a post-hide check and automatically disables itself (fail-open)
//!   if repeated hide attempts fail or if the host window does not match.
//! - On exit or crash, Windows destroys the out-of-context hook and the next
//!   hardware key shows the native OSD normally (fail-open).
//!
//! Known limitation:
//! Windows 11 hosts both volume and brightness inside a single
//! `XamlExplorerHostIslandWindow` shell host; per-event volume-versus-brightness
//! suppression is not possible without injecting into `explorer.exe`.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, NTSTATUS, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_SHOW, FindWindowExW, GetClassNameW, GetMessageW, GetShellWindow,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsWindow, IsWindowVisible, KillTimer,
    MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SHOW_WINDOW_CMD, SetTimer, ShowWindowAsync,
    TranslateMessage, WINEVENT_OUTOFCONTEXT, WM_QUIT, WM_TIMER,
};
use windows::core::{Error, HRESULT, Result, s, w};

/// Verified Windows 11 build range for `XamlExplorerHostIslandWindow` OSD matching
/// (22H2 22621, 23H2 22631, 24H2 26100, 25H2 26200, Insider up to 26500).
const MIN_SUPPORTED_BUILD: u32 = 22_621;
const MAX_SUPPORTED_BUILD: u32 = 26_500;
const MAX_HIDE_FAILURES: u8 = 3;
const POST_HIDE_VERIFY_MS: u32 = 50;

static ENABLED: AtomicBool = AtomicBool::new(false);
static SELF_DISABLED: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
static HIDE_FAILURES: AtomicU8 = AtomicU8::new(0);
static WORKER_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static PENDING_VERIFY_HWND: AtomicIsize = AtomicIsize::new(0);
static PENDING_VERIFY_TIMER: AtomicIsize = AtomicIsize::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsdSupport {
    Supported(u32),
    UnsupportedBuild(u32),
    UnknownBuild,
}

pub fn is_supported_build(build: u32) -> bool {
    (MIN_SUPPORTED_BUILD..=MAX_SUPPORTED_BUILD).contains(&build)
}

pub fn check_support() -> OsdSupport {
    match current_windows_build() {
        Some(build) if is_supported_build(build) => OsdSupport::Supported(build),
        Some(build) => OsdSupport::UnsupportedBuild(build),
        None => OsdSupport::UnknownBuild,
    }
}

pub fn is_self_disabled() -> bool {
    SELF_DISABLED.load(Ordering::Relaxed)
}

/// While the island cannot show a level itself, Windows' flyout has to stay.
pub fn set_paused(paused: bool) {
    PAUSED.store(paused, Ordering::Relaxed);
}

pub struct NativeOsd {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl NativeOsd {
    /// Starts the guarded OSD watcher only if the current Windows build is in
    /// the verified allowlist. Callers must NOT call this when suppression is
    /// disabled — keep `Option<NativeOsd>` as `None` instead.
    pub fn start_guarded() -> Result<Self> {
        match check_support() {
            OsdSupport::Supported(_) => {}
            OsdSupport::UnsupportedBuild(build) => {
                return Err(Error::new(
                    E_FAIL,
                    format!("native OSD suppression skipped on unverified Windows build {build}"),
                ));
            }
            OsdSupport::UnknownBuild => {
                return Err(Error::new(
                    E_FAIL,
                    "native OSD suppression skipped: Windows build unknown",
                ));
            }
        }
        SELF_DISABLED.store(false, Ordering::Relaxed);
        HIDE_FAILURES.store(0, Ordering::Relaxed);
        ENABLED.store(true, Ordering::Relaxed);
        let (ready, result) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("native-osd-watch".into())
            .spawn(move || unsafe {
                // Out-of-context events are dispatched on the registering thread.
                // A separate message loop prevents rendering or settings work on
                // the island's UI thread from delaying the shell-hide request.
                let thread_id = GetCurrentThreadId();
                let mut message = MSG::default();
                let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
                let hook = SetWinEventHook(
                    EVENT_OBJECT_SHOW,
                    EVENT_OBJECT_SHOW,
                    None,
                    Some(on_show),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );
                if hook.is_invalid() {
                    let _ = ready.send(Err(Error::from_thread().code().0));
                    return;
                }
                if ready.send(Ok(thread_id)).is_ok() {
                    WORKER_THREAD_ID.store(thread_id, Ordering::Relaxed);
                    loop {
                        let status = GetMessageW(&mut message, None, 0, 0).0;
                        if status < 0 {
                            eprintln!("native OSD message loop failed: {}", Error::from_thread());
                            break;
                        }
                        if status == 0 {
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
                }
                let timer_id = PENDING_VERIFY_TIMER.swap(0, Ordering::Relaxed);
                if timer_id != 0 {
                    let _ = KillTimer(None, timer_id as usize);
                }
                PENDING_VERIFY_HWND.store(0, Ordering::Relaxed);
                WORKER_THREAD_ID.store(0, Ordering::Relaxed);
                let _ = UnhookWinEvent(hook);
            })
            .map_err(|error| Error::new(E_FAIL, format!("native OSD worker failed: {error}")))?;
        match result.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                thread: Some(thread),
            }),
            Ok(Err(code)) => {
                ENABLED.store(false, Ordering::Relaxed);
                let _ = thread.join();
                Err(Error::from_hresult(HRESULT(code)))
            }
            Err(error) => {
                ENABLED.store(false, Ordering::Relaxed);
                let _ = thread.join();
                Err(Error::new(
                    E_FAIL,
                    format!("native OSD worker stopped: {error}"),
                ))
            }
        }
    }
}

impl Drop for NativeOsd {
    fn drop(&mut self) {
        ENABLED.store(false, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            if let Err(error) =
                unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) }
            {
                eprintln!("native OSD worker could not be stopped: {error}");
            } else if thread.join().is_err() {
                eprintln!("native OSD worker stopped unexpectedly");
            }
        }
    }
}

#[repr(C)]
struct RtlOsVersionInfoW {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform_id: u32,
    csd_version: [u16; 128],
}

fn current_windows_build() -> Option<u32> {
    type RtlGetVersionFn = unsafe extern "system" fn(*mut RtlOsVersionInfoW) -> NTSTATUS;
    unsafe {
        let ntdll = GetModuleHandleA(s!("ntdll.dll")).ok()?;
        let proc = GetProcAddress(ntdll, s!("RtlGetVersion"))?;
        let rtl_get_version: RtlGetVersionFn = std::mem::transmute(proc);
        let mut info = RtlOsVersionInfoW {
            size: std::mem::size_of::<RtlOsVersionInfoW>() as u32,
            major: 0,
            minor: 0,
            build: 0,
            platform_id: 0,
            csd_version: [0; 128],
        };
        let status = rtl_get_version(&mut info);
        (status.0 >= 0 && info.major >= 10).then_some(info.build)
    }
}

fn record_hide_outcome(succeeded: bool) {
    if succeeded {
        HIDE_FAILURES.store(0, Ordering::Relaxed);
        return;
    }
    let count = HIDE_FAILURES
        .fetch_add(1, Ordering::Relaxed)
        .saturating_add(1);
    if count >= MAX_HIDE_FAILURES && !SELF_DISABLED.swap(true, Ordering::Relaxed) {
        ENABLED.store(false, Ordering::Relaxed);
        let thread_id = WORKER_THREAD_ID.load(Ordering::Relaxed);
        if thread_id != 0 {
            let _ = unsafe { PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
        eprintln!("native OSD suppression self-disabled after repeated hide failures (fail-open)");
    }
}

unsafe extern "system" fn on_show(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if !ENABLED.load(Ordering::Relaxed)
        || PAUSED.load(Ordering::Relaxed)
        || SELF_DISABLED.load(Ordering::Relaxed)
        || hwnd.0.is_null()
        || object != 0
        || child != 0
    {
        return;
    }
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return;
        }
        let mut shell_pid = 0;
        GetWindowThreadProcessId(GetShellWindow(), Some(&mut shell_pid));
        let mut owner_pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut owner_pid));
        if shell_pid == 0 || owner_pid != shell_pid {
            return;
        }

        let mut class = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut class) as usize;
        let xaml = &class[..len] == w!("XamlExplorerHostIslandWindow").as_wide();
        let legacy = &class[..len] == w!("NativeHWNDHost").as_wide();
        if !xaml && !legacy {
            return;
        }
        let mut title = [0u16; 2];
        if GetWindowTextW(hwnd, &mut title) != 0 {
            return;
        }
        let mut rect = Default::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }
        // Toasts and other shell flyouts share this host class and bridge.
        // The level indicator is a small flyout at the bottom centre on the
        // supported layout. An unknown placement is safer left alone.
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool()
            || !level_host_geometry(rect, info.rcMonitor, GetDpiForWindow(hwnd))
        {
            return;
        }
        // Other shell surfaces also use a XAML host. The level flyout has this
        // specific content bridge; on older builds it has a DirectUI child.
        let content = if xaml {
            FindWindowExW(
                Some(hwnd),
                None,
                w!("Windows.UI.Composition.DesktopWindowContentBridge"),
                w!("DesktopWindowXamlSource"),
            )
        } else {
            FindWindowExW(Some(hwnd), None, w!("DirectUIHWND"), w!(""))
        };
        if content.is_err() {
            return;
        }
        // Hiding the host is enough. Minimising its content and restoring the
        // host on exit can leave an empty, transparent rectangle on screen.
        let ok = ShowWindowAsync(hwnd, SHOW_WINDOW_CMD(0)).as_bool(); // SW_HIDE
        if !ok {
            record_hide_outcome(false);
        } else {
            PENDING_VERIFY_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
            let old = PENDING_VERIFY_TIMER.swap(0, Ordering::Relaxed);
            if old != 0 {
                let _ = KillTimer(None, old as usize);
            }
            let timer = SetTimer(None, 0, POST_HIDE_VERIFY_MS, None);
            if timer != 0 {
                PENDING_VERIFY_TIMER.store(timer as isize, Ordering::Relaxed);
            }
        }
    }
}

/// Match relative to the host's own monitor, in device-independent dimensions.
fn level_host_geometry(rect: RECT, monitor: RECT, dpi: u32) -> bool {
    let scale = f64::from(if dpi == 0 { 96 } else { dpi.clamp(96, 384) }) / 96.0;
    let width = f64::from(rect.right - rect.left) / scale;
    let height = f64::from(rect.bottom - rect.top) / scale;
    let center_delta = (i64::from(rect.left) + i64::from(rect.right)
        - i64::from(monitor.left)
        - i64::from(monitor.right))
    .abs() as f64
        / 2.0
        / scale;
    let bottom_gap = f64::from(monitor.bottom - rect.bottom) / scale;
    (100.0..=300.0).contains(&width)
        && (30.0..=120.0).contains(&height)
        && center_delta <= 150.0
        && (0.0..=180.0).contains(&bottom_gap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_allowlist_covers_verified_windows_11_releases_only() {
        assert!(!is_supported_build(19_045)); // Windows 10 22H2
        assert!(!is_supported_build(22_000)); // Windows 11 21H2
        assert!(is_supported_build(22_621)); // Windows 11 22H2
        assert!(is_supported_build(22_631)); // Windows 11 23H2
        assert!(is_supported_build(26_100)); // Windows 11 24H2
        assert!(is_supported_build(26_200)); // Windows 11 25H2
        assert!(is_supported_build(26_300)); // Windows 11 Insider
        assert!(!is_supported_build(30_000)); // Unknown future build
    }

    #[test]
    fn repeated_hide_failures_self_disable_fail_open() {
        ENABLED.store(true, Ordering::Relaxed);
        SELF_DISABLED.store(false, Ordering::Relaxed);
        HIDE_FAILURES.store(0, Ordering::Relaxed);

        record_hide_outcome(false);
        record_hide_outcome(false);
        assert!(ENABLED.load(Ordering::Relaxed));
        assert!(!SELF_DISABLED.load(Ordering::Relaxed));

        // A success resets the consecutive failure counter.
        record_hide_outcome(true);
        record_hide_outcome(false);
        record_hide_outcome(false);
        assert!(ENABLED.load(Ordering::Relaxed));

        // Three consecutive failures self-disable.
        record_hide_outcome(false);
        assert!(!ENABLED.load(Ordering::Relaxed));
        assert!(SELF_DISABLED.load(Ordering::Relaxed));

        // Restore static state for other tests.
        SELF_DISABLED.store(false, Ordering::Relaxed);
        HIDE_FAILURES.store(0, Ordering::Relaxed);
    }

    #[test]
    fn matches_scaled_level_hosts_on_each_monitor_without_accepting_other_windows() {
        for dpi in [96, 120, 144, 192] {
            let scale = dpi as i32;
            let monitor = RECT {
                left: 1920,
                top: 0,
                right: 3840,
                bottom: 1440,
            };
            let width = 234 * scale / 96;
            let height = 62 * scale / 96;
            let bottom = monitor.bottom - 48 * scale / 96;
            let left = (monitor.left + monitor.right - width) / 2;
            let host = RECT {
                left,
                top: bottom - height,
                right: left + width,
                bottom,
            };
            assert!(level_host_geometry(host, monitor, dpi));
            let off_center = RECT {
                left: monitor.left,
                right: monitor.left + width,
                ..host
            };
            assert!(!level_host_geometry(off_center, monitor, dpi));
        }
    }
}
