//! Reads Windows app notifications after the user grants access.
//!
//! Real-time `NotificationChanged` delivery requires package identity (MSIX).
//! With a subscription, the reader also polls every 5 seconds as a fallback.
//! Without one (the unpackaged `.exe`), it polls every 1 second while access is allowed.

use std::collections::{HashMap, HashSet};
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
use windows::Win32::Foundation::{HWND, LPARAM, NTSTATUS, WPARAM};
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
const POLL_WITHOUT_EVENTS: Duration = Duration::from_secs(1);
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
            let poll = list.and_then(|list| {
                let size = list.Size()?;
                if list_health(size) == Health::ReadFailed {
                    health.report(Health::ReadFailed, read_at);
                }
                Ok(read_notices(&list, size, &known, || {
                    health.report(Health::ReadFailed, read_at);
                }))
            });
            // A revoked listener can return an empty list without a read error.
            status = listener.GetAccessStatus()?;
            poll.ok().map(|poll| (poll, read_at))
        } else {
            None
        };
        match validate_notification_read(status, read) {
            Ok((poll, read_at)) => {
                let poll_health = poll.health();
                poll.apply(&mut known, &mut seeded, |update| {
                    publish_update(window, publish, update);
                });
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
        match inbox.recv_timeout(poll_interval(
            token.is_some(),
            status == UserNotificationListenerAccessStatus::Allowed,
        )) {
            Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Signal::Refresh) | Err(RecvTimeoutError::Timeout) => {}
        }
    }
    if let Some(token) = token {
        let _ = listener.RemoveNotificationChanged(token);
    }
    Ok(())
}

fn poll_interval(subscribed: bool, allowed: bool) -> Duration {
    if !subscribed && allowed {
        POLL_WITHOUT_EVENTS
    } else {
        CHECK_EVERY
    }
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
pub(crate) fn is_windows_dnd() -> bool {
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

struct NoticePoll {
    readable: HashMap<u32, Notice>,
    seen_ids: HashSet<u32>,
    all_ids_read: bool,
    complete: bool,
}

impl NoticePoll {
    fn health(&self) -> Health {
        if self.complete {
            Health::Ok
        } else {
            Health::ReadFailed
        }
    }

    fn apply(
        self,
        known: &mut HashMap<u32, Notice>,
        seeded: &mut bool,
        mut publish: impl FnMut(Update),
    ) {
        if *seeded {
            for notice in added_in_order(&self.readable, known) {
                publish(Update::Added(notice));
            }
            // An unreadable ID can account for a missing cached ID.
            if self.all_ids_read {
                known.retain(|id, _| {
                    let present = self.seen_ids.contains(id);
                    if !present {
                        publish(Update::Removed(*id));
                    }
                    present
                });
            }
        } else {
            publish(Update::Seed(self.readable.keys().copied().collect()));
            *seeded = true;
        }
        known.extend(self.readable);
        if !self.all_ids_read && known.len() > MAX_CACHED_NOTICES {
            let excess = known.len() - MAX_CACHED_NOTICES;
            let mut unseen_ids: Vec<_> = known
                .keys()
                .copied()
                .filter(|id| !self.seen_ids.contains(id))
                .collect();
            unseen_ids.sort_unstable();
            for id in unseen_ids.into_iter().take(excess) {
                known.remove(&id);
            }
        }
    }
}

fn collect_notices<T>(
    size: u32,
    mut read_item: impl FnMut(u32) -> Option<(u32, T)>,
    mut read_content: impl FnMut(u32, T) -> Option<Notice>,
    mut report_item_failure: impl FnMut(),
) -> NoticePoll {
    let mut poll = NoticePoll {
        readable: HashMap::new(),
        seen_ids: HashSet::new(),
        all_ids_read: true,
        complete: true,
    };
    for index in 0..size {
        match read_item(index) {
            Some((id, item)) => {
                poll.seen_ids.insert(id);
                if poll.readable.len() >= MAX_CACHED_NOTICES {
                    continue;
                }
                if let Some(notice) = read_content(id, item) {
                    poll.readable.insert(id, notice);
                    continue;
                }
            }
            None => poll.all_ids_read = false,
        }
        if poll.complete {
            poll.complete = false;
            report_item_failure();
        }
    }
    poll.complete &= list_health(size) == Health::Ok;
    poll
}

fn read_notices(
    list: &IVectorView<UserNotification>,
    size: u32,
    known: &HashMap<u32, Notice>,
    report_item_failure: impl FnMut(),
) -> NoticePoll {
    collect_notices(
        size,
        |index| {
            let item = list.GetAt(index).ok()?;
            Some((item.Id().ok()?, item))
        },
        |id, item| {
            known
                .get(&id)
                .cloned()
                .or_else(|| read_notice(&item, id).ok())
        },
        report_item_failure,
    )
}

fn read_notice(item: &UserNotification, id: u32) -> Result<Notice> {
    let app_info = item.AppInfo()?;
    let display = app_info.DisplayInfo().ok();
    let visual = item.Notification()?.Visual()?;
    let generic = KnownNotificationBindings::ToastGeneric()
        .ok()
        .and_then(|name| visual.GetBinding(&name).ok())
        .and_then(|binding| binding_texts(&binding));
    let (title, body) = notice_content(
        generic,
        || {
            let bindings = visual.Bindings().ok()?;
            (0..bindings.Size().ok()?)
                .filter_map(|index| binding_texts(&bindings.GetAt(index).ok()?))
                .find(|texts| !texts.is_empty())
        },
        crate::i18n::t("New notification", "Yeni bildirim"),
    );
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
        title,
        body,
        logo: display.as_ref().and_then(read_logo),
    })
}

