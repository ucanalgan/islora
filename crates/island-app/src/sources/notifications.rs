//! Reads Windows app notifications after the user grants access.
//!
//! Limitation: real-time `NotificationChanged` delivery requires a Windows
//! package identity (MSIX). For an unpackaged `.exe`, a 5-second bounded poll
//! stays active while Windows notifications are enabled.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use island_core::notifications::Notice;
use windows::Foundation::{Size, TypedEventHandler};
use windows::Storage::Streams::DataReader;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{
    KnownNotificationBindings, NotificationBinding, NotificationKinds, UserNotification,
};
use windows::Win32::Foundation::{HWND, LPARAM, NTSTATUS, S_OK, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::Shell::{
    QUNS_PRESENTATION_MODE, QUNS_QUIET_TIME, SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{Result, s};
use windows_collections::IVectorView;
use windows_future::{AsyncOperationCompletedHandler, AsyncStatus};

pub const MSG_NOTIFICATIONS: u32 = WM_APP + 25;
const CHECK_EVERY: Duration = Duration::from_secs(5);
const READER_FRESH_FOR: Duration = CHECK_EVERY.saturating_mul(3);
const MAX_LOGO_BYTES: u64 = 256 * 1024;
const MAX_CACHED_NOTICES: usize = 128;
/// Windows 11 WNF state name for Quiet Hours / Do Not Disturb active profile.
const WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED: u64 = 0x0d83_063e_a3bf_1c75;

enum Signal {
    Refresh,
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Ok,
    AccessUnspecified,
    AccessDenied,
    ReadFailed,
    WorkerFailed,
}

#[derive(Default)]
enum ReaderStatus {
    #[default]
    Unavailable,
    Allowed {
        last_read: Instant,
    },
    Stopped,
}

#[derive(Default)]
struct ReaderState {
    status: ReaderStatus,
    generation: u64,
}

impl ReaderState {
    fn fresh_generation(&self, now: Instant) -> Option<u64> {
        match self.status {
            ReaderStatus::Allowed { last_read }
                if now.saturating_duration_since(last_read) < READER_FRESH_FOR =>
            {
                Some(self.generation)
            }
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct ReaderHealth(Mutex<ReaderState>);

impl ReaderHealth {
    pub fn fresh_generation(&self) -> Option<u64> {
        let state = self.0.lock().ok()?;
        state.fresh_generation(Instant::now())
    }

    fn report(&self, health: Health, observed_at: Instant) -> Option<u64> {
        let mut state = self.0.lock().ok()?;
        if matches!(state.status, ReaderStatus::Stopped) {
            return None;
        }
        let now = Instant::now();
        // A recovery must not extend a prior suppression period across a gap in coverage.
        if matches!(state.status, ReaderStatus::Allowed { .. })
            && (health != Health::Ok || state.fresh_generation(now).is_none())
        {
            state.generation += 1;
        }
        state.status = if health == Health::Ok {
            ReaderStatus::Allowed {
                last_read: observed_at,
            }
        } else {
            ReaderStatus::Unavailable
        };
        Some(state.generation)
    }

    fn stop(&self) -> bool {
        let Ok(mut state) = self.0.lock() else {
            return false;
        };
        !matches!(
            std::mem::replace(&mut state.status, ReaderStatus::Stopped),
            ReaderStatus::Stopped
        )
    }
}

struct WorkerHealth<'a> {
    window: isize,
    publish: &'a Sender<Update>,
    gate: &'a ReaderHealth,
    last_reported: Option<(Health, u64)>,
}

impl WorkerHealth<'_> {
    fn report(&mut self, health: Health, observed_at: Instant) {
        if let Some(generation) = self.gate.report(health, observed_at)
            && self.last_reported != Some((health, generation))
        {
            self.last_reported = Some((health, generation));
            publish_update(self.window, self.publish, Update::Health(health));
        }
    }
}

impl Drop for WorkerHealth<'_> {
    fn drop(&mut self) {
        if self.gate.stop() {
            publish_update(
                self.window,
                self.publish,
                Update::Health(Health::WorkerFailed),
            );
        }
    }
}

pub enum Update {
    Seed(Vec<u32>),
    Added(Notice),
    Removed(u32),
    Health(Health),
    Dnd(bool),
}

pub struct NotificationSource {
    signals: Sender<Signal>,
    updates: Receiver<Update>,
    reader_health: Arc<ReaderHealth>,
}

impl NotificationSource {
    pub fn start(hwnd: HWND) -> std::io::Result<Self> {
        let (signals, inbox) = mpsc::channel();
        let (publish, updates) = mpsc::channel();
        let worker_signals = signals.clone();
        let reader_health = Arc::new(ReaderHealth::default());
        let worker_gate = Arc::clone(&reader_health);
        let window = hwnd.0 as isize;
        std::thread::Builder::new()
            .name("notifications".into())
            .spawn(move || {
                let mut health = WorkerHealth {
                    window,
                    publish: &publish,
                    gate: &worker_gate,
                    last_reported: None,
                };
                let result = run(inbox, worker_signals, &mut health);
                drop(health);
                if let Err(error) = result {
                    eprintln!("notification source stopped: {error}");
                }
            })?;
        Ok(Self {
            signals,
            updates,
            reader_health,
        })
    }

    pub fn updates(&self) -> impl Iterator<Item = Update> + '_ {
        self.updates.try_iter()
    }

    pub fn reader_health(&self) -> &Arc<ReaderHealth> {
        &self.reader_health
    }

    /// Returns a thread-safe trigger that wakes the notification worker
    /// immediately (used by `native_toast` when a Windows toast appears).
    pub fn refresh_trigger(&self) -> impl Fn() + Send + Sync + 'static {
        let signals = self.signals.clone();
        move || {
            let _ = signals.send(Signal::Refresh);
        }
    }

    /// Invoke from the window thread so Windows can display its consent prompt.
    pub fn request_access(&self) -> Result<()> {
        let listener = UserNotificationListener::Current()?;
        let signals = self.signals.clone();
        listener
            .RequestAccessAsync()?
            .SetCompleted(&AsyncOperationCompletedHandler::new(move |op, status| {
                if status == AsyncStatus::Completed
                    && op.as_ref().is_some_and(|op| {
                        op.GetResults().ok() == Some(UserNotificationListenerAccessStatus::Allowed)
                    })
                {
                    let _ = signals.send(Signal::Refresh);
                }
                Ok(())
            }))
    }
}

