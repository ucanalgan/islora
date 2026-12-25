//! Small, private queue of Windows notifications waiting for the island.

use crate::i18n::t;
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use crate::{Activity, Icon, Kind, Millis};

pub const MAX_PENDING: usize = 12;
pub const MAX_KNOWN: usize = 256;
pub const STALE_MS: Millis = 60_000;

const NORMAL_MIN_MS: Millis = 4_000;
const NORMAL_MAX_MS: Millis = 6_000;
const GROUPED_MIN_MS: Millis = 6_000;
const GROUPED_MAX_MS: Millis = 8_000;
const HIGH_MIN_MS: Millis = 8_000;
const HIGH_MAX_MS: Millis = 12_000;
const SHORT_TEXT_CHARS: usize = 20;
const LONG_TEXT_CHARS: usize = 120;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum NotificationPriority {
    #[default]
    Normal,
    High,
}

/// Adaptive display duration:
/// - Normal single notice: 4–6 s by text length.
/// - Grouped normal notices from the same app: 6–8 s by text length.
/// - High priority notice: 8–12 s by text length (outranks grouping).
pub fn show_duration(priority: NotificationPriority, grouped: bool, text_len: usize) -> Millis {
    let (min_ms, max_ms) = match (priority, grouped) {
        (NotificationPriority::High, _) => (HIGH_MIN_MS, HIGH_MAX_MS),
        (NotificationPriority::Normal, true) => (GROUPED_MIN_MS, GROUPED_MAX_MS),
        (NotificationPriority::Normal, false) => (NORMAL_MIN_MS, NORMAL_MAX_MS),
    };
    if text_len <= SHORT_TEXT_CHARS {
        return min_ms;
    }
    if text_len >= LONG_TEXT_CHARS {
        return max_ms;
    }
    let span = (LONG_TEXT_CHARS - SHORT_TEXT_CHARS) as u64;
    let offset = (text_len - SHORT_TEXT_CHARS) as u64;
    min_ms + (max_ms - min_ms) * offset / span
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub id: u32,
    pub app_id: String,
    pub app: String,
    pub title: String,
    pub body: String,
    pub logo: Option<Arc<[u8]>>,
}

impl Notice {
    pub fn activity(&self, now: Millis) -> Activity {
        self.activity_with(now, NotificationPriority::Normal, 1)
    }

    pub fn activity_with(
        &self,
        now: Millis,
        priority: NotificationPriority,
        count: usize,
    ) -> Activity {
        self.activity_with_privacy(now, priority, count, false)
    }