fn notice_content(
    generic: Option<Vec<String>>,
    fallback: impl FnOnce() -> Option<Vec<String>>,
    default_body: &str,
) -> (String, String) {
    let texts = generic
        .filter(|texts| !texts.is_empty())
        .or_else(fallback)
        .unwrap_or_default();
    let title = texts.first().cloned().unwrap_or_default();
    let body = if texts.len() > 1 {
        texts[1..].join(" \u{b7} ")
    } else {
        default_body.into()
    };
    (title, body)
}

fn binding_texts(binding: &NotificationBinding) -> Option<Vec<String>> {
    let elements = binding.GetTextElements().ok()?;
    Some(
        (0..elements.Size().ok()?)
            .filter_map(|index| Some(elements.GetAt(index).ok()?.Text().ok()?.to_string()))
            .filter(|text| !text.trim().is_empty())
            .collect(),
    )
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
    fn poll_interval_is_one_second_only_when_unsubscribed_and_allowed() {
        assert_eq!(poll_interval(false, true), Duration::from_secs(1));
        assert_eq!(poll_interval(false, false), Duration::from_secs(5));
        assert_eq!(poll_interval(true, true), Duration::from_secs(5));
        assert_eq!(poll_interval(true, false), Duration::from_secs(5));
    }

    #[test]
    fn reader_freshness_outlasts_poll_intervals() {
        assert!(READER_FRESH_FOR > poll_interval(false, true));
        assert!(READER_FRESH_FOR > poll_interval(false, false));
        assert!(READER_FRESH_FOR > poll_interval(true, true));
        assert!(READER_FRESH_FOR > poll_interval(true, false));
    }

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

    fn chrome_notice(id: u32) -> Notice {
        Notice {
            id,
            app_id: "chrome".into(),
            app: "Google Chrome".into(),
            title: "WhatsApp".into(),
            body: "New message".into(),
            logo: None,
        }
    }

    #[test]
    fn partial_poll_publishes_readable_notices_and_closes_toast_gate() {
        let gate = ReaderHealth::default();
        let now = Instant::now();
        let mut known = HashMap::new();
        let mut seeded = false;
        let mut updates = Vec::new();

        let initial = collect_notices(
            1,
            |_| Some((1, ())),
            |id, ()| Some(chrome_notice(id)),
            || {
                panic!("the seed poll should be complete");
            },
        );
        initial.apply(&mut known, &mut seeded, |update| updates.push(update));
        assert!(matches!(updates.as_slice(), [Update::Seed(ids)] if ids == &[1]));
        gate.report(Health::Ok, now);
        assert!(gate.fresh_generation().is_some());
        updates.clear();

        let partial = collect_notices(
            3,
            |index| {
                if index == 2 {
                    assert!(gate.fresh_generation().is_none());
                }
                Some((index + 1, ()))
            },
            |id, ()| (id != 2).then(|| chrome_notice(id)),
            || {
                gate.report(Health::ReadFailed, now);
            },
        );
        assert_eq!(partial.health(), Health::ReadFailed);
        partial.apply(&mut known, &mut seeded, |update| updates.push(update));
        assert!(matches!(updates.as_slice(), [Update::Added(notice)] if notice.id == 3));
        assert_eq!(known.len(), 2);
        assert_eq!(known[&3].app, "Google Chrome");
        assert!(gate.fresh_generation().is_none());
        updates.clear();

        let complete = collect_notices(
            2,
            |index| Some(([1, 3][index as usize], ())),
            |id, ()| Some(chrome_notice(id)),
            || panic!("the recovery poll should be complete"),
        );
        assert_eq!(complete.health(), Health::Ok);
        complete.apply(&mut known, &mut seeded, |update| updates.push(update));
        gate.report(Health::Ok, now);
        assert!(updates.is_empty());
        assert!(gate.fresh_generation().is_some());
    }

    #[test]
    fn unreadable_id_skips_removals_until_all_ids_are_read() {
        let mut known = HashMap::from([(1, chrome_notice(1)), (2, chrome_notice(2))]);
        let mut seeded = true;
        let mut updates = Vec::new();

        let failures = std::cell::Cell::new(0);
        let unknown_id = collect_notices(
            2,
            |index| (index == 1).then_some((3, ())),
            |id, ()| {
                assert_eq!(failures.get(), 1);
                Some(chrome_notice(id))
            },
            || failures.set(failures.get() + 1),
        );
        assert_eq!(failures.get(), 1);
        unknown_id.apply(&mut known, &mut seeded, |update| updates.push(update));
        assert!(matches!(updates.as_slice(), [Update::Added(notice)] if notice.id == 3));
        assert_eq!(known.len(), 3);
        updates.clear();

        let known_ids = collect_notices(
            2,
            |index| Some(([1, 3][index as usize], ())),
            |id, ()| (id == 3).then(|| chrome_notice(id)),
            || {},
        );
        known_ids.apply(&mut known, &mut seeded, |update| updates.push(update));
        assert!(matches!(updates.as_slice(), [Update::Removed(2)]));
        assert!(known.contains_key(&1));
        assert!(!known.contains_key(&2));
    }

    #[test]
    fn unreadable_id_silently_evicts_lowest_unseen_ids_over_capacity() {
        let limit = MAX_CACHED_NOTICES as u32;
        let mut known: HashMap<_, _> = (1..=limit).map(|id| (id, chrome_notice(id))).collect();
        let mut seeded = true;
        let mut updates = Vec::new();

        let poll = collect_notices(
            4,
            |index| match index {
                0 => Some((1, ())),
                1 => None,
                2 => Some((limit + 1, ())),
                _ => Some((limit + 2, ())),
            },
            |id, ()| Some(chrome_notice(id)),
            || {},
        );
        poll.apply(&mut known, &mut seeded, |update| updates.push(update));

        assert!(matches!(
            updates.as_slice(),
            [Update::Added(first), Update::Added(second)]
                if first.id == limit + 1 && second.id == limit + 2
        ));
        assert_eq!(known.len(), MAX_CACHED_NOTICES);
        assert!(known.contains_key(&1));
        assert!(!known.contains_key(&2));
        assert!(!known.contains_key(&3));
        assert!(known.contains_key(&4));
        assert!(known.contains_key(&(limit + 1)));
        assert!(known.contains_key(&(limit + 2)));
    }

    #[test]
    fn ids_beyond_content_cap_still_drive_removals() {
        let limit = MAX_CACHED_NOTICES as u32;
        let past_cap = limit + 1;
        let absent = limit + 2;
        let mut known: HashMap<_, _> = (1..limit)
            .chain([past_cap, absent])
            .map(|id| (id, chrome_notice(id)))
            .collect();
        let mut seeded = true;
        let mut updates = Vec::new();
        let mut ids_read = 0;
        let mut content_reads = 0;

        let poll = collect_notices(
            past_cap,
            |index| {
                ids_read += 1;
                Some((index + 1, ()))
            },
            |id, ()| {
                content_reads += 1;
                Some(chrome_notice(id))
            },
            || panic!("readable items should not report an item error"),
        );
        assert_eq!(ids_read, past_cap);
        assert_eq!(content_reads, limit);
        assert_eq!(poll.health(), Health::ReadFailed);

        let known_count = known.len();
        poll.apply(&mut known, &mut seeded, |update| updates.push(update));
        assert!(matches!(
            updates.as_slice(),
            [Update::Added(notice), Update::Removed(id)] if notice.id == limit && *id == absent
        ));
        assert!(known.contains_key(&past_cap));
        assert!(!known.contains_key(&absent));
        assert_eq!(known.len(), known_count);
    }

    #[test]
    fn content_failure_leaves_room_for_readable_notice_at_end_of_list() {
        let limit = MAX_CACHED_NOTICES as u32;
        let last = limit + 1;
        let mut known: HashMap<_, _> = (2..last).map(|id| (id, chrome_notice(id))).collect();
        let mut seeded = true;
        let mut updates = Vec::new();

        let poll = collect_notices(
            last,
            |index| Some((index + 1, ())),
            |id, ()| (id != 1).then(|| chrome_notice(id)),
            || {},
        );
        assert_eq!(poll.health(), Health::ReadFailed);
        poll.apply(&mut known, &mut seeded, |update| updates.push(update));
        assert!(matches!(updates.as_slice(), [Update::Added(notice)] if notice.id == last));
        assert_eq!(known.len(), MAX_CACHED_NOTICES);
        assert!(known.contains_key(&last));
    }

    #[test]
    fn content_read_error_uses_fallback_text() {
        let default_body = "New notification";
        let (title, body) = notice_content(
            None,
            || Some(vec!["WhatsApp".into(), "New message".into()]),
            default_body,
        );
        assert_eq!(title, "WhatsApp");
        assert_eq!(body, "New message");

        let (title, body) = notice_content(None, || None, default_body);
        assert!(title.is_empty());
        assert_eq!(body, default_body);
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