impl Drop for NotificationSource {
    fn drop(&mut self) {
        self.reader_health.stop();
        let _ = self.signals.send(Signal::Stop);
    }
}

fn run(
    inbox: Receiver<Signal>,
    signals: Sender<Signal>,
    health: &mut WorkerHealth<'_>,
) -> Result<()> {
    let window = health.window;
    let publish = health.publish;
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let listener = UserNotificationListener::Current()?;
    let token = listener
        .NotificationChanged(&TypedEventHandler::new(move |_, _| {
            let _ = signals.send(Signal::Refresh);
            Ok(())
        }))
        .ok();
    let mut known = HashMap::<u32, Notice>::new();
    let mut seeded = false;
    let mut last_dnd: Option<bool> = None;
    loop {
        let dnd = is_windows_dnd();
        if last_dnd != Some(dnd) {
            last_dnd = Some(dnd);
            publish_update(window, publish, Update::Dnd(dnd));
        }
        let mut status = listener.GetAccessStatus()?;
        let read = if status == UserNotificationListenerAccessStatus::Allowed {
            let list = listener
                .GetNotificationsAsync(NotificationKinds::Toast)?
                .join();
            let read_at = Instant::now();
            // A revoked listener can return an empty list without a read error.
            status = listener.GetAccessStatus()?;
            list.ok().map(|list| (list, read_at))
        } else {
            None
        };
        let read = validate_notification_read(status, read).and_then(|(list, read_at)| {
            let size = list.Size().map_err(|_| Health::ReadFailed)?;
            let poll_health = list_health(size);
            if poll_health != Health::Ok {
                health.report(poll_health, read_at);
            }
            read_notices(&list, size, &known)
                .map(|current| (current, read_at, poll_health))
                .map_err(|_| Health::ReadFailed)
        });
        match read {
            Ok((current, read_at, poll_health)) => {
                if !seeded {
                    publish_update(
                        window,
                        publish,
                        Update::Seed(current.keys().copied().collect()),
                    );
                    seeded = true;
                } else {
                    for notice in added_in_order(&current, &known) {
                        publish_update(window, publish, Update::Added(notice));
                    }
                    for id in known.keys() {
                        if !current.contains_key(id) {
                            publish_update(window, publish, Update::Removed(*id));
                        }
                    }
                }
                known = current;
                if poll_health == Health::Ok {
                    health.report(poll_health, read_at);
                }
            }
            Err(failure) => {
                health.report(failure, Instant::now());
                if matches!(failure, Health::AccessDenied | Health::AccessUnspecified) {
                    known.clear();
                    seeded = false;
                }
            }
        }
        match inbox.recv_timeout(CHECK_EVERY) {
            Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Signal::Refresh) | Err(RecvTimeoutError::Timeout) => {}
        }
    }
    if let Some(token) = token {
        let _ = listener.RemoveNotificationChanged(token);
    }
    Ok(())
}

