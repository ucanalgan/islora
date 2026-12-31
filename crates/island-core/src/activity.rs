use std::sync::Arc;

use crate::agents::{AgentLink, AgentsView};
use crate::media::MediaSnapshot;
use crate::transfer::TransferView;

/// Milliseconds on a monotonic clock supplied by the caller.
pub type Millis = u64;

/// Declaration order is display priority: earlier variants win.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Critical,
    TimerFinished,
    ClockTimerFinished,
    FocusFinished,
    Alert,
    ExternalNotification,
    Notification,
    NowPlaying,
    /// Files on their way to a phone, which the user is waiting on.
    Transfer,
    Media,
    Camera,
    Focus,
    TimerRunning,
    ClockTimer,
    Agents,
    Upcoming,
    /// Files kept on the shelf. Only ever a bubble, never the pill.
    Shelf,
}

impl Kind {
    pub fn is_critical(self) -> bool {
        self == Kind::Critical
    }

    pub fn holds_expiry(self) -> bool {
        matches!(
            self,
            Kind::Critical
                | Kind::Notification
                | Kind::ExternalNotification
                | Kind::TimerFinished
                | Kind::ClockTimerFinished
                | Kind::FocusFinished
        )
    }

    /// Transient kinds interrupt whatever is showing and leave on their own.
    pub fn is_transient(self) -> bool {
        matches!(
            self,
            Kind::Critical
                | Kind::ClockTimerFinished
                | Kind::FocusFinished
                | Kind::Alert
                | Kind::ExternalNotification
                | Kind::Notification
                | Kind::TimerFinished
                | Kind::NowPlaying
        )
    }
}

/// Symbols the island can draw. Each maps to a system font glyph in the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Volume,
    Muted,
    Brightness,
    Keyboard,
    Charging,
    Battery,
    BatteryLow,
    Bluetooth,
    Timer,
    Focus,
    Calendar,
    Music,
    Speaker,
    Microphone,
    MicrophoneOff,
    Camera,
    Internet,
    InternetOff,
    Wifi,
    Vpn,
    Airplane,
    Usb,
    Monitor,
    Clipboard,
    Phone,
    Shelf,
    Convert,
    Check,
    Warning,
    Message,
    Cpu,
    Memory,
    Agent,
}

/// What an activity shows when it only gets the small bubble beside the pill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bubble {
    Artwork(Arc<[u8]>),
    Symbol(Icon),
    /// A short number, with an optional symbol or a ring filled to this percent.
    Count {
        value: String,
        icon: Option<Icon>,
        ring: Option<u8>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimerView {
    pub running: bool,
    /// Whether it can be paused and cancelled from the island.
    pub has_controls: bool,
    /// How much of its time is left, in thousandths. `None` without a set length.
    pub left: Option<u16>,
}

/// Confirmed optional context for an indicator, never a second event source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndicatorContext {
    pub subtitle: Option<String>,
    pub chips: Vec<String>,
}

/// One thing the island can show. There is at most one activity per [`Kind`]:
/// a newer one replaces the older.
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    pub kind: Kind,
    /// Left side of the compact pill.
    pub leading: String,
    /// Right side of the compact pill.
    pub trailing: String,
    pub title: String,
    pub detail: String,
    /// Removed entirely from this moment on.
    pub expires_at: Option<Millis>,
    /// From this moment on it stops showing by itself, yet stays reachable
    /// through a peek.
    pub dormant_at: Option<Millis>,
    pub media: Option<MediaSnapshot>,
    pub icon: Option<Icon>,
    /// A percentage to show as a bar, which also selects the slim pill.
    pub level: Option<u8>,
    /// An informational battery percentage; unlike `level`, it does not alter scheduling.
    pub indicator_percent: Option<u8>,
    pub indicator_context: Option<IndicatorContext>,
    /// From this moment on it outranks everything that is not an interruption.
    pub urgent_at: Option<Millis>,
    /// How it looks as a bubble, unless derived from its media.
    pub badge: Option<Bubble>,
    pub timer: Option<TimerView>,
    /// An encoded image shown instead of the symbol on an alert.
    pub preview: Option<Arc<[u8]>>,
    /// A file that a click on the alert opens.
    pub file: Option<String>,
    /// Shows `file` in its folder on a click, instead of opening it.
    pub reveal: bool,
    /// A click opens the settings page with the update button.
    pub opens_update: bool,
    /// Files on their way to a phone.
    pub transfer: Option<TransferView>,
    /// A small confirmation, which uses the compact pill instead of an alert.
    pub brief: bool,
    pub agents: Option<AgentsView>,
    pub agent_link: Option<AgentLink>,
}

impl Activity {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            leading: String::new(),
            trailing: String::new(),
            title: String::new(),
            detail: String::new(),
            expires_at: None,
            dormant_at: None,
            media: None,
            icon: None,
            level: None,
            indicator_percent: None,
            indicator_context: None,
            urgent_at: None,
            badge: None,
            timer: None,
            preview: None,
            file: None,
            reveal: false,
            opens_update: false,
            transfer: None,
            brief: false,
            agents: None,
            agent_link: None,
        }
    }

    pub fn bubble(&self) -> Bubble {
        if let Some(badge) = &self.badge {
            return badge.clone();
        }
        match self.media.as_ref().and_then(|media| media.artwork.clone()) {
            Some(artwork) => Bubble::Artwork(artwork),
            None if self.media.is_some() => Bubble::Symbol(Icon::Music),
            None => Bubble::Symbol(self.icon.unwrap_or(Icon::Music)),
        }
    }

    fn rank(&self, now: Millis) -> (u8, Kind) {
        let group = if self.kind.is_transient() {
            0
        } else if self.urgent_at.is_some_and(|at| at <= now) {
            1
        } else {
            2
        };
        (group, self.kind)
    }

    /// Lower comes first. `focused` is what the user chose to open.
    pub fn order(&self, now: Millis, focused: Option<Kind>) -> (u8, u8, Kind) {
        let (group, kind) = self.rank(now);
        let chosen = focused == Some(self.kind) && group > 0;
        (group.min(1), if chosen { 0 } else { group + 1 }, kind)
    }
}