    pub fn activity_with_privacy(
        &self,
        now: Millis,
        priority: NotificationPriority,
        count: usize,
        redacted: bool,
    ) -> Activity {
        let count = count.max(1);
        let grouped = count > 1;
        let (title, detail, preview, text_len) = if redacted {
            let title = if grouped {
                format!("{} ({count})", self.app)
            } else {
                self.app.clone()
            };
            (
                title,
                t("New notification", "Yeni bildirim").to_owned(),
                None,
                0,
            )
        } else {
            let title = match (grouped, self.title.is_empty()) {
                (false, true) => self.app.clone(),
                (false, false) => format!("{} · {}", self.app, self.title),
                (true, true) => format!("{} ({count})", self.app),
                (true, false) => format!("{} ({count}) · {}", self.app, self.title),
            };
            let text_len = self.title.chars().count() + self.body.chars().count();
            (title, self.body.clone(), self.logo.clone(), text_len)
        };
        let duration = show_duration(priority, grouped, text_len);
        Activity {
            title,
            detail,
            icon: Some(Icon::Message),
            preview,
            expires_at: Some(now.saturating_add(duration)),
            ..Activity::new(Kind::ExternalNotification)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedNotice {
    pub notice: Notice,
    pub priority: NotificationPriority,
    pub count: usize,
    pub redacted: bool,
}

impl QueuedNotice {
    pub fn activity(&self, now: Millis) -> Activity {
        self.notice
            .activity_with_privacy(now, self.priority, self.count, self.redacted)
    }
}

#[derive(Clone)]
struct PendingEntry {
    app_id: String,
    notices: Vec<Notice>,
    priority: NotificationPriority,
    age: Millis,
}

#[derive(Clone, Default)]
pub struct NotificationQueue {
    pending: VecDeque<PendingEntry>,
    known: HashSet<u32>,
    known_order: VecDeque<u32>,
    muted: HashSet<String>,
    high_priority: HashSet<String>,
    private_apps: HashSet<String>,
    focus: bool,
    dnd: bool,
    hide_during_dnd: bool,
    manual_privacy: bool,
    session_locked: bool,
    last_tick: Option<Millis>,
    was_suppressed: bool,
}

impl NotificationQueue {
    pub fn set_muted(&mut self, apps: impl IntoIterator<Item = String>) {
        self.muted = apps.into_iter().collect();
        self.pending
            .retain(|entry| !self.muted.contains(&entry.app_id));
    }

    pub fn set_high_priority(&mut self, apps: impl IntoIterator<Item = String>) {
        self.high_priority = apps
            .into_iter()
            .map(|app| normalize_app(&app))
            .filter(|app| !app.is_empty())
            .collect();
        for entry in &mut self.pending {
            entry.priority = classify_app(&self.high_priority, &entry.app_id);
        }
    }

    fn classify(&self, app_id: &str) -> NotificationPriority {
        classify_app(&self.high_priority, app_id)
    }

    pub fn set_focus(&mut self, focus: bool) {
        self.focus = focus;
        if focus {
            self.pending.clear();
        }
    }

    /// Returns whether Windows Do Not Disturb now suppresses notifications.
    pub fn set_dnd(&mut self, active: bool) -> bool {
        self.dnd = active;
        let suppressed = self.dnd_suppresses();
        if suppressed {
            self.pending.clear();
        }
        suppressed
    }

    /// Returns whether the new preference makes Windows Do Not Disturb suppress notifications.
    pub fn set_hide_during_dnd(&mut self, hide: bool) -> bool {
        self.hide_during_dnd = hide;
        self.set_dnd(self.dnd)
    }

    fn dnd_suppresses(&self) -> bool {
        self.dnd && self.hide_during_dnd
    }

    pub fn set_private_apps(&mut self, apps: impl IntoIterator<Item = String>) {
        self.private_apps = apps
            .into_iter()
            .map(|app| normalize_app(&app))
            .filter(|app| !app.is_empty())
            .collect();
    }

    pub fn set_privacy_mode(&mut self, active: bool) {
        self.manual_privacy = active;
    }

    pub fn privacy_mode(&self) -> bool {
        self.manual_privacy
    }

    /// The island stays hidden while the session is locked, so what arrives
    /// meanwhile waits and shows in full once it is unlocked. The lock only
    /// redacts a notice shown while locked, which the hiding should prevent.
    pub fn set_session_locked(&mut self, locked: bool) {
        self.session_locked = locked;
    }

    pub fn is_private(&self, app_id: &str) -> bool {
        self.manual_privacy
            || self.session_locked
            || self.private_apps.contains(&normalize_app(app_id))
    }

    fn remember_id(&mut self, id: u32) -> bool {
        if !self.known.insert(id) {
            return false;
        }
        self.known_order.push_back(id);
        while self.known_order.len() > MAX_KNOWN {
            if let Some(oldest) = self.known_order.pop_front() {
                self.known.remove(&oldest);
            }
        }
        true
    }

    /// Old items populate `known` at startup, without replaying the entire
    /// Windows notification center as new alerts.
    pub fn seed(&mut self, ids: impl IntoIterator<Item = u32>) {
        for id in ids {
            self.remember_id(id);
        }
    }

    /// Advances visible-only age for queued notifications and drops stale ones.
    /// Time spent while the island is suppressed does not count toward staleness.
    pub fn advance(&mut self, now: Millis, suppressed: bool) {
        if let Some(prev) = self.last_tick
            && !self.was_suppressed
        {
            let dt = now.saturating_sub(prev);
            for entry in &mut self.pending {
                entry.age = entry.age.saturating_add(dt);
            }
        }
        self.last_tick = Some(now);
        self.was_suppressed = suppressed;
        self.pending.retain(|entry| entry.age < STALE_MS);
    }

    pub fn add_at(&mut self, notice: Notice, now: Millis, suppressed: bool) {
        self.advance(now, suppressed);
        if !self.remember_id(notice.id)
            || self.focus
            || self.dnd_suppresses()
            || self.muted.contains(&notice.app_id)
        {
            return;
        }
        let priority = self.classify(&notice.app_id);
        if let Some(existing) = self
            .pending
            .iter_mut()
            .find(|entry| entry.app_id == notice.app_id)
        {
            existing.notices.push(notice);
            existing.priority = existing.priority.max(priority);
            existing.age = 0;
            return;
        }
        if self.pending.len() >= MAX_PENDING {
            let oldest_normal = self
                .pending
                .iter()
                .position(|entry| entry.priority == NotificationPriority::Normal);
            match (priority, oldest_normal) {
                (_, Some(index)) => {
                    self.pending.remove(index);
                }
                (NotificationPriority::High, None) => {
                    self.pending.pop_front();
                }
                (NotificationPriority::Normal, None) => return,
            }
        }
        let app_id = notice.app_id.clone();
        self.pending.push_back(PendingEntry {
            app_id,
            notices: vec![notice],
            priority,
            age: 0,
        });
    }

    pub fn remove(&mut self, id: u32) {
        if self.known.remove(&id) {
            self.known_order.retain(|seen| *seen != id);
        }
        self.pending.retain_mut(|entry| {
            entry.notices.retain(|notice| notice.id != id);
            !entry.notices.is_empty()
        });
    }

    pub fn clear(&mut self) {
        self.pending.clear();
        self.known.clear();
        self.known_order.clear();
    }

    pub fn pop_at(&mut self, now: Millis, suppressed: bool) -> Option<QueuedNotice> {
        self.advance(now, suppressed);
        let index = self
            .pending
            .iter()
            .position(|entry| entry.priority == NotificationPriority::High)
            .unwrap_or(0);
        let mut entry = self.pending.remove(index)?;
        let count = entry.notices.len().max(1);
        let notice = entry.notices.pop()?;
        let redacted = self.is_private(&entry.app_id);
        Some(QueuedNotice {
            count,
            notice,
            priority: entry.priority,
            redacted,
        })
    }
}

fn classify_app(high_priority: &HashSet<String>, app_id: &str) -> NotificationPriority {
    if high_priority.contains(&normalize_app(app_id)) {
        NotificationPriority::High
    } else {
        NotificationPriority::Normal
    }
}

fn normalize_app(app_id: &str) -> String {
    app_id.trim().to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(id: u32, app: &str) -> Notice {
        Notice {
            id,
            app_id: app.into(),
            app: app.into(),
            title: "title".into(),
            body: "body".into(),
            logo: None,
        }
    }

    #[test]
    fn old_notifications_are_not_replayed_and_new_ones_are_ordered() {
        let mut queue = NotificationQueue::default();
        queue.seed([1]);
        queue.add_at(notice(1, "chat"), 0, false);
        queue.add_at(notice(2, "chat"), 0, false);
        queue.add_at(notice(3, "mail"), 0, false);
        queue.add_at(notice(2, "chat"), 0, false);
        assert_eq!(queue.pop_at(0, false).unwrap().notice.id, 2);
        assert_eq!(queue.pop_at(0, false).unwrap().notice.id, 3);
        assert!(queue.pop_at(0, false).is_none());
    }

    #[test]
    fn focus_and_mute_clear_pending_without_replaying_it_later() {
        let mut queue = NotificationQueue::default();
        queue.add_at(notice(1, "chat"), 0, false);
        queue.set_focus(true);
        queue.add_at(notice(2, "mail"), 100, false);
        queue.set_focus(false);
        queue.add_at(notice(2, "mail"), 200, false);
        queue.set_muted(["chat".into()]);
        queue.add_at(notice(3, "chat"), 300, false);
        queue.add_at(notice(4, "mail"), 400, false);
        assert_eq!(queue.pop_at(400, false).unwrap().notice.id, 4);
        assert!(queue.pop_at(400, false).is_none());
    }

    #[test]
    fn removal_forgets_a_pending_notification() {
        let mut queue = NotificationQueue::default();
        queue.add_at(notice(5, "chat"), 0, false);
        queue.remove(5);
        assert!(queue.pop_at(0, false).is_none());
        queue.add_at(notice(5, "chat"), 100, false);
        assert_eq!(queue.pop_at(100, false).unwrap().notice.id, 5);
    }

    #[test]
    fn adaptive_durations_scale_within_each_band() {
        assert_eq!(show_duration(NotificationPriority::Normal, false, 0), 4_000);
        assert_eq!(
            show_duration(NotificationPriority::Normal, false, 20),
            4_000
        );
        assert_eq!(
            show_duration(NotificationPriority::Normal, false, 70),
            5_000
        );
        assert_eq!(
            show_duration(NotificationPriority::Normal, false, 120),
            6_000
        );
        assert_eq!(
            show_duration(NotificationPriority::Normal, false, 300),
            6_000
        );

        assert_eq!(show_duration(NotificationPriority::Normal, true, 10), 6_000);
        assert_eq!(show_duration(NotificationPriority::Normal, true, 70), 7_000);
        assert_eq!(
            show_duration(NotificationPriority::Normal, true, 120),
            8_000
        );

        assert_eq!(show_duration(NotificationPriority::High, false, 10), 8_000);
        assert_eq!(show_duration(NotificationPriority::High, true, 70), 10_000);
        assert_eq!(show_duration(NotificationPriority::High, true, 200), 12_000);
    }

    #[test]
    fn same_app_notices_group_with_latest_content_and_total_count() {
        let mut queue = NotificationQueue::default();
        let mut first = notice(1, "chat");
        first.title = "Alice".into();
        first.body = "First".into();
        let mut second = notice(2, "chat");
        second.title = "Bob".into();
        second.body = "Latest".into();
        queue.add_at(first, 0, false);
        queue.add_at(second, 1_000, false);

        let popped = queue.pop_at(1_500, false).unwrap();
        assert_eq!(popped.notice.id, 2);
        assert_eq!(popped.count, 2);
        let activity = popped.activity(1_500);
        assert_eq!(activity.title, "chat (2) · Bob");
        assert_eq!(activity.detail, "Latest");
        assert_eq!(activity.expires_at, Some(1_500 + 6_000));
        assert!(queue.pop_at(1_500, false).is_none());
    }

    #[test]
    fn same_poll_notices_group_with_last_added_and_total_count() {
        let mut queue = NotificationQueue::default();
        for id in [1, 2, 3] {
            queue.add_at(notice(id, "chat"), 0, false);
        }

        let popped = queue.pop_at(0, false).unwrap();
        assert_eq!(popped.notice.id, 3);
        assert_eq!(popped.count, 3);
    }

    #[test]
    fn removing_latest_notice_in_group_falls_back_to_previous_notice() {
        let mut queue = NotificationQueue::default();
        let mut first = notice(1, "chat");
        first.title = "Alice".into();
        first.body = "First".into();
        let mut second = notice(2, "chat");
        second.title = "Bob".into();
        second.body = "Second".into();
        queue.add_at(first, 0, false);
        queue.add_at(second, 100, false);
        queue.remove(2);

        let popped = queue.pop_at(200, false).unwrap();
        assert_eq!(popped.notice.id, 1);
        assert_eq!(popped.notice.title, "Alice");
        assert_eq!(popped.count, 1);
    }

    #[test]
    fn staleness_expires_after_sixty_visible_seconds_but_ignores_hidden_time() {
        let mut queue = NotificationQueue::default();
        queue.add_at(notice(1, "chat"), 0, false);
        queue.advance(20_000, true);
        // Five minutes hidden do not age the queued notice.
        queue.advance(320_000, false);
        queue.advance(359_999, false);
        assert_eq!(queue.pop_at(359_999, false).unwrap().notice.id, 1);

        queue.add_at(notice(2, "mail"), 360_000, false);
        queue.advance(420_000, false);
        assert!(queue.pop_at(420_000, false).is_none());
    }

    #[test]
    fn high_priority_apps_are_empty_by_default_and_matched_case_insensitively() {
        let mut queue = NotificationQueue::default();
        queue.add_at(notice(1, "AlarmApp"), 0, false);
        assert_eq!(
            queue.pop_at(0, false).unwrap().priority,
            NotificationPriority::Normal
        );

        queue.set_high_priority(["  alarmapp ".into()]);
        queue.add_at(notice(2, "chat"), 0, false);
        queue.add_at(notice(3, "AlarmApp"), 100, false);
        let first = queue.pop_at(100, false).unwrap();
        assert_eq!(first.notice.id, 3);
        assert_eq!(first.priority, NotificationPriority::High);
        assert_eq!(first.activity(100).expires_at, Some(100 + 8_000));
        assert_eq!(queue.pop_at(100, false).unwrap().notice.id, 2);
    }

    #[test]
    fn overflow_evicts_oldest_normal_before_high_and_oldest_high_when_all_high() {
        let mut queue = NotificationQueue::default();
        queue.set_high_priority((1..=13).map(|i| format!("high-{i}")));

        queue.add_at(notice(1, "high-1"), 0, false);
        for i in 2..=MAX_PENDING as u32 {
            queue.add_at(notice(i, &format!("normal-{i}")), 0, false);
        }
        // Incoming normal evicts the oldest normal (id 2), keeping high-1.
        queue.add_at(notice(100, "normal-100"), 0, false);
        let first = queue.pop_at(0, false).unwrap();
        assert_eq!(first.notice.id, 1);
        let next = queue.pop_at(0, false).unwrap();
        assert_eq!(next.notice.id, 3);

        // Fill exclusively with High priority notices.
        queue.clear();
        for i in 1..=MAX_PENDING as u32 {
            queue.add_at(notice(i, &format!("high-{i}")), 1_000, false);
        }
        // A normal notice cannot evict a high-priority notice.
        queue.add_at(notice(200, "normal-200"), 1_000, false);
        // A new high-priority notice evicts the oldest high-priority notice (id 1).
        queue.add_at(notice(13, "high-13"), 1_000, false);

        let mut popped = Vec::new();
        while let Some(item) = queue.pop_at(1_000, false) {
            popped.push(item.notice.id);
        }
        assert_eq!(popped.len(), MAX_PENDING);
        assert!(!popped.contains(&1));
        assert!(!popped.contains(&200));
        assert!(popped.contains(&2));
        assert!(popped.contains(&13));
    }

    #[test]
    fn dnd_with_hiding_disabled_keeps_pending_and_accepts_new_notices() {
        let mut queue = NotificationQueue::default();
        queue.add_at(notice(1, "chat"), 0, false);
        assert!(!queue.set_dnd(true));
        queue.add_at(notice(2, "mail"), 100, false);
        assert_eq!(queue.pop_at(100, false).unwrap().notice.id, 1);
        assert_eq!(queue.pop_at(100, false).unwrap().notice.id, 2);
    }

    #[test]
    fn dnd_starts_suppressing_immediately_when_hiding_is_enabled() {
        let mut queue = NotificationQueue::default();
        queue.set_dnd(true);
        queue.add_at(notice(1, "chat"), 0, false);

        assert!(queue.set_hide_during_dnd(true));
        assert!(queue.pop_at(0, false).is_none());
        queue.add_at(notice(2, "mail"), 100, false);
        assert!(queue.pop_at(100, false).is_none());
    }

    #[test]
    fn dnd_stops_suppressing_immediately_when_hiding_is_disabled() {
        let mut queue = NotificationQueue::default();
        queue.set_hide_during_dnd(true);
        queue.set_dnd(true);
        queue.add_at(notice(1, "chat"), 0, false);

        assert!(!queue.set_hide_during_dnd(false));
        queue.add_at(notice(1, "chat"), 100, false);
        queue.add_at(notice(2, "mail"), 100, false);
        assert_eq!(queue.pop_at(100, false).unwrap().notice.id, 2);
        assert!(queue.pop_at(100, false).is_none());
    }

    #[test]
    fn dnd_suppresses_and_clears_pending_without_replaying() {
        let mut queue = NotificationQueue::default();
        queue.set_hide_during_dnd(true);
        queue.add_at(notice(1, "chat"), 0, false);
        assert!(queue.set_dnd(true));
        queue.add_at(notice(2, "mail"), 100, false);
        assert!(!queue.set_dnd(false));
        queue.add_at(notice(2, "mail"), 200, false);
        queue.add_at(notice(3, "mail"), 300, false);
        assert_eq!(queue.pop_at(300, false).unwrap().notice.id, 3);
        assert!(queue.pop_at(300, false).is_none());
    }

    #[test]
    fn known_id_cache_is_bounded() {
        let mut queue = NotificationQueue::default();
        queue.seed(0..(MAX_KNOWN as u32 + 20));
        assert_eq!(queue.known.len(), MAX_KNOWN);
        // Oldest ID (0) was evicted; newest ID is still remembered.
        queue.add_at(notice(MAX_KNOWN as u32 + 19, "chat"), 0, false);
        assert!(queue.pop_at(0, false).is_none());
        queue.add_at(notice(0, "chat"), 0, false);
        assert_eq!(queue.pop_at(0, false).unwrap().notice.id, 0);
    }

    #[test]
    fn privacy_mode_lock_and_per_app_privacy_redact_content() {
        let mut queue = NotificationQueue::default();
        let mut secret = notice(1, "BankApp");
        secret.title = "OTP 123456".into();
        secret.body = "Do not share".into();
        secret.logo = Some(Arc::from([1u8, 2, 3]));

        queue.set_private_apps(["bankapp".into()]);
        queue.add_at(secret.clone(), 0, false);
        let popped = queue.pop_at(0, false).unwrap();
        assert!(popped.redacted);
        let activity = popped.activity(0);
        assert_eq!(activity.title, "BankApp");
        assert_eq!(activity.detail, "Yeni bildirim");
        assert!(activity.preview.is_none());

        queue.set_privacy_mode(true);
        queue.add_at(notice(2, "chat"), 100, false);
        assert!(queue.pop_at(100, false).unwrap().redacted);

        queue.set_privacy_mode(false);
        queue.set_session_locked(true);
        queue.add_at(notice(3, "chat"), 200, false);
        assert!(queue.pop_at(200, false).unwrap().redacted);

        queue.set_session_locked(false);
        queue.add_at(notice(4, "chat"), 300, false);
        assert!(!queue.pop_at(300, false).unwrap().redacted);
    }

    /// What arrives during the lock is shown only after unlocking, to the
    /// person who unlocked, so it shows in full.
    #[test]
    fn a_notice_that_waited_out_the_lock_shows_in_full() {
        let mut queue = NotificationQueue::default();
        queue.set_session_locked(true);
        queue.add_at(notice(1, "chat"), 0, true);
        queue.set_session_locked(false);
        let popped = queue.pop_at(100, false).unwrap();
        assert!(!popped.redacted);
        assert_ne!(popped.activity(100).detail, "Yeni bildirim");
    }
}