fn added_in_order(current: &HashMap<u32, Notice>, known: &HashMap<u32, Notice>) -> Vec<Notice> {
    let mut added: Vec<_> = current
        .iter()
        .filter(|(id, _)| !known.contains_key(id))
        .map(|(_, notice)| notice.clone())
        .collect();
    // Toast IDs increase, and the queue uses the last added notice for each group.
    added.sort_unstable_by_key(|notice| notice.id);
    added
}

fn validate_notification_read<T>(
    access: UserNotificationListenerAccessStatus,
    list: Option<T>,
) -> std::result::Result<T, Health> {
    match access {
        UserNotificationListenerAccessStatus::Allowed => list.ok_or(Health::ReadFailed),
        UserNotificationListenerAccessStatus::Denied => Err(Health::AccessDenied),
        _ => Err(Health::AccessUnspecified),
    }
}

/// Hybrid Windows Do Not Disturb check:
/// 1. Read-only WNF query for Windows 11 manual DND / Focus Assist profile.
/// 2. Official `SHQueryUserNotificationState` for presentation/quiet states.
///
/// Fails open (`false`) if either API is unavailable.
fn is_windows_dnd() -> bool {
    if query_wnf_dnd().unwrap_or(false) {
        return true;
    }
    unsafe {
        SHQueryUserNotificationState()
            .map(|state| matches!(state, QUNS_PRESENTATION_MODE | QUNS_QUIET_TIME))
            .unwrap_or(false)
    }
}

fn query_wnf_dnd() -> Option<bool> {
    type NtQueryWnfStateDataFn = unsafe extern "system" fn(
        *const u64,
        *const std::ffi::c_void,
        *const std::ffi::c_void,
        *mut u32,
        *mut std::ffi::c_void,
        *mut u32,
    ) -> NTSTATUS;
    unsafe {
        let ntdll = GetModuleHandleA(s!("ntdll.dll")).ok()?;
        let proc = GetProcAddress(ntdll, s!("NtQueryWnfStateData"))?;
        let query: NtQueryWnfStateDataFn = std::mem::transmute(proc);
        let mut stamp: u32 = 0;
        let mut profile: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let status = query(
            &WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED,
            std::ptr::null(),
            std::ptr::null(),
            &mut stamp,
            (&raw mut profile).cast(),
            &mut size,
        );
        (status.0 >= 0 && size >= std::mem::size_of::<u32>() as u32).then_some(profile > 0)
    }
}

fn publish_update(window: isize, sender: &Sender<Update>, update: Update) {
    if sender.send(update).is_ok() {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(window as _)),
                MSG_NOTIFICATIONS,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

fn list_health(size: u32) -> Health {
    if size as usize > MAX_CACHED_NOTICES {
        Health::ReadFailed
    } else {
        Health::Ok
    }
}

fn read_notices(
    list: &IVectorView<UserNotification>,
    size: u32,
    known: &HashMap<u32, Notice>,
) -> Result<HashMap<u32, Notice>> {
    let mut current = HashMap::new();
    for index in 0..size {
        if current.len() >= MAX_CACHED_NOTICES {
            break;
        }
        let item = list.GetAt(index)?;
        let id = item.Id()?;
        let notice = match known.get(&id) {
            Some(notice) => notice.clone(),
            None => read_notice(&item, id)?,
        };
        current.insert(id, notice);
    }
    Ok(current)
}

fn read_notice(item: &UserNotification, id: u32) -> Result<Notice> {
    let app_info = item.AppInfo()?;
    let display = app_info.DisplayInfo().ok();
    let visual = item.Notification()?.Visual()?;
    let mut texts = match visual.GetBinding(&KnownNotificationBindings::ToastGeneric()?) {
        Ok(binding) => binding_texts(&binding)?,
        // WinRT returns null for a missing binding. windows-rs projects null as Err(S_OK).
        Err(error) if error.code() == S_OK => Vec::new(),
        Err(error) => return Err(error),
    };
    if texts.is_empty() {
        let bindings = visual.Bindings()?;
        for index in 0..bindings.Size()? {
            texts = binding_texts(&bindings.GetAt(index)?)?;
            if !texts.is_empty() {
                break;
            }
        }
    }
    let app = display
        .as_ref()
        .and_then(|display| display.DisplayName().ok())
        .map_or_else(|| "Windows".to_owned(), |name| name.to_string());
    Ok(Notice {
        id,
        app_id: app_info
            .AppUserModelId()
            .or_else(|_| app_info.Id())?
            .to_string(),
        app,
        title: texts.first().cloned().unwrap_or_default(),
        body: if texts.len() > 1 {
            texts[1..].join(" · ")
        } else {
            "Yeni bildirim".into()
        },
        logo: display.as_ref().and_then(read_logo),
    })
}

fn binding_texts(binding: &NotificationBinding) -> Result<Vec<String>> {
    let elements = binding.GetTextElements()?;
    let mut texts = Vec::new();
    for index in 0..elements.Size()? {
        let text = elements.GetAt(index)?.Text()?.to_string();
        if !text.trim().is_empty() {
            texts.push(text);
        }
    }
    Ok(texts)
}

fn read_logo(display: &windows::ApplicationModel::AppDisplayInfo) -> Option<Arc<[u8]>> {
    let logo = display
        .GetLogo(Size {
            Width: 48.0,
            Height: 48.0,
        })
        .ok()?;
    let stream = logo.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > MAX_LOGO_BYTES {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    reader.LoadAsync(size as u32).ok()?.join().ok()?;
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_notices_are_published_in_ascending_id_order() {
        let current: HashMap<_, _> = [9, 3, 7, 5]
            .into_iter()
            .map(|id| {
                (
                    id,
                    Notice {
                        id,
                        app_id: "chat".into(),
                        app: "Chat".into(),
                        title: String::new(),
                        body: String::new(),
                        logo: None,
                    },
                )
            })
            .collect();
        let known = HashMap::from([(5, current[&5].clone())]);

        let published_ids: Vec<_> = added_in_order(&current, &known)
            .into_iter()
            .map(|notice| notice.id)
            .collect();

        assert_eq!(published_ids, [3, 7, 9]);
    }

    #[test]
    fn toast_fail_open_truncated_list_does_not_open_the_gate() {
        let gate = ReaderHealth::default();
        let now = Instant::now();
        let limit = MAX_CACHED_NOTICES as u32;

        gate.report(list_health(limit + 1), now);
        assert!(gate.fresh_generation().is_none());

        gate.report(list_health(limit), now);
        assert!(gate.fresh_generation().is_some());

        gate.report(list_health(limit + 1), now);
        assert!(gate.fresh_generation().is_none());
    }

    #[test]
    fn toast_fail_open_unreadable_item_fails_the_list_read() {
        let unreadable = IVectorView::<UserNotification>::from(vec![None]);
        let empty = IVectorView::<UserNotification>::from(Vec::new());
        let known = HashMap::new();

        assert!(read_notices(&unreadable, 1, &known).is_err());
        assert!(read_notices(&empty, 0, &known).unwrap().is_empty());
    }

    #[test]
    fn toast_fail_open_read_with_revoked_access_closes_the_gate() {
        for (access, failure) in [
            (
                UserNotificationListenerAccessStatus::Denied,
                Health::AccessDenied,
            ),
            (
                UserNotificationListenerAccessStatus::Unspecified,
                Health::AccessUnspecified,
            ),
        ] {
            let now = Instant::now();
            let reader = ReaderHealth::default();
            assert!(reader.report(Health::Ok, now).is_some());
            assert!(reader.fresh_generation().is_some());

            let read = validate_notification_read(access, Some(Vec::<u32>::new()));
            assert_eq!(read, Err(failure));
            assert!(reader.report(read.unwrap_err(), now).is_some());
            assert!(reader.fresh_generation().is_none());
        }
    }

    #[test]
    fn toast_fail_open_stale_reader_closes_the_gate() {
        let health = ReaderHealth::default();
        let now = Instant::now();
        let mut state = health.0.lock().unwrap();
        state.status = ReaderStatus::Allowed { last_read: now };
        assert_eq!(state.fresh_generation(now), Some(0));
        assert_eq!(
            state.fresh_generation(now + READER_FRESH_FOR - Duration::from_millis(1)),
            Some(0)
        );
        assert_eq!(state.fresh_generation(now + READER_FRESH_FOR), None);

        state.status = ReaderStatus::Allowed {
            last_read: now - READER_FRESH_FOR,
        };
        drop(state);
        assert_eq!(health.report(Health::Ok, Instant::now()), Some(1));
        assert_eq!(health.fresh_generation(), Some(1));
    }

    #[test]
    fn toast_fail_open_reader_health_requires_a_successful_list_read() {
        let health = ReaderHealth::default();
        assert!(health.fresh_generation().is_none());

        for failure in [
            Health::AccessUnspecified,
            Health::AccessDenied,
            Health::ReadFailed,
        ] {
            assert!(health.report(failure, Instant::now()).is_some());
            assert!(health.fresh_generation().is_none());
            assert!(health.report(Health::Ok, Instant::now()).is_some());
            assert!(health.fresh_generation().is_some());
            assert!(health.report(failure, Instant::now()).is_some());
            assert!(health.fresh_generation().is_none());
        }

        assert!(health.report(Health::Ok, Instant::now()).is_some());
        assert!(health.stop());
        assert!(health.fresh_generation().is_none());
        assert!(health.report(Health::Ok, Instant::now()).is_none());
        assert!(health.fresh_generation().is_none());
    }
}
