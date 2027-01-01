//! What the settings window shows and where, in DIPs. Nothing here draws, so the
//! layout and what each click means can be tested without a window.

use crate::i18n::tf;
use crate::sources::agents::SourceHealth;
use island_core::agents::AgentApp;
pub use island_core::geometry::Rect;
use island_core::layout::LiquidLook;
use island_core::layout::{
    IslandStyle, Material, ProgressStyle, StartMode, TaskLayout, WavePattern, WaveShape, WaveStyle,
};
use island_core::presentation::{IndicatorStyle, MediaLayout, PresentationPreferences};
use island_core::settings::{Feature, HealthState, Language, PreferenceSource, SettingsTheme};
use island_core::settings_search::{Section, search};
use island_core::update::UpdateStatus;
#[cfg(test)]
use island_core::update::Version;

pub const WINDOW_WIDTH: f32 = 840.0;
pub const WINDOW_HEIGHT: f32 = 600.0;
pub const MIN_WINDOW_WIDTH: f32 = 580.0;
pub const MIN_WINDOW_HEIGHT: f32 = 540.0;
pub const SIDEBAR_COLLAPSE_WIDTH: f32 = 680.0;
pub const SIDEBAR_EXPANDED: f32 = 204.0;
pub const SIDEBAR_COLLAPSED: f32 = 64.0;

const MARGIN: f32 = 24.0;
const TOP: f32 = 66.0;
const GAP: f32 = 10.0;
const STEP_SIZE: f32 = 32.0;
/// What stays free below the last thing on a page.
const BODY_END: f32 = 12.0;
/// How strong a choice looks that has no effect at the moment.
pub const DISABLED_OPACITY: f32 = 0.4;

/// How far one press of a duration's buttons moves it, in minutes.
const PRESET_STEP: u64 = 5;
const LONGEST_PRESET: u64 = 720;

/// Every notice that can be turned off: its settings key and its English and Turkish labels.
/// They come in three groups of this many: sound and screen, connections, device.
const NOTICES_PER_GROUP: usize = 7;
pub const NOTICES: [(&str, (&str, &str)); 21] = [
    ("volume", ("Volume", "Ses d\u{fc}zeyi")),
    ("brightness", ("Brightness", "Parlakl\u{131}k")),
    (
        "audio_output",
        ("Audio output", "Ses \u{e7}\u{131}k\u{131}\u{15f}\u{131}"),
    ),
    ("microphone", ("Microphone", "Mikrofon")),
    (
        "microphone_use",
        ("Mic in use", "Mikrofon kullan\u{131}m\u{131}"),
    ),
    ("camera", ("Camera", "Kamera")),
    ("display", ("Displays", "Ekranlar")),
    ("internet", ("Internet", "\u{130}nternet")),
    ("wifi", ("Wi-Fi", "Wi-Fi")),
    ("vpn", ("VPN", "VPN")),
    ("airplane", ("Airplane mode", "U\u{e7}ak modu")),
    ("bluetooth_battery", ("Bluetooth battery", "Bluetooth pili")),
    ("airpods", ("AirPods", "AirPods")),
    ("usb", ("USB", "USB")),
    (
        "screenshot",
        ("Screenshot", "Ekran g\u{f6}r\u{fc}nt\u{fc}s\u{fc}"),
    ),
    ("clipboard", ("Clipboard", "Kopyalama")),
    (
        "track_change",
        ("Track change", "\u{15e}ark\u{131} de\u{11f}i\u{15f}imi"),
    ),
    ("battery_saver", ("Energy saver", "Enerji tasarrufu")),
    ("keyboard_language", ("Keyboard layout", "Klavye dili")),
    ("cpu", ("CPU", "\u{130}\u{15f}lemci")),
    ("memory", ("Memory", "Bellek")),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Appearance,
    SystemIndicators,
    MusicPlayer,
    Activities,
    SystemNotifications,
    General,
    Updates,
}

impl Page {
    pub const ALL: [Page; 7] = [
        Page::General,
        Page::Appearance,
        Page::MusicPlayer,
        Page::SystemIndicators,
        Page::SystemNotifications,
        Page::Activities,
        Page::Updates,
    ];

    pub fn label_in(self, lang: Language) -> &'static str {
        match self {
            Page::Appearance => tf(lang, "Appearance", "Görünüm"),
            Page::SystemIndicators => tf(lang, "Indicators", "Göstergeler"),
            Page::MusicPlayer => tf(lang, "Music Player", "Müzik Çalar"),
            Page::Activities => tf(lang, "Activities", "Etkinlikler"),
            Page::SystemNotifications => tf(lang, "Notifications", "Bildirimler"),
            Page::General => tf(lang, "General", "Genel"),
            Page::Updates => tf(lang, "Updates & Backup", "Güncelleme ve Yedek"),
        }
    }

    pub fn id(self) -> &'static str {
        self.to_section().id()
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Section::from_id(id).map(Self::from_section)
    }

    pub fn to_section(self) -> Section {
        match self {
            Page::Appearance => Section::Appearance,
            Page::SystemIndicators => Section::SystemIndicators,
            Page::MusicPlayer => Section::MusicPlayer,
            Page::Activities => Section::Activities,
            Page::SystemNotifications => Section::SystemNotifications,
            Page::General => Section::General,
            Page::Updates => Section::Updates,
        }
    }

    pub fn from_section(section: Section) -> Self {
        match section {
            Section::Appearance => Page::Appearance,
            Section::SystemIndicators => Page::SystemIndicators,
            Section::MusicPlayer => Page::MusicPlayer,
            Section::Activities => Page::Activities,
            Section::SystemNotifications => Page::SystemNotifications,
            Section::General => Page::General,
            Section::Updates => Page::Updates,
        }
    }

    /// Segoe Fluent Icons glyph representing each section in the sidebar.
    pub fn icon(self) -> &'static str {
        match self {
            Page::Appearance => "\u{E790}",
            Page::SystemIndicators => "\u{E9D9}",
            Page::MusicPlayer => "\u{E8D6}",
            Page::Activities => "\u{E916}",
            Page::SystemNotifications => "\u{EA8F}",
            Page::General => "\u{E713}",
            Page::Updates => "\u{E895}",
        }
    }

    pub fn has_address_field(self) -> bool {
        self == Page::Activities
    }

    pub fn feature(self) -> Feature {
        match self {
            Page::Appearance => Feature::Appearance,
            Page::SystemIndicators => Feature::SystemIndicators,
            Page::MusicPlayer => Feature::MusicPlayer,
            Page::Activities => Feature::Activities,
            Page::SystemNotifications => Feature::SystemNotifications,
            Page::General => Feature::General,
            Page::Updates => Feature::Updates,
        }
    }
}

/// Smart Override Indicators for each primary setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverrideBadges {
    pub material: PreferenceSource,
    pub liquid_look: PreferenceSource,
    pub island_style: PreferenceSource,
    pub settings_theme: PreferenceSource,
    pub indicator_style: PreferenceSource,
    pub media_layout: PreferenceSource,
    pub album_artwork_color: PreferenceSource,
    pub sound_wave: PreferenceSource,
    pub wave_shape: PreferenceSource,
    pub wave_pattern: PreferenceSource,
    pub wave_style: PreferenceSource,
    pub task_layout: PreferenceSource,
    pub progress_style: PreferenceSource,
    pub quick_timeout: PreferenceSource,
    pub claude_sessions: PreferenceSource,
    pub codex_sessions: PreferenceSource,
}

impl Default for OverrideBadges {
    fn default() -> Self {
        Self {
            material: PreferenceSource::Default,
            liquid_look: PreferenceSource::Default,
            island_style: PreferenceSource::Default,
            settings_theme: PreferenceSource::Default,
            indicator_style: PreferenceSource::Default,
            media_layout: PreferenceSource::Default,
            album_artwork_color: PreferenceSource::Default,
            sound_wave: PreferenceSource::Default,
            wave_shape: PreferenceSource::Default,
            wave_pattern: PreferenceSource::Default,
            wave_style: PreferenceSource::Default,
            task_layout: PreferenceSource::Default,
            progress_style: PreferenceSource::Default,
            quick_timeout: PreferenceSource::Default,
            claude_sessions: PreferenceSource::Default,
            codex_sessions: PreferenceSource::Default,
        }
    }
}

/// Says so when Windows or the battery decides instead of the user. Which
/// settings the user has changed is not marked, as that says nothing they need.
pub fn caption_with_source_in(base: &str, source: PreferenceSource, lang: Language) -> String {
    match source {
        PreferenceSource::Default | PreferenceSource::Custom => base.to_owned(),
        PreferenceSource::Automatic => format!("{base} · {}", tf(lang, "Automatic", "Otomatik")),
    }
}

/// What a click on a control asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open(Page),
    Material(Material),
    LiquidLook(LiquidLook),
    SettingsTheme(SettingsTheme),
    IndicatorStyle(IndicatorStyle),
    SuppressNativeOsd,
    FullscreenLevels,
    MediaLayout(MediaLayout),
    Style(IslandStyle),
    Layout(TaskLayout),
    Progress(ProgressStyle),
    MonitorStep {
        next: bool,
    },
    SoundWave,
    AlbumArtworkColor,
    AirPodsEarPause,
    AgentSessions(AgentApp),
    ReducedMotion,
    VisibleIdle,
    QuickTimeout {
        next: bool,
    },
    WaveStyle(WaveStyle),
    WaveShape(WaveShape),
    WavePattern(WavePattern),
    Notice(usize),
    WindowsNotifications,
    SuppressNativeToast,
    FocusHidesNotifications,
    ClearMutedApps,
    Preset {
        index: usize,
        longer: bool,
    },
    Mode(StartMode),
    SaveCalendar,
    Autostart,
    Language(Language),
    Demo,
    Reload,
    EditFile,
    ExportBackup,
    ImportBackup,
    ConfirmImport,
    CancelImport,
    /// The switch for the daily check.
    UpdateCheck,
    CheckForUpdate,
    InstallUpdate,
    UpdateNotes,
    SearchJump {
        section: Section,
        key: &'static str,
    },
    ClearSearch,
    ResetFeature(Feature),
    ResetAll,
    Quit,
}

/// What the keyboard is on: a control, the search box, or the box for the calendar address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Search,
    Control(Action),
    Address,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Tab {
        selected: bool,
        compact: bool,
        icon: &'static str,
    },
    Choice {
        selected: bool,
    },
    Switch {
        on: bool,
    },
    Button,
    Step,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub action: Action,
    pub look: Look,
    pub bounds: Rect,
    pub label: String,
    /// A line below the label, for a switch that needs explaining.
    pub detail: Option<String>,
    /// What a screen reader says, where the label needs its row to make sense.
    pub spoken: Option<String>,
    /// Off for a choice that has no effect at the moment.
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub text: String,
    pub bounds: Rect,
    pub size: f32,
    pub bold: bool,
    pub opacity: f32,
    pub centered: bool,
}

/// What the window reflects. The app fills this from what is really in effect.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsState {
    pub page: Page,
    pub settings_theme: SettingsTheme,
    pub material: Material,
    pub preview_material: Option<Material>,
    pub liquid_look: LiquidLook,
    pub preferences: PresentationPreferences,
    pub style: IslandStyle,
    pub layout: TaskLayout,
    pub progress: ProgressStyle,
    pub monitor_label: String,
    pub sound_wave: bool,
    pub album_artwork_color: bool,
    pub artwork_accent: Option<[u8; 3]>,
    pub airpods_ear_pause: bool,
    pub agent_sessions: (bool, bool),
    pub agent_health: (SourceHealth, SourceHealth),
    pub reduced_motion: bool,
    pub visible_idle: bool,
    pub suppress_native_osd: bool,
    pub native_osd_status: Option<String>,
    pub fullscreen_levels: bool,
    pub quick_timeout: u64,
    pub battery_saver: bool,
    pub wave_style: WaveStyle,
    pub wave_shape: WaveShape,
    pub wave_pattern: WavePattern,
    pub notices_off: Vec<String>,
    pub windows_notifications: bool,
    pub suppress_native_toast: bool,
    pub focus_hides_notifications: bool,
    pub muted_app_count: usize,
    pub presets: [u64; 4],
    pub mode: StartMode,
    pub autostart: bool,
    pub language: Language,
    pub demo_running: bool,
    /// The answer to the last attempt to save the calendar address.
    pub calendar_note: Option<&'static str>,
    /// Access denial or worker failure for Windows notifications, if any.
    pub notification_note: Option<&'static str>,
    /// Action waiting for a second click/press to confirm a destructive reset.
    pub confirm_action: Option<Action>,
    /// Smart Override Indicators for primary settings.
    pub overrides: OverrideBadges,
    /// Current local search query in the Settings sidebar.
    pub search_query: String,
    /// Adaptive Health Dashboard state from the configuration engine.
    pub health: HealthState,
    /// Result message from the last backup export or import attempt.
    pub backup_note: Option<String>,
    /// Pending Smart Merge import summary waiting for explicit confirmation.
    pub import_preview: Option<String>,
    /// What is wrong with the settings file and what to do, two lines; None while settings work normally.
    pub config_status: Option<(&'static str, &'static str)>,
    /// Whether new versions are looked for and announced.
    pub update_check: bool,
    pub update: UpdateStatus,
}

/// The part of a page that scrolls: everything between its title and the
/// bottom of the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Body {
    /// Where it shows.
    pub area: Rect,
    /// How far it is scrolled, and how far it can be.
    pub offset: f32,
    pub max: f32,
    /// Which of the view's controls and labels belong to it.
    pub controls: std::ops::Range<usize>,
    pub labels: std::ops::Range<usize>,
}

/// The bar that shows how far a page is scrolled, and where it can be grabbed.
const SCROLL_BAR: f32 = 5.0;
const SCROLL_GRAB: f32 = 16.0;
const SHORTEST_THUMB: f32 = 32.0;
/// Room kept around a control the page scrolls to. Above it there may be the
/// heading of its group.
const REVEAL_ABOVE: f32 = 34.0;
const REVEAL_BELOW: f32 = 16.0;

impl Body {
    /// The part of the bar that moves, if there is anything to scroll.
    pub fn thumb(&self) -> Option<Rect> {
        if self.max <= 0.0 {
            return None;
        }
        let track = self.area.height - 8.0;
        let height = (track * self.area.height / (self.area.height + self.max))
            .max(SHORTEST_THUMB)
            .min(track);
        Some(Rect {
            x: self.area.x + self.area.width - SCROLL_BAR - 5.0,
            y: self.area.y + 4.0 + (track - height) * self.offset / self.max,
            width: SCROLL_BAR,
            height,
        })
    }

    /// Whether the pointer can take hold of the bar there.
    pub fn grabs(&self, x: f32, y: f32) -> bool {
        self.thumb().is_some_and(|thumb| {
            x >= self.area.x + self.area.width - SCROLL_GRAB
                && x < self.area.x + self.area.width
                && y >= thumb.y
                && y < thumb.y + thumb.height
        })
    }

    /// How far to be scrolled once the bar has been dragged `by`, starting at
    /// the offset `from`.
    pub fn dragged(&self, from: f32, by: f32) -> f32 {
        let room = self
            .thumb()
            .map_or(0.0, |thumb| self.area.height - 8.0 - thumb.height);
        if room <= 0.0 {
            return from;
        }
        (from + by * self.max / room).clamp(0.0, self.max)
    }

    /// How far to be scrolled for all of `rect` to show.
    pub fn revealing(&self, rect: Rect) -> f32 {
        let above = rect.y - REVEAL_ABOVE - self.area.y;
        let below = rect.y + rect.height + REVEAL_BELOW - (self.area.y + self.area.height);
        let by = if above < 0.0 { above } else { below.max(0.0) };
        (self.offset + by).clamp(0.0, self.max)
    }

    /// The part of `rect` that is not scrolled away.
    pub fn visible(&self, rect: Rect) -> Option<Rect> {
        let top = rect.y.max(self.area.y);
        let bottom = (rect.y + rect.height).min(self.area.y + self.area.height);
        (bottom > top).then_some(Rect {
            y: top,
            height: bottom - top,
            ..rect
        })
    }

    fn shows(&self, y: f32) -> bool {
        y >= self.area.y && y < self.area.y + self.area.height
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub controls: Vec<Control>,
    pub labels: Vec<Label>,
    /// What holds the rows of one group, and the lines between its rows.
    pub cards: Vec<Rect>,
    pub lines: Vec<Rect>,
    pub sidebar_width: f32,
    pub sidebar_compact: bool,
    pub search_field: Option<Rect>,
    pub preview: Option<Rect>,
    pub address_field: Option<Rect>,
    /// Persistent config health/status message on the General page for UIA.
    pub status_banner: Option<(String, Rect)>,
    pub body: Body,
}

impl View {
    /// Makes what a page added since `controls` and `labels` its scrolling part
    /// and moves it up by `offset`, as far as that goes.
    fn scroll_from(&mut self, controls: usize, labels: usize, area: Rect, offset: f32) {
        let controls = controls..self.controls.len();
        let labels = labels..self.labels.len();
        let end = |rect: &Rect| rect.y + rect.height;
        let bottom = self.controls[controls.clone()]
            .iter()
            .map(|control| end(&control.bounds))
            .chain(
                self.labels[labels.clone()]
                    .iter()
                    .map(|label| end(&label.bounds)),
            )
            .chain(self.cards.iter().map(end))
            .chain(self.address_field.iter().map(end))
            .fold(area.y, f32::max);
        let max = (bottom + BODY_END - (area.y + area.height)).max(0.0);
        let offset = offset.clamp(0.0, max);
        for control in &mut self.controls[controls.clone()] {
            control.bounds.y -= offset;
        }
        for label in &mut self.labels[labels.clone()] {
            label.bounds.y -= offset;
        }
        let rest = self
            .cards
            .iter_mut()
            .chain(&mut self.lines)
            .chain(&mut self.preview)
            .chain(&mut self.address_field)
            .chain(self.status_banner.iter_mut().map(|(_, rect)| rect));
        for rect in rest {
            rect.y -= offset;
        }
        self.body = Body {
            area,
            offset,
            max,
            controls,
            labels,
        };
    }

    /// The part of a control that can be seen, which scrolling can change.
    pub fn visible(&self, index: usize) -> Option<Rect> {
        let bounds = self.controls.get(index)?.bounds;
        if self.body.controls.contains(&index) {
            self.body.visible(bounds)
        } else {
            Some(bounds)
        }
    }

    /// Where the page has to be scrolled to for the keyboard to be seen.
    pub fn offset_for(&self, focus: Focus) -> f32 {
        let rect = match focus {
            Focus::Search => None,
            Focus::Address => self.address_field,
            Focus::Control(action) => self
                .controls
                .iter()
                .enumerate()
                .find(|(_, control)| control.action == action)
                .filter(|(index, _)| self.body.controls.contains(index))
                .map(|(_, control)| control.bounds),
        };
        rect.map_or(self.body.offset, |rect| self.body.revealing(rect))
    }

    pub fn action_at(&self, x: f32, y: f32) -> Option<Action> {
        self.controls
            .iter()
            .enumerate()
            .filter(|(index, _)| !self.body.controls.contains(index) || self.body.shows(y))
            .find(|(_, control)| control.enabled && control.bounds.contains(x, y))
            .map(|(_, control)| control.action)
    }

    pub fn bounds_of(&self, action: Action) -> Option<Rect> {
        self.controls
            .iter()
            .find(|control| control.action == action)
            .map(|control| control.bounds)
    }

    /// What Tab walks through, in reading order: search (if visible), pages, then the page.
    /// What a search result with this setting name leads to on its page. A
    /// setting that has no effect now, or is not there, leads to the nearest one
    /// above it, which is what it depends on.
    pub fn focus_for_key(&self, key: &str) -> Option<Focus> {
        if key == "calendar_ics_url" {
            return self.address_field.map(|_| Focus::Address);
        }
        let key = if key == "liquid_look"
            && self
                .bounds_of(Action::LiquidLook(LiquidLook::Clear))
                .is_none()
        {
            "material"
        } else {
            key
        };
        let body = &self.controls[self.body.controls.clone()];
        let found = body
            .iter()
            .position(|control| {
                matches!(
                    (key, control.action),
                    ("material", Action::Material(_))
                        | ("liquid_look", Action::LiquidLook(_))
                        | ("island_style", Action::Style(_))
                        | ("reduced_motion", Action::ReducedMotion)
                        | ("visible_idle", Action::VisibleIdle)
                        | ("settings_theme", Action::SettingsTheme(_))
                        | ("indicator_style", Action::IndicatorStyle(_))
                        | ("suppress_native_osd", Action::SuppressNativeOsd)
                        | ("fullscreen_levels", Action::FullscreenLevels)
                        | ("notices_off", Action::Notice(_))
                        | ("media_layout", Action::MediaLayout(_))
                        | ("album_artwork_color", Action::AlbumArtworkColor)
                        | ("sound_wave", Action::SoundWave)
                        | ("wave_shape", Action::WaveShape(_))
                        | ("wave_pattern", Action::WavePattern(_))
                        | ("wave_style", Action::WaveStyle(_))
                        | ("airpods_ear_pause", Action::AirPodsEarPause)
                        | ("claude_sessions", Action::AgentSessions(AgentApp::Claude))
                        | ("codex_sessions", Action::AgentSessions(AgentApp::Codex))
                        | ("task_layout", Action::Layout(_))
                        | ("progress_style", Action::Progress(_))
                        | ("timer_presets", Action::Preset { .. })
                        | ("start_mode", Action::Mode(_))
                        | ("windows_notifications", Action::WindowsNotifications)
                        | ("suppress_native_toast", Action::SuppressNativeToast)
                        | ("focus_hides_notifications", Action::FocusHidesNotifications)
                        | ("muted_apps", Action::ClearMutedApps)
                        | ("quick_controls_timeout", Action::QuickTimeout { .. })
                        | ("autostart", Action::Autostart)
                        | ("language", Action::Language(_))
                        | ("monitor", Action::MonitorStep { .. })
                        | ("update_check", Action::UpdateCheck)
                        | ("backup_restore", Action::ExportBackup)
                )
            })
            .map_or(body.len(), |index| index + 1);
        body[..found]
            .iter()
            .rfind(|control| control.enabled)
            .map(|control| Focus::Control(control.action))
    }

    pub fn focus_order(&self, page: Page) -> Vec<Focus> {
        let mut order: Vec<Focus> = Vec::with_capacity(self.controls.len() + 2);
        if self.search_field.is_some() {
            order.push(Focus::Search);
        }
        order.extend(
            self.controls
                .iter()
                .filter(|control| control.enabled)
                .map(|control| Focus::Control(control.action)),
        );
        if page.has_address_field() && self.address_field.is_some() {
            let save = order
                .iter()
                .position(|focus| *focus == Focus::Control(Action::SaveCalendar));
            order.insert(save.unwrap_or(order.len()), Focus::Address);
        }
        order
    }

    /// Where the keyboard goes next, round from the last back to the first.
    pub fn step_focus(&self, page: Page, current: Option<Focus>, forward: bool) -> Option<Focus> {
        let order = self.focus_order(page);
        let count = order.len();
        if count == 0 {
            return None;
        }
        let next = match current.and_then(|focus| order.iter().position(|entry| *entry == focus)) {
            Some(index) if forward => (index + 1) % count,
            Some(index) => (index + count - 1) % count,
            None if forward => 0,
            None => count - 1,
        };
        Some(order[next])
    }

    fn control(&mut self, action: Action, look: Look, bounds: Rect, label: impl Into<String>) {
        self.controls.push(Control {
            action,
            look,
            bounds,
            label: label.into(),
            detail: None,
            spoken: None,
            enabled: true,
        });
    }

    fn caption_in(&mut self, text: impl Into<String>, x: f32, y: f32, width: f32) {
        let bounds = Rect {
            x,
            y,
            width,
            height: 18.0,
        };
        self.labels.push(Label {
            text: text.into(),
            bounds,
            size: 12.5,
            bold: false,
            opacity: 0.65,
            centered: false,
        });
    }

    fn choices_with_gap<const N: usize>(
        &mut self,
        area: Rect,
        gap: f32,
        items: [(Action, bool, &str); N],
    ) {
        let Rect {
            x,
            y,
            width: total_width,
            height,
        } = area;
        let width = (total_width - gap * (N - 1) as f32) / N as f32;
        for (index, (action, selected, label)) in items.into_iter().enumerate() {
            let bounds = Rect {
                x: x + index as f32 * (width + gap),
                y,
                width,
                height,
            };
            self.control(action, Look::Choice { selected }, bounds, label);
        }
    }
}

#[derive(Clone, Copy)]
struct Metrics {
    left: f32,
    width: f32,
    height: f32,
}

impl Metrics {
    fn preview_rect(self, height: f32) -> Rect {
        Rect {
            x: self.left,
            y: TOP,
            width: self.width,
            height,
        }
    }
}

#[cfg(test)]
pub fn view(state: &SettingsState) -> View {
    view_in(state, WINDOW_WIDTH, WINDOW_HEIGHT)
}

#[cfg(test)]
pub fn view_in(state: &SettingsState, window_width: f32, window_height: f32) -> View {
    view_scrolled(state, window_width, window_height, 0.0)
}

/// `offset` is how far the page should be scrolled; the view says how far it is.
pub fn view_scrolled(
    state: &SettingsState,
    window_width: f32,
    window_height: f32,
    offset: f32,
) -> View {
    let window_width = window_width.max(MIN_WINDOW_WIDTH);
    let window_height = window_height.max(MIN_WINDOW_HEIGHT);
    let sidebar_compact = window_width < SIDEBAR_COLLAPSE_WIDTH;
    let sidebar_width = if sidebar_compact {
        SIDEBAR_COLLAPSED
    } else {
        SIDEBAR_EXPANDED
    };
    let left = sidebar_width + MARGIN;
    let width = (window_width - left - MARGIN).max(200.0);
    let metrics = Metrics {
        left,
        width,
        height: window_height,
    };

    let mut view = View {
        sidebar_width,
        sidebar_compact,
        ..View::default()
    };

    if sidebar_compact {
        view.labels.push(Label {
            text: "I".to_owned(),
            bounds: Rect {
                x: 8.0,
                y: 20.0,
                width: sidebar_width - 16.0,
                height: 32.0,
            },
            size: 20.0,
            bold: true,
            opacity: 1.0,
            centered: true,
        });
    } else {
        view.labels.push(Label {
            text: "Islora".to_owned(),
            bounds: Rect {
                x: 24.0,
                y: 18.0,
                width: sidebar_width - 36.0,
                height: 30.0,
            },
            size: 20.0,
            bold: true,
            opacity: 1.0,
            centered: false,
        });
        view.search_field = Some(Rect {
            x: 12.0,
            y: 54.0,
            width: sidebar_width - 24.0,
            height: 32.0,
        });
    }

    let lang = state.language;
    let tab_top = if sidebar_compact { 66.0 } else { 96.0 };
    for (index, page) in Page::ALL.into_iter().enumerate() {
        let bounds = Rect {
            x: if sidebar_compact { 10.0 } else { 12.0 },
            y: tab_top + index as f32 * 42.0,
            width: sidebar_width - if sidebar_compact { 20.0 } else { 24.0 },
            height: 38.0,
        };
        view.control(
            Action::Open(page),
            Look::Tab {
                selected: page == state.page && state.search_query.trim().is_empty(),
                compact: sidebar_compact,
                icon: page.icon(),
            },
            bounds,
            page.label_in(lang),
        );
    }

    let reset_w = 164.0;
    if !state.search_query.trim().is_empty() {
        view.labels.push(Label {
            text: tf(lang, "Search results", "Arama sonuçları").to_owned(),
            bounds: Rect {
                x: left,
                y: 20.0,
                width: (width - reset_w - 12.0).max(80.0),
                height: 36.0,
            },
            size: 22.0,
            bold: true,
            opacity: 1.0,
            centered: false,
        });
        search_results(&mut view, state, metrics);
        view.control(
            Action::ClearSearch,
            Look::Button,
            Rect {
                x: left + width - reset_w,
                y: 22.0,
                width: reset_w,
                height: 30.0,
            },
            tf(lang, "Clear search", "Aramayı temizle"),
        );
        return view;
    }

    view.labels.push(Label {
        text: state.page.label_in(lang).to_owned(),
        bounds: Rect {
            x: left,
            y: 20.0,
            width: (width - reset_w - 12.0).max(80.0),
            height: 36.0,
        },
        size: 22.0,
        bold: true,
        opacity: 1.0,
        centered: false,
    });

    let (controls, labels) = (view.controls.len(), view.labels.len());
    match state.page {
        Page::Appearance => appearance(&mut view, state, metrics),
        Page::SystemIndicators => system_indicators(&mut view, state, metrics),
        Page::MusicPlayer => music_player(&mut view, state, metrics),
        Page::Activities => activities(&mut view, state, metrics),
        Page::SystemNotifications => system_notifications(&mut view, state, metrics),
        Page::General => general(&mut view, state, metrics),
        Page::Updates => updates(&mut view, state, metrics),
    }
    let area = Rect {
        x: sidebar_width,
        y: TOP - 6.0,
        width: window_width - sidebar_width,
        height: window_height - (TOP - 6.0),
    };
    view.scroll_from(controls, labels, area, offset);

    // The last page has a button that resets everything instead.
    if state.page != Page::Updates {
        let action = Action::ResetFeature(state.page.feature());
        let label = if state.confirm_action == Some(action) {
            tf(lang, "Confirm reset", "Sıfırlamayı onayla")
        } else {
            tf(lang, "Reset section", "Bölümü sıfırla")
        };
        view.control(
            action,
            Look::Button,
            Rect {
                x: left + width - reset_w,
                y: 22.0,
                width: reset_w,
                height: 30.0,
            },
            label,
        );
    }

    view
}

fn search_results(view: &mut View, state: &SettingsState, m: Metrics) {
    let lang = state.language;
    let matches = search(&state.search_query);
    if matches.is_empty() {
        view.caption_in(
            tf(
                lang,
                "No matching settings found. Try a different keyword.",
                "Eşleşen ayar bulunamadı. Başka bir anahtar kelime deneyin.",
            ),
            m.left,
            TOP,
            m.width,
        );
        return;
    }
    let max_rows = (((m.height - TOP - 24.0) / 60.0).floor() as usize).clamp(1, 7);
    for (index, item) in matches.into_iter().take(max_rows).enumerate() {
        let y = TOP + index as f32 * 60.0;
        let sec = Page::from_section(item.entry.section).label_in(lang);
        let name = item.entry.name_in(lang);
        let description = item.entry.description_in(lang);
        let label = format!("{name}  ·  {sec}");
        view.control(
            Action::SearchJump {
                section: item.entry.section,
                key: item.entry.key,
            },
            Look::Button,
            Rect {
                x: m.left,
                y,
                width: m.width,
                height: 34.0,
            },
            label,
        );
        view.caption_in(description, m.left, y + 38.0, m.width);
    }
}

fn appearance(view: &mut View, state: &SettingsState, m: Metrics) {
    let lang = state.language;
    let gap = 14.0;
    let preview = m.preview_rect(96.0);
    view.preview = Some(preview);

    let y = preview.y + preview.height + gap;
    let mut group = Group::new(view, m, y, tf(lang, "Island", "Ada"));
    group.choices(
        caption_with_source_in(
            tf(lang, "Surface", "Tasarım"),
            state.overrides.material,
            lang,
        ),
        (43.0, false, true),
        [
            (
                Action::Material(Material::Black),
                state.material == Material::Black,
                tf(lang, "Black", "Siyah"),
            ),
            (
                Action::Material(Material::Glass),
                state.material == Material::Glass,
                tf(lang, "Glass", "Cam"),
            ),
            (
                Action::Material(Material::Liquid),
                state.material == Material::Liquid,
                tf(lang, "Liquid", "Sıvı"),
            ),
        ],
    );
    if state.material == Material::Liquid {
        group.choices(
            caption_with_source_in(
                tf(lang, "Buttons", "D\u{fc}\u{11f}meler"),
                state.overrides.liquid_look,
                lang,
            ),
            (43.0, false, true),
            LiquidLook::ALL.map(|look| {
                let label = match look {
                    LiquidLook::Clear => tf(lang, "Clear", "Berrak"),
                    LiquidLook::Vivid => tf(lang, "Vivid", "Canl\u{131}"),
                };
                (Action::LiquidLook(look), state.liquid_look == look, label)
            }),
        );
    }
    group.choices(
        caption_with_source_in(
            tf(lang, "Shape", "Biçim"),
            state.overrides.island_style,
            lang,
        ),
        (43.0, false, true),
        [
            (
                Action::Style(IslandStyle::Island),
                state.style == IslandStyle::Island,
                tf(lang, "Island", "Ada"),
            ),
            (
                Action::Style(IslandStyle::Notch),
                state.style == IslandStyle::Notch,
                tf(lang, "Notch", "Çentik"),
            ),
        ],
    );
    group.switch(
        Action::VisibleIdle,
        state.visible_idle,
        tf(lang, "Show a clock when idle", "Boşta saat göster").to_owned(),
        tf(
            lang,
            "The island stays on screen as a small clock.",
            "Gösterecek bir şey yokken ada küçük bir saat olarak kalır.",
        ),
    );
    let y = group.y + gap;

    let mut group = Group::new(view, m, y, tf(lang, "Motion", "Hareket"));
    group.switch(
        Action::ReducedMotion,
        state.reduced_motion,
        tf(lang, "Reduce motion", "Hareketi azalt").to_owned(),
        tf(
            lang,
            "Shorter transitions and a still sound wave.",
            "Geçişler kısalır, ses dalgası durağan kalır.",
        ),
    );
}

fn system_indicators(view: &mut View, state: &SettingsState, m: Metrics) {
    let lang = state.language;
    let narrow = m.width < 540.0;
    let gap = 14.0;
    // Tall enough for the largest style, so that the page stays still.
    let preview = m.preview_rect(120.0);
    view.preview = Some(preview);

    let mut group = Group::new(
        view,
        m,
        preview.y + preview.height + gap,
        tf(lang, "Appearance", "Görünüm"),
    );
    group.choices(
        caption_with_source_in(
            tf(lang, "Style", "Stil"),
            state.overrides.indicator_style,
            lang,
        ),
        (43.0, narrow, true),
        IndicatorStyle::ALL.map(|style| {
            let lbl = match style {
                IndicatorStyle::Ring => tf(lang, "Ring", "Halka"),
                IndicatorStyle::Edge => tf(lang, "Edge", "Kenar"),
                IndicatorStyle::Context => tf(lang, "Context", "Bağlam"),
            };
            (
                Action::IndicatorStyle(style),
                state.preferences.indicator_style == style,
                lbl,
            )
        }),
    );
    group.switch(
        Action::SuppressNativeOsd,
        state.suppress_native_osd,
        tf(
            lang,
            "Hide Windows volume & brightness flyout",
            "Windows ses ve parlaklık kutusunu gizle",
        )
        .to_owned(),
        state.native_osd_status.as_deref().unwrap_or(tf(
            lang,
            "Works only on Windows 11 builds where it was checked",
            "Yalnızca denendiği Windows 11 sürümlerinde çalışır",
        )),
    );
    group.switch(
        Action::FullscreenLevels,
        state.fullscreen_levels,
        tf(
            lang,
            "Show volume and brightness in full screen",
            "Tam ekranda ses ve parlaklığı adada göster",
        )
        .to_owned(),
        tf(
            lang,
            "When off, and in some games, the Windows flyout shows.",
            "Kapalıyken ve bazı oyunlarda Windows'un kutusu çıkar.",
        ),
    );
    let mut y = group.y + gap;

    let headings = [
        tf(lang, "Sound and screen", "Ses ve ekran"),
        tf(lang, "Connections", "Bağlantılar"),
        tf(lang, "Device", "Cihaz"),
    ];
    for (part, heading) in headings.into_iter().enumerate() {
        let mut group = Group::new(view, m, y, heading);
        let first = part * NOTICES_PER_GROUP;
        let notices: Vec<_> = (first..first + NOTICES_PER_GROUP)
            .map(|index| {
                let (setting, (en, tr)) = NOTICES[index];
                let on = !state.notices_off.iter().any(|name| name == setting);
                (Action::Notice(index), on, tf(lang, en, tr))
            })
            .collect();
        group.switches(&notices);
        y = group.y + gap;
    }
}

/// Rows of settings that belong together, under a heading, from the top down.
struct Group<'a> {
    view: &'a mut View,
    m: Metrics,
    y: f32,
    card: usize,
}

const GROUP_INSET: f32 = 12.0;
const SWITCH_ROW: f32 = 44.0;
const ROW_CHOICE: f32 = 30.0;
/// The column of the names beside choices.
const NAME: f32 = 104.0;

impl<'a> Group<'a> {
    fn new(view: &'a mut View, m: Metrics, y: f32, heading: &str) -> Self {
        view.caption_in(heading, m.left + 2.0, y, m.width - 4.0);
        let y = y + 20.0;
        view.cards.push(Rect {
            x: m.left,
            y,
            width: m.width,
            height: 0.0,
        });
        let card = view.cards.len() - 1;
        Self { view, m, y, card }
    }

    /// Room for one more row. Returns where it starts.
    fn row(&mut self, height: f32) -> f32 {
        let card = &mut self.view.cards[self.card];
        if card.height > 0.0 {
            self.view.lines.push(Rect {
                x: self.m.left + GROUP_INSET,
                y: self.y,
                width: self.m.width - GROUP_INSET * 2.0,
                height: 1.0,
            });
        }
        card.height += height;
        let top = self.y;
        self.y += height;
        top
    }

    fn switch(&mut self, action: Action, on: bool, label: String, detail: &str) {
        let height = if matches!(action, Action::AgentSessions(_)) {
            54.0
        } else {
            SWITCH_ROW
        };
        let y = self.row(height);
        let bounds = Rect {
            x: self.m.left,
            y,
            width: self.m.width,
            height,
        };
        self.view
            .control(action, Look::Switch { on }, bounds, label);
        if let Some(control) = self.view.controls.last_mut() {
            control.detail = Some(detail.to_owned());
        }
    }

    /// The last control added takes effect only when `enabled`.
    fn enable_last(&mut self, enabled: bool) {
        if let Some(control) = self.view.controls.last_mut() {
            control.enabled = enabled;
        }
    }

    /// Short switches, two beside each other.
    fn switches(&mut self, items: &[(Action, bool, &str)]) {
        const COLUMNS: usize = 2;
        const ROW: f32 = 36.0;
        let width = self.m.width / COLUMNS as f32;
        for pair in items.chunks(COLUMNS) {
            let y = self.row(ROW);
            for (column, (action, on, label)) in pair.iter().enumerate() {
                let bounds = Rect {
                    x: self.m.left + column as f32 * width,
                    y,
                    width,
                    height: ROW,
                };
                self.view
                    .control(*action, Look::Switch { on: *on }, bounds, *label);
            }
        }
    }

    /// A name with buttons at the end of its row. A short button also has a name
    /// that says enough on its own.
    fn buttons(
        &mut self,
        title: &str,
        detail: &str,
        items: &[(Action, &'static str, Option<&'static str>)],
    ) {
        let y = self.y;
        let mut right = self.m.left + self.m.width - 8.0;
        let width_of = |label: &str| (label.chars().count() as f32 * 7.0 + 26.0).max(92.0);
        let taken: f32 = items
            .iter()
            .map(|(_, label, _)| width_of(label) + 8.0)
            .sum();
        self.lines(
            title,
            detail,
            self.m.width - GROUP_INSET * 2.0 - taken,
            false,
        );
        let first = self.view.controls.len();
        for (action, label, spoken) in items.iter().rev() {
            let width = width_of(label);
            right -= width;
            let bounds = Rect {
                x: right,
                y: y + (SWITCH_ROW - ROW_CHOICE) / 2.0,
                width,
                height: ROW_CHOICE,
            };
            right -= 8.0;
            self.view.control(*action, Look::Button, bounds, *label);
            if let Some(control) = self.view.controls.last_mut() {
                control.spoken = spoken.map(str::to_owned);
            }
        }
        // The keyboard goes from left to right.
        self.view.controls[first..].reverse();
    }

    /// A row of its own with a line of text and, if there is any, one below it.
    /// Returns the row.
    fn lines(&mut self, title: &str, detail: &str, width: f32, bold: bool) -> Rect {
        let y = self.row(SWITCH_ROW);
        let x = self.m.left + GROUP_INSET;
        let title_height = if detail.is_empty() { SWITCH_ROW } else { 20.0 };
        let top = if detail.is_empty() { y } else { y + 4.0 };
        self.view.labels.push(Label {
            text: title.to_owned(),
            bounds: Rect {
                x,
                y: top,
                width,
                height: title_height,
            },
            size: 13.5,
            bold,
            opacity: 1.0,
            centered: false,
        });
        if !detail.is_empty() {
            self.view.labels.push(Label {
                text: detail.to_owned(),
                bounds: Rect {
                    x,
                    y: y + 24.0,
                    width,
                    height: 16.0,
                },
                size: 12.0,
                bold: false,
                opacity: 0.65,
                centered: false,
            });
        }
        Rect {
            x,
            y,
            width,
            height: SWITCH_ROW,
        }
    }

    /// A name with a value that steps back and forth.
    fn stepper(
        &mut self,
        label: &str,
        value: String,
        (back, before, back_name): (Action, &'static str, String),
        (on, after, on_name): (Action, &'static str, String),
    ) {
        let y = self.row(SWITCH_ROW);
        let x = self.m.left + NAME;
        let right = self.m.left + self.m.width - 8.0;
        let step = |x| Rect {
            x,
            y: y + (SWITCH_ROW - STEP_SIZE) / 2.0,
            width: STEP_SIZE,
            height: STEP_SIZE,
        };
        self.view.control(back, Look::Step, step(x), before);
        self.spoken(back_name);
        self.view
            .control(on, Look::Step, step(right - STEP_SIZE), after);
        self.spoken(on_name);
        let mut text = |text, x, width, centered| {
            self.view.labels.push(Label {
                text,
                bounds: Rect {
                    x,
                    y,
                    width,
                    height: SWITCH_ROW,
                },
                size: 13.5,
                bold: centered,
                opacity: 1.0,
                centered,
            });
        };
        text(
            label.to_owned(),
            self.m.left + GROUP_INSET,
            NAME - GROUP_INSET - 4.0,
            false,
        );
        text(value, x + STEP_SIZE, right - x - STEP_SIZE * 2.0, true);
    }

    /// Text that explains the row above it.
    fn hint(&mut self, text: &str) {
        let height = if text.contains('\n') { 48.0 } else { 18.0 };
        let y = self.y;
        self.view.labels.push(Label {
            text: text.to_owned(),
            bounds: Rect {
                x: self.m.left + GROUP_INSET,
                y,
                width: self.m.width - GROUP_INSET * 2.0,
                height,
            },
            size: 12.0,
            bold: false,
            opacity: 0.65,
            centered: false,
        });
        self.more(height + 4.0);
    }

    /// Makes the last row higher.
    fn more(&mut self, height: f32) {
        self.view.cards[self.card].height += height;
        self.y += height;
    }

    /// The four durations of the home view beside each other, below their name.
    fn presets(&mut self, title: &str, presets: [u64; 4], lang: Language) {
        const NAME_HEIGHT: f32 = 24.0;
        const ROW: f32 = 40.0;
        let y = self.row(NAME_HEIGHT + ROW);
        self.view.labels.push(Label {
            text: title.to_owned(),
            bounds: Rect {
                x: self.m.left + GROUP_INSET,
                y: y + 4.0,
                width: self.m.width - GROUP_INSET * 2.0,
                height: NAME_HEIGHT - 4.0,
            },
            size: 13.5,
            bold: false,
            opacity: 1.0,
            centered: false,
        });
        let y = y + NAME_HEIGHT + 2.0;
        let width = (self.m.width - 16.0 - GAP * 3.0) / 4.0;
        for (index, minutes) in presets.into_iter().enumerate() {
            let x = self.m.left + 8.0 + index as f32 * (width + GAP);
            let value = format!("{minutes} {}", tf(lang, "min", "dk"));
            for (longer, sign, spoken, x) in [
                (false, "−", tf(lang, "shorter", "azalt"), x),
                (
                    true,
                    "+",
                    tf(lang, "longer", "artır"),
                    x + width - STEP_SIZE,
                ),
            ] {
                let bounds = Rect {
                    x,
                    y,
                    width: STEP_SIZE,
                    height: STEP_SIZE,
                };
                self.view
                    .control(Action::Preset { index, longer }, Look::Step, bounds, sign);
                self.spoken(format!("{value}: {spoken}"));
            }
            self.view.labels.push(Label {
                text: value,
                bounds: Rect {
                    x: x + STEP_SIZE,
                    y,
                    width: width - STEP_SIZE * 2.0,
                    height: STEP_SIZE,
                },
                size: 13.5,
                bold: true,
                opacity: 1.0,
                centered: true,
            });
        }
    }

    /// The box for the calendar address with its button, below its name.
    fn address(&mut self, title: &str, detail: &str, save: &str) {
        const BUTTON: f32 = 138.0;
        const FIELD: f32 = 34.0;
        self.lines(title, detail, self.m.width - GROUP_INSET * 2.0, false);
        let y = self.y + 2.0;
        self.more(FIELD + 10.0);
        let left = self.m.left + 8.0;
        let width = self.m.width - 16.0;
        self.view.address_field = Some(Rect {
            x: left,
            y,
            width: width - BUTTON - GAP,
            height: FIELD,
        });
        let bounds = Rect {
            x: left + width - BUTTON,
            y,
            width: BUTTON,
            height: FIELD,
        };
        self.view
            .control(Action::SaveCalendar, Look::Button, bounds, save);
    }

    /// The name of the last control for a screen reader.
    fn spoken(&mut self, name: String) {
        if let Some(control) = self.view.controls.last_mut() {
            control.spoken = Some(name);
        }
    }

    /// A line of text on its own.
    fn note(&mut self, text: &str) {
        let y = self.row(SWITCH_ROW);
        self.text(text, y, self.m.width - GROUP_INSET * 2.0, 0.65);
    }

    /// A line of text with a button at its end.
    fn button(&mut self, text: &str, action: Action, label: &str) {
        const WIDTH: f32 = 130.0;
        let y = self.row(SWITCH_ROW);
        self.text(text, y, self.m.width - GROUP_INSET * 2.0 - WIDTH - GAP, 1.0);
        let bounds = Rect {
            x: self.m.left + self.m.width - 8.0 - WIDTH,
            y: y + (SWITCH_ROW - ROW_CHOICE) / 2.0,
            width: WIDTH,
            height: ROW_CHOICE,
        };
        self.view.control(action, Look::Button, bounds, label);
    }

    fn text(&mut self, text: &str, y: f32, width: f32, opacity: f32) {
        self.view.labels.push(Label {
            text: text.to_owned(),
            bounds: Rect {
                x: self.m.left + GROUP_INSET,
                y,
                width,
                height: SWITCH_ROW,
            },
            size: 13.5,
            bold: false,
            opacity,
            centered: false,
        });
    }

    /// A name with its choices beside it, or below it when `stacked`.
    fn choices<const N: usize>(
        &mut self,
        label: String,
        (height, stacked, enabled): (f32, bool, bool),
        items: [(Action, bool, &str); N],
    ) {
        const NAME_HEIGHT: f32 = 22.0;
        // A name that says who decides does not fit in its column.
        let stacked = stacked || label.contains(" · ");
        let above = if stacked { NAME_HEIGHT } else { 0.0 };
        let y = self.row(height + above);
        let left = self.m.left + GROUP_INSET;
        let (name, x) = if stacked {
            let name = Rect {
                x: left,
                y: y + 5.0,
                width: self.m.width - GROUP_INSET * 2.0,
                height: NAME_HEIGHT - 3.0,
            };
            (name, self.m.left + 8.0)
        } else {
            let name = Rect {
                x: left,
                y,
                width: NAME - GROUP_INSET - 4.0,
                height,
            };
            (name, self.m.left + NAME)
        };
        self.view.labels.push(Label {
            text: label,
            bounds: name,
            size: 13.5,
            bold: false,
            opacity: if enabled { 1.0 } else { DISABLED_OPACITY },
            centered: false,
        });
        let area = Rect {
            x,
            y: y + above + (height - ROW_CHOICE) / 2.0,
            width: self.m.left + self.m.width - 8.0 - x,
            height: ROW_CHOICE,
        };
        self.view.choices_with_gap(area, 6.0, items);
        let first = self.view.controls.len() - N;
        for control in &mut self.view.controls[first..] {
            control.enabled = enabled;
        }
    }
}

fn music_player(view: &mut View, state: &SettingsState, m: Metrics) {
    let lang = state.language;
    // From the smallest window up to the usual one, everything gets more air.
    let room = ((m.height - MIN_WINDOW_HEIGHT) / 60.0).clamp(0.0, 1.0);
    let narrow = m.width < 540.0;
    let gap = 10.0 + 4.0 * room;
    let row = 40.0 + 3.0 * room;
    let preview = m.preview_rect(if narrow { 56.0 } else { 64.0 } + 20.0 * room);
    view.preview = Some(preview);

    let mut group = Group::new(
        view,
        m,
        preview.y + preview.height + gap,
        tf(lang, "Appearance", "Görünüm"),
    );
    group.choices(
        caption_with_source_in(
            tf(lang, "Music layout", "Müzik düzeni"),
            state.overrides.media_layout,
            lang,
        ),
        (row, false, true),
        MediaLayout::ALL.map(|layout| {
            let lbl = match layout {
                MediaLayout::Compact => tf(lang, "Compact", "Kompakt"),
                MediaLayout::Standard => tf(lang, "Standard", "Standart"),
                MediaLayout::Informative => tf(lang, "Informative", "Bilgilendirici"),
            };
            (
                Action::MediaLayout(layout),
                state.preferences.media_layout == layout,
                lbl,
            )
        }),
    );
    group.switch(
        Action::AlbumArtworkColor,
        state.album_artwork_color,
        caption_with_source_in(
            tf(lang, "Album artwork color", "Albüm kapağı rengi"),
            state.overrides.album_artwork_color,
            lang,
        ),
        tf(
            lang,
            "Matches the sound wave and progress bar to the album artwork.",
            "Ses dalgasını ve ilerleme çubuğunu kapaktaki renge uyarlar.",
        ),
    );
    let y = group.y + gap;

    let shown = state.sound_wave;
    let mut group = Group::new(view, m, y, tf(lang, "Sound wave", "Ses dalgası"));
    group.switch(
        Action::SoundWave,
        shown,
        caption_with_source_in(
            tf(lang, "Show the sound wave", "Ses dalgasını göster"),
            state.overrides.sound_wave,
            lang,
        ),
        if shown {
            tf(
                lang,
                "Decorative playback indicator; does not analyze audio.",
                "Dekoratif müzik göstergesi; ses analizi yapmaz.",
            )
        } else {
            tf(
                lang,
                "While this is off, shape, pattern and motion are not used.",
                "Bu kapalıyken şekil, desen ve hareket kullanılmaz.",
            )
        },
    );
    group.choices(
        caption_with_source_in(tf(lang, "Shape", "Şekil"), state.overrides.wave_shape, lang),
        // Four long names need the whole width of a narrow window.
        (row, narrow, shown),
        WaveShape::ALL.map(|shape| {
            let lbl = match shape {
                WaveShape::ClassicBars => tf(lang, "Classic Bars", "Klasik Çubuk"),
                WaveShape::FluidWave => tf(lang, "Fluid Wave", "Akıcı Dalga"),
                WaveShape::PulseDots => tf(lang, "Pulse Dots", "Nokta Nabız"),
                WaveShape::MicroSpectrum => tf(lang, "Micro Spectrum", "Mikro Spektrum"),
            };
            (Action::WaveShape(shape), state.wave_shape == shape, lbl)
        }),
    );
    group.choices(
        caption_with_source_in(
            tf(lang, "Pattern", "Desen"),
            state.overrides.wave_pattern,
            lang,
        ),
        (row, false, shown),
        WavePattern::ALL.map(|pattern| {
            let lbl = match pattern {
                WavePattern::Breathe => tf(lang, "Breathe", "Nefes"),
                WavePattern::Drift => tf(lang, "Drift", "Akış"),
                WavePattern::Ripple => tf(lang, "Ripple", "Dalgalanma"),
            };
            (
                Action::WavePattern(pattern),
                state.wave_pattern == pattern,
                lbl,
            )
        }),
    );
    group.choices(
        caption_with_source_in(
            tf(lang, "Motion", "Hareket"),
            state.overrides.wave_style,
            lang,
        ),
        (row, false, shown),
        WaveStyle::ALL.map(|style| {
            let lbl = match style {
                WaveStyle::Calm => tf(lang, "Calm", "Sakin"),
                WaveStyle::Normal => tf(lang, "Normal", "Normal"),
                WaveStyle::Lively => tf(lang, "Lively", "Canlı"),
            };
            (Action::WaveStyle(style), state.wave_style == style, lbl)
        }),
    );
    let y = group.y + gap;

    let mut group = Group::new(view, m, y, tf(lang, "Earbuds", "Kulaklık"));
    group.switch(
        Action::AirPodsEarPause,
        state.airpods_ear_pause,
        tf(
            lang,
            "Pause when earbud removed",
            "Kulaklık çıkınca duraklat",
        )
        .to_owned(),
        tf(
            lang,
            "The music goes on when you put it back.",
            "Geri takınca müzik devam eder.",
        ),
    );
}

fn activities(view: &mut View, state: &SettingsState, m: Metrics) {
    let lang = state.language;
    let gap = 14.0;
    let preview = m.preview_rect(88.0);
    view.preview = Some(preview);

    let y = preview.y + preview.height + gap;
    let mut group = Group::new(view, m, y, tf(lang, "Appearance", "Görünüm"));
    group.choices(
        caption_with_source_in(
            tf(lang, "Layout", "Düzen"),
            state.overrides.task_layout,
            lang,
        ),
        (43.0, false, true),
        TaskLayout::ALL.map(|layout| {
            let lbl = match layout {
                TaskLayout::Bubble => tf(lang, "Bubble", "Baloncuk"),
                TaskLayout::Shared => tf(lang, "Shared", "Ortak"),
                TaskLayout::Front => tf(lang, "Front", "Önde"),
            };
            (Action::Layout(layout), state.layout == layout, lbl)
        }),
    );
    group.hint(layout_note_in(state.layout, lang));
    group.choices(
        caption_with_source_in(
            tf(lang, "Sending", "Gönderim"),
            state.overrides.progress_style,
            lang,
        ),
        (43.0, false, true),
        ProgressStyle::ALL.map(|style| {
            let lbl = match style {
                ProgressStyle::Ring => tf(lang, "Ring", "Halka"),
                ProgressStyle::Edge => tf(lang, "Edge", "Kenar"),
                ProgressStyle::Fill => tf(lang, "Fill", "Dolgu"),
            };
            (Action::Progress(style), state.progress == style, lbl)
        }),
    );
    group.hint(tf(
        lang,
        "How the island shows a file on its way to your phone.",
        "Telefona dosya giderken ilerleme böyle görünür.",
    ));
    let y = group.y + gap;

    let mut group = Group::new(
        view,
        m,
        y,
        tf(lang, "Focus and timer", "Odak ve zamanlayıcı"),
    );
    group.presets(
        tf(
            lang,
            "Durations in the home view",
            "Ana görünümdeki süre düğmeleri",
        ),
        state.presets,
        lang,
    );
    group.choices(
        tf(lang, "They start", "Süre seçince").to_owned(),
        (43.0, false, true),
        [
            (
                Action::Mode(StartMode::Focus),
                state.mode == StartMode::Focus,
                tf(lang, "Focus", "Odak"),
            ),
            (
                Action::Mode(StartMode::Timer),
                state.mode == StartMode::Timer,
                tf(lang, "Timer", "Zamanlayıcı"),
            ),
        ],
    );
    let y = group.y + gap;

    let mut group = Group::new(view, m, y, tf(lang, "Calendar", "Takvim"));
    group.address(
        tf(lang, "Calendar address", "Takvim adresi"),
        tf(
            lang,
            "Your private iCal link. Do not share it.",
            "Sana özel iCal bağlantısı. Kimseyle paylaşma.",
        ),
        tf(lang, "Save & refresh", "Kaydet ve yenile"),
    );
    if let Some(note) = state.calendar_note {
        group.hint(note);
    }
    let y = group.y + gap;

    let mut group = Group::new(view, m, y, tf(lang, "Quick Controls", "Hızlı Kontroller"));
    let timeout = if state.quick_timeout == 0 {
        tf(lang, "Never", "Hiçbir zaman").to_owned()
    } else {
        format!("{} {}", state.quick_timeout, tf(lang, "s", "sn"))
    };
    // The times go round, so "sooner" and "later" would not always be true.
    let leads_to = |next| match (stepped_timeout(state.quick_timeout, next), lang) {
        (0, Language::English) => "Never close by itself".to_owned(),
        (0, Language::Turkish) => "Kendiliğinden kapanmasın".to_owned(),
        (seconds, Language::English) => format!("Close after {seconds} seconds"),
        (seconds, Language::Turkish) => format!("{seconds} saniye sonra kapansın"),
    };
    group.stepper(
        tf(lang, "Close after", "Kapanma"),
        timeout,
        (Action::QuickTimeout { next: false }, "−", leads_to(false)),
        (Action::QuickTimeout { next: true }, "+", leads_to(true)),
    );
    group.hint(tf(
        lang,
        "They stay open while the pointer is on them.",
        "İmleç üzerindeyken kapanmaz.",
    ));
    group.hint(tf(
        lang,
        "Right-click Wi-Fi or Bluetooth there for Windows Settings.",
        "Wi-Fi ve Bluetooth'a sağ tıklayınca Windows Ayarları açılır.",
    ));
    let y = group.y + gap;

    let mut group = Group::new(view, m, y, tf(lang, "Agent sessions", "Ajan oturumları"));
    for (app, name, on, health, source) in [
        (
            AgentApp::Claude,
            "Claude",
            state.agent_sessions.0,
            state.agent_health.0,
            state.overrides.claude_sessions,
        ),
        (
            AgentApp::Codex,
            "Codex",
            state.agent_sessions.1,
            state.agent_health.1,
            state.overrides.codex_sessions,
        ),
    ] {
        let health = if on { health } else { SourceHealth::Off };
        group.switch(
            Action::AgentSessions(app),
            on,
            caption_with_source_in(name, source, lang),
            agent_state_line(health, lang),
        );
    }
    group.hint(tf(
        lang,
        "Reads only the session records on this computer.\nNo account needed, nothing is sent.",
        "Yalnız bu bilgisayardaki oturum kayıtlarını okur.\nHesap gerekmez, veri gönderilmez.",
    ));
}

fn agent_state_line(health: SourceHealth, lang: Language) -> &'static str {
    match health {
        SourceHealth::Off => tf(
            lang,
            "Shows its sessions in the island",
            "Oturumlarını adada gösterir",
        ),
        SourceHealth::Found => tf(lang, "Found on this computer", "Bu bilgisayarda bulundu"),
        SourceHealth::Missing => tf(
            lang,
            "Not found on this computer",
            "Bu bilgisayarda bulunamadı",
        ),
        SourceHealth::Unreadable => tf(
            lang,
            "The records of this version cannot be read",
            "Bu sürümün kayıtları okunamıyor",
        ),
    }
}

/// One line on what the chosen layout does.
pub fn layout_note_in(layout: TaskLayout, lang: Language) -> &'static str {
    match layout {
        TaskLayout::Bubble => tf(
            lang,
            "Music stays in the island; the task is in a bubble beside it.",
            "Müzik adada kalır, iş yanındaki baloncukta görünür.",
        ),
        TaskLayout::Shared => tf(
            lang,
            "The island shows both: music on the left, the task on the right.",
            "Ada ikisini gösterir: solda müzik, sağda iş.",
        ),
        TaskLayout::Front => tf(
            lang,
            "The task takes the island; music moves to the bubble.",
            "İş adaya geçer, müzik yandaki baloncukta görünür.",
        ),
    }
}

fn system_notifications(view: &mut View, state: &SettingsState, m: Metrics) {
    let lang = state.language;
    let shown = state.windows_notifications;
    let mut group = Group::new(
        view,
        m,
        TOP,
        tf(lang, "Windows notifications", "Windows bildirimleri"),
    );
    group.switch(
        Action::WindowsNotifications,
        shown,
        tf(lang, "Show in the island", "Adada göster").to_owned(),
        state.notification_note.unwrap_or(tf(
            lang,
            "Click one to open it. Right-click it to mute its app.",
            "Tıklayınca açılır. Sağ tıklayınca uygulamasını susturabilirsin.",
        )),
    );
    group.switch(
        Action::SuppressNativeToast,
        state.suppress_native_toast,
        tf(
            lang,
            "Hide Windows' own banners",
            "Windows'un kendi kartlarını gizle",
        )
        .to_owned(),
        if shown {
            tf(
                lang,
                "So nothing shows twice. They come back when Islora closes.",
                "Aynı bildirim iki kez çıkmaz. Islora kapanınca kartlar geri gelir.",
            )
        } else {
            tf(
                lang,
                "Only used while notifications show in the island.",
                "Yalnızca bildirimler adada gösterilirken kullanılır.",
            )
        },
    );
    group.enable_last(shown);
    group.switch(
        Action::FocusHidesNotifications,
        state.focus_hides_notifications,
        tf(
            lang,
            "Hide during Focus and Do not disturb",
            "Odak ve Rahatsız Etmeyin açıkken gizle",
        )
        .to_owned(),
        tf(
            lang,
            "Indicators such as volume and battery still show.",
            "Ses ve pil gibi göstergeler yine görünür.",
        ),
    );
    let y = group.y + 14.0;

    let mut group = Group::new(view, m, y, tf(lang, "Muted apps", "Susturulan uygulamalar"));
    let count = state.muted_app_count;
    if count == 0 {
        group.note(tf(
            lang,
            "None. Right-click a notification to mute its app.",
            "Yok. Bir bildirime sağ tıklayıp uygulamasını susturabilirsin.",
        ));
    } else {
        let muted = match (lang, count) {
            (Language::English, 1) => "1 app is muted".to_owned(),
            (Language::English, _) => format!("{count} apps are muted"),
            (Language::Turkish, _) => format!("{count} uygulama susturuldu"),
        };
        let clear = if state.confirm_action == Some(Action::ClearMutedApps) {
            tf(lang, "Confirm", "Onayla")
        } else {
            tf(lang, "Unmute all", "Listeyi temizle")
        };
        group.button(&muted, Action::ClearMutedApps, clear);
    }
}

fn general(view: &mut View, state: &SettingsState, m: Metrics) {
    let lang = state.language;
    let narrow = m.width < 540.0;
    let gap = 14.0;
    let mut group = Group::new(
        view,
        m,
        TOP,
        tf(lang, "Startup and language", "Başlangıç ve dil"),
    );
    group.switch(
        Action::Autostart,
        state.autostart,
        tf(lang, "Start with Windows", "Windows ile başlat").to_owned(),
        tf(
            lang,
            "Islora is ready as soon as you sign in.",
            "Oturum açınca Islora kendiliğinden çalışır.",
        ),
    );
    group.choices(
        tf(lang, "Language", "Dil").to_owned(),
        (43.0, narrow, true),
        Language::ALL.map(|l| (Action::Language(l), state.language == l, l.label())),
    );
    let y = group.y + gap;

    let mut group = Group::new(view, m, y, tf(lang, "Island", "Ada"));
    group.stepper(
        tf(lang, "Display", "Ekran"),
        state.monitor_label.clone(),
        (
            Action::MonitorStep { next: false },
            "‹",
            tf(lang, "Previous display", "Önceki ekran").to_owned(),
        ),
        (
            Action::MonitorStep { next: true },
            "›",
            tf(lang, "Next display", "Sonraki ekran").to_owned(),
        ),
    );
    let y = group.y + gap;

    let mut group = Group::new(view, m, y, tf(lang, "Settings window", "Ayarlar penceresi"));
    group.choices(
        tf(lang, "Theme", "Tema").to_owned(),
        (43.0, narrow, true),
        SettingsTheme::ALL.map(|theme| {
            let lbl = match theme {
                SettingsTheme::System => tf(lang, "System", "Sistem"),
                SettingsTheme::Dark => tf(lang, "Dark", "Koyu"),
                SettingsTheme::Light => tf(lang, "Light", "Açık"),
            };
            (
                Action::SettingsTheme(theme),
                state.settings_theme == theme,
                lbl,
            )
        }),
    );
}

/// The version and its updates, then everything about the settings as a whole.
fn updates(view: &mut View, state: &SettingsState, m: Metrics) {
    let lang = state.language;
    let gap = 14.0;
    let mut y = TOP;

    // Something is wrong with the settings file, which comes before the rest.
    if let Some((what, todo)) = state.config_status {
        let mut group = Group::new(view, m, y, tf(lang, "Status", "Durum"));
        let row = group.lines(what, todo, m.width - GROUP_INSET * 2.0, true);
        y = group.y + gap;
        let banner = if what.ends_with('.') {
            format!("{what} {todo}")
        } else {
            format!("{what}. {todo}")
        };
        view.status_banner = Some((banner, row));
    }

    let mut group = Group::new(view, m, y, tf(lang, "Updates", "Güncelleme"));
    let (caption, newer) = update_caption(state.update, lang);
    let main = if matches!(state.update, UpdateStatus::Available(_)) {
        (Action::InstallUpdate, tf(lang, "Update", "Güncelle"), None)
    } else {
        (
            Action::CheckForUpdate,
            tf(lang, "Check for updates", "Güncellemeleri denetle"),
            None,
        )
    };
    let notes = (
        Action::UpdateNotes,
        tf(lang, "Release notes", "Sürüm notları"),
        None,
    );
    let buttons = [main, notes];
    group.buttons(
        &format!("Islora {}", env!("CARGO_PKG_VERSION")),
        &caption,
        if newer { &buttons } else { &buttons[..1] },
    );
    group.switch(
        Action::UpdateCheck,
        state.update_check,
        tf(
            lang,
            "Tell me about new versions",
            "Yeni sürümleri haber ver",
        )
        .to_owned(),
        tf(
            lang,
            "Checks once a day. Nothing is installed without you.",
            "Günde bir kez bakar. Sen istemeden bir şey kurulmaz.",
        ),
    );
    let y = group.y + gap;

    let mut group = Group::new(view, m, y, tf(lang, "Backup", "Yedek"));
    group.buttons(
        tf(lang, "Settings backup", "Ayarların yedeği"),
        tf(
            lang,
            "Without calendar address, display and startup.",
            "Takvim adresi, ekran ve başlangıç hariç.",
        ),
        &[
            (
                Action::ExportBackup,
                tf(lang, "Export", "Dışa aktar"),
                Some(tf(lang, "Export backup", "Yedeği dışa aktar")),
            ),
            (
                Action::ImportBackup,
                tf(lang, "Import", "İçe aktar"),
                Some(tf(lang, "Import backup", "Yedekten içe aktar")),
            ),
        ],
    );
    if let Some(summary) = &state.import_preview {
        group.note(summary);
        group.buttons(
            tf(lang, "Import these settings?", "Bu ayarlar alınsın mı?"),
            "",
            &[
                (
                    Action::ConfirmImport,
                    tf(lang, "Import", "İçe aktar"),
                    Some(tf(lang, "Confirm import", "İçe aktarmayı onayla")),
                ),
                (
                    Action::CancelImport,
                    tf(lang, "Cancel", "Vazgeç"),
                    Some(tf(lang, "Cancel import", "İçe aktarmaktan vazgeç")),
                ),
            ],
        );
    } else if let Some(note) = &state.backup_note {
        group.note(note);
    }
    let y = group.y + gap;

    let mut group = Group::new(view, m, y, tf(lang, "Settings", "Ayarlar"));
    let health = match state.health {
        HealthState::Healthy => tf(lang, "Status: healthy", "Durum: sağlıklı"),
        HealthState::Limited => tf(lang, "Status: limited", "Durum: kısıtlı"),
        HealthState::ReadOnly => tf(lang, "Status: read-only", "Durum: salt okunur"),
        HealthState::NotReady => tf(lang, "Status: not ready", "Durum: hazır değil"),
        HealthState::RecoveryRequired => {
            tf(lang, "Status: recovery required", "Durum: kurtarma gerekli")
        }
    };
    group.buttons(
        tf(lang, "Settings file", "Ayar dosyası"),
        health,
        &[(
            Action::EditFile,
            tf(lang, "Open", "Aç"),
            Some(tf(lang, "Open settings file", "Ayar dosyasını aç")),
        )],
    );
    group.buttons(
        tf(
            lang,
            "Reload calendar & settings",
            "Takvimi ve ayarları yenile",
        ),
        tf(
            lang,
            "After a change in the file.",
            "Dosyada değişiklik yaptıysan.",
        ),
        &[(
            Action::Reload,
            tf(lang, "Reload", "Yenile"),
            Some(tf(
                lang,
                "Reload calendar & settings",
                "Takvimi ve ayarları yenile",
            )),
        )],
    );
    let (reset, spoken) = if state.confirm_action == Some(Action::ResetAll) {
        (
            tf(lang, "Confirm", "Onayla"),
            tf(lang, "Confirm reset all", "Tümünü sıfırla (onayla)"),
        )
    } else {
        (
            tf(lang, "Reset", "Sıfırla"),
            tf(lang, "Reset all settings", "Tüm ayarları sıfırla"),
        )
    };
    group.buttons(
        tf(lang, "Reset all settings", "Tüm ayarları sıfırla"),
        tf(
            lang,
            "Your calendar address stays.",
            "Takvim adresin kalır.",
        ),
        &[(Action::ResetAll, reset, Some(spoken))],
    );
    let y = group.y + gap;

    let mut group = Group::new(view, m, y, "Islora");
    let (demo, spoken) = if state.demo_running {
        (
            tf(lang, "Stop", "Durdur"),
            tf(lang, "Stop demo", "Demoyu durdur"),
        )
    } else {
        (
            tf(lang, "Start", "Başlat"),
            tf(lang, "Start demo", "Demoyu başlat"),
        )
    };
    group.buttons(
        "Demo",
        tf(
            lang,
            "Shows what the island can do.",
            "Adanın neler yapabildiğini gösterir.",
        ),
        &[(Action::Demo, demo, Some(spoken))],
    );
    group.buttons(
        tf(lang, "Quit Islora", "Islora'dan çık"),
        "",
        &[(
            Action::Quit,
            tf(lang, "Quit", "Çık"),
            Some(tf(lang, "Quit Islora", "Islora'dan çık")),
        )],
    );
}

/// Where the update stands, and whether there is a newer version to read about.
fn update_caption(status: UpdateStatus, lang: Language) -> (String, bool) {
    match status {
        UpdateStatus::Idle => (String::new(), false),
        UpdateStatus::Checking => (tf(lang, "Checking…", "Denetleniyor…").to_owned(), false),
        UpdateStatus::UpToDate => (tf(lang, "Up to date", "Güncelsin").to_owned(), false),
        UpdateStatus::Available(version) => (
            match lang {
                Language::English => format!("{version} is available"),
                Language::Turkish => format!("{version} hazır"),
            },
            true,
        ),
        UpdateStatus::Downloading(_) => (tf(lang, "Downloading…", "İndiriliyor…").to_owned(), true),
        UpdateStatus::Failed => (
            tf(lang, "Could not check", "Denetlenemedi").to_owned(),
            false,
        ),
        UpdateStatus::NotWritable(_) => (
            tf(lang, "The folder is not writable", "Klasöre yazılamıyor").to_owned(),
            true,
        ),
    }
}

/// The next of the times Quick Controls can close after. They go round, with
/// "never" between the longest and the shortest.
pub fn stepped_timeout(seconds: u64, next: bool) -> u64 {
    let choices = island_core::config::QUICK_TIMEOUTS;
    let current = choices
        .iter()
        .position(|value| *value == seconds)
        .unwrap_or(2);
    let step = if next { 1 } else { choices.len() - 1 };
    choices[(current + step) % choices.len()]
}

/// The next duration in that direction, always on a whole step.
pub fn stepped_preset(minutes: u64, longer: bool) -> u64 {
    let steps = minutes / PRESET_STEP;
    let next = if longer {
        steps + 1
    } else if minutes.is_multiple_of(PRESET_STEP) {
        steps.saturating_sub(1)
    } else {
        steps
    };
    (next * PRESET_STEP).clamp(PRESET_STEP, LONGEST_PRESET)
}

/// The list with that notice switched over, kept in the order it was in.
pub fn toggled_notice(off: &[String], name: &str) -> Vec<String> {
    if off.iter().any(|entry| entry == name) {
        off.iter().filter(|entry| *entry != name).cloned().collect()
    } else {
        off.iter().cloned().chain([name.to_owned()]).collect()
    }
}

/// Whether this can be a calendar address. Blank clears the setting.
pub fn is_calendar_address(text: &str) -> bool {
    text.is_empty()
        || ["https://", "http://", "webcal://"]
            .iter()
            .any(|scheme| text.starts_with(scheme))
            && !text.contains(|c: char| c == '"' || c.is_whitespace() || c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(page: Page) -> SettingsState {
        SettingsState {
            page,
            settings_theme: SettingsTheme::System,
            material: Material::Black,
            preview_material: None,
            liquid_look: LiquidLook::Clear,
            preferences: PresentationPreferences::default(),
            style: IslandStyle::Island,
            layout: TaskLayout::Bubble,
            progress: ProgressStyle::Ring,
            monitor_label: "Ekran 1 · Birincil".into(),
            sound_wave: true,
            album_artwork_color: false,
            artwork_accent: None,
            airpods_ear_pause: true,
            agent_sessions: (false, false),
            agent_health: (SourceHealth::Off, SourceHealth::Off),
            reduced_motion: false,
            visible_idle: false,
            suppress_native_osd: false,
            native_osd_status: None,
            fullscreen_levels: true,
            quick_timeout: 8,
            battery_saver: false,
            wave_style: WaveStyle::Normal,
            wave_shape: WaveShape::FluidWave,
            wave_pattern: WavePattern::Drift,
            notices_off: Vec::new(),
            windows_notifications: false,
            suppress_native_toast: false,
            focus_hides_notifications: true,
            muted_app_count: 1,
            presets: [5, 15, 25, 45],
            mode: StartMode::Focus,
            autostart: false,
            language: Language::Turkish,
            demo_running: false,
            calendar_note: Some("Kaydedildi"),
            notification_note: None,
            confirm_action: None,
            overrides: OverrideBadges::default(),
            search_query: String::new(),
            health: HealthState::Healthy,
            backup_note: None,
            import_preview: Some("3 eklenecek, 1 değişecek, 2 aynı".to_owned()),
            config_status: Some(("Durum", "Öneri")),
            update_check: true,
            update: UpdateStatus::Idle,
        }
    }

    const NEWER: Version = Version {
        major: 9,
        minor: 8,
        patch: 7,
    };

    const EVERY_UPDATE_STATUS: [UpdateStatus; 7] = [
        UpdateStatus::Idle,
        UpdateStatus::Checking,
        UpdateStatus::UpToDate,
        UpdateStatus::Available(NEWER),
        UpdateStatus::Downloading(NEWER),
        UpdateStatus::Failed,
        UpdateStatus::NotWritable(NEWER),
    ];

    #[test]
    fn the_page_shows_the_update_controls_for_each_status() {
        use Action::{CheckForUpdate, InstallUpdate};
        for (status, button, caption, notes) in [
            (UpdateStatus::Idle, CheckForUpdate, None, false),
            (
                UpdateStatus::Checking,
                CheckForUpdate,
                Some("Denetleniyor…"),
                false,
            ),
            (
                UpdateStatus::UpToDate,
                CheckForUpdate,
                Some("Güncelsin"),
                false,
            ),
            (
                UpdateStatus::Available(NEWER),
                InstallUpdate,
                Some("9.8.7 hazır"),
                true,
            ),
            (
                UpdateStatus::Downloading(NEWER),
                CheckForUpdate,
                Some("İndiriliyor…"),
                true,
            ),
            (
                UpdateStatus::Failed,
                CheckForUpdate,
                Some("Denetlenemedi"),
                false,
            ),
            (
                UpdateStatus::NotWritable(NEWER),
                CheckForUpdate,
                Some("Klasöre yazılamıyor"),
                true,
            ),
        ] {
            let mut current = state(Page::Updates);
            current.update = status;
            let view = view(&current);
            let label_of = |action| {
                view.controls
                    .iter()
                    .find(|control| control.action == action)
                    .map(|control| control.spoken.as_deref().unwrap_or(&control.label))
            };
            let other = if button == InstallUpdate {
                CheckForUpdate
            } else {
                InstallUpdate
            };
            let expected = if button == InstallUpdate {
                "Güncelle"
            } else {
                "Güncellemeleri denetle"
            };
            assert_eq!(label_of(button), Some(expected), "{status:?}");
            assert_eq!(label_of(other), None, "{status:?}");
            assert_eq!(
                label_of(Action::UpdateNotes),
                notes.then_some("Sürüm notları"),
                "{status:?}"
            );
            let texts: Vec<&str> = [
                "Denetleniyor…",
                "Güncelsin",
                "9.8.7 hazır",
                "İndiriliyor…",
                "Denetlenemedi",
                "Klasöre yazılamıyor",
            ]
            .into_iter()
            .filter(|text| view.labels.iter().any(|label| label.text == *text))
            .collect();
            assert_eq!(texts, Vec::from_iter(caption), "{status:?}");
        }
    }

    #[test]
    fn the_update_switch_reflects_the_setting_in_both_languages() {
        for (on, language, text) in [
            (true, Language::Turkish, "Yeni sürümleri haber ver"),
            (false, Language::English, "Tell me about new versions"),
        ] {
            let mut current = state(Page::Updates);
            current.update_check = on;
            current.language = language;
            let view = view(&current);
            let switch = view
                .controls
                .iter()
                .find(|control| control.action == Action::UpdateCheck)
                .unwrap();
            assert_eq!(switch.look, Look::Switch { on });
            assert_eq!(switch.label, text);
        }
    }

    #[test]
    fn the_update_page_holds_together_with_the_longest_status_lines() {
        use crate::config_notice::ConfigStatus;
        let longest = [
            ConfigStatus::MigrationFailed,
            ConfigStatus::Legacy,
            ConfigStatus::Recovery,
            ConfigStatus::ReadOnly,
            ConfigStatus::RestartNeeded,
        ]
        .map(|status| status.lines(Language::Turkish));
        for lines in longest {
            for update in EVERY_UPDATE_STATUS {
                for (preview, note) in [(true, false), (false, true), (false, false)] {
                    let mut current = state(Page::Updates);
                    current.config_status = Some(lines);
                    current.update = update;
                    current.import_preview = preview.then(|| "3 eklenecek".to_owned());
                    current.backup_note = note.then(|| "Yedek içe aktarıldı.".to_owned());
                    let view = view_in(&current, MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT);
                    let mut rects: Vec<Rect> =
                        view.controls.iter().map(|control| control.bounds).collect();
                    rects.extend(view.labels.iter().map(|label| label.bounds));
                    for (index, rect) in rects.iter().enumerate() {
                        assert!(
                            rect.x >= 0.0 && rect.x + rect.width <= MIN_WINDOW_WIDTH,
                            "{update:?} {rect:?}"
                        );
                        assert!(
                            rect.y >= 0.0
                                && rect.y + rect.height <= MIN_WINDOW_HEIGHT + view.body.max,
                            "{update:?} {rect:?}"
                        );
                        for other in &rects[index + 1..] {
                            assert!(!overlaps(*rect, *other), "{update:?} {rect:?} {other:?}");
                        }
                    }
                }
            }
        }
    }

    fn overlaps(a: Rect, b: Rect) -> bool {
        a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
    }

    #[test]
    fn general_shows_config_status_lines() {
        let mut current = state(Page::Updates);
        current.config_status = Some(("Birinci satır", "İkinci satır"));
        let view = view(&current);
        let first = view
            .labels
            .iter()
            .find(|label| label.text == "Birinci satır")
            .unwrap();
        let second = view
            .labels
            .iter()
            .find(|label| label.text == "İkinci satır")
            .unwrap();
        let version = view
            .labels
            .iter()
            .find(|label| label.text.starts_with("Islora "))
            .unwrap();
        assert!(first.bold);
        assert!(!second.bold);
        for label in [first, second] {
            let r = label.bounds;
            assert!(r.x >= 0.0 && r.x + r.width <= WINDOW_WIDTH);
            assert!(r.y >= 0.0 && r.y + r.height <= WINDOW_HEIGHT);
            assert!(
                view.controls
                    .iter()
                    .all(|control| !overlaps(r, control.bounds))
            );
            assert!(!overlaps(r, version.bounds));
        }
        assert!(!overlaps(first.bounds, second.bounds));
        assert!(first.bounds.y + first.bounds.height <= second.bounds.y);
        assert!(second.bounds.y + second.bounds.height <= version.bounds.y);
    }

    #[test]
    fn config_status_keeps_focus_order() {
        let mut current = state(Page::Updates);
        let without = view(&current).focus_order(Page::Updates);
        current.config_status = Some(("Birinci satır", "İkinci satır"));
        assert_eq!(view(&current).focus_order(Page::Updates), without);
    }

    #[test]
    fn config_status_lines_fit() {
        use crate::config_notice::ConfigStatus;
        for status in [
            ConfigStatus::MigrationFailed,
            ConfigStatus::Legacy,
            ConfigStatus::Recovery,
            ConfigStatus::ReadOnly,
            ConfigStatus::RestartNeeded,
        ] {
            let mut current = state(Page::Updates);
            let (what, todo) = status.lines(Language::Turkish);
            current.config_status = Some((what, todo));
            let view = view(&current);
            for text in [what, todo] {
                let r = view
                    .labels
                    .iter()
                    .find(|label| label.text == text)
                    .unwrap()
                    .bounds;
                assert!(r.x >= 0.0 && r.x + r.width <= WINDOW_WIDTH);
            }
        }
    }

    #[test]
    fn every_page_stays_inside_the_window_without_overlaps_at_default_and_compact_sizes() {
        for (width, height) in [
            (WINDOW_WIDTH, WINDOW_HEIGHT),
            (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT),
            (1080.0, 720.0),
        ] {
            for page in Page::ALL {
                let view = view_in(&state(page), width, height);
                assert_eq!(view.sidebar_compact, width < SIDEBAR_COLLAPSE_WIDTH);
                let mut rects: Vec<Rect> =
                    view.controls.iter().map(|control| control.bounds).collect();
                rects.extend(view.labels.iter().map(|label| label.bounds));
                if let Some(preview) = view.preview {
                    rects.push(preview);
                }
                if let Some(address) = view.address_field {
                    rects.push(address);
                }
                if let Some(search) = view.search_field {
                    rects.push(search);
                }
                for (index, rect) in rects.iter().enumerate() {
                    assert!(
                        rect.x >= 0.0 && rect.x + rect.width <= width,
                        "{page:?} ({width}x{height}) {rect:?}"
                    );
                    assert!(
                        rect.y >= 0.0 && rect.y + rect.height <= height + view.body.max,
                        "{page:?} ({width}x{height}) {rect:?}"
                    );
                    for other in &rects[index + 1..] {
                        assert!(
                            !overlaps(*rect, *other),
                            "{page:?} ({width}x{height}) {rect:?} {other:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn liquid_look_row_only_takes_space_on_liquid_in_both_languages() {
        for (language, caption, clear, vivid) in [
            (Language::English, "Buttons", "Clear", "Vivid"),
            (
                Language::Turkish,
                "D\u{fc}\u{11f}meler",
                "Berrak",
                "Canl\u{131}",
            ),
        ] {
            let mut current = state(Page::Appearance);
            current.language = language;
            current.liquid_look = LiquidLook::Vivid;
            let style = Action::Style(IslandStyle::Island);
            let liquid = Action::Material(Material::Liquid);
            for (width, height) in [
                (WINDOW_WIDTH, WINDOW_HEIGHT),
                (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT),
            ] {
                current.material = Material::Liquid;
                let shown = view_in(&current, width, height);
                assert!(shown.labels.iter().any(|label| label.text == caption));
                let surface_y = shown.bounds_of(liquid).unwrap().y;
                let style_y = shown.bounds_of(style).unwrap().y;
                for (look, title) in [(LiquidLook::Clear, clear), (LiquidLook::Vivid, vivid)] {
                    let control = shown
                        .controls
                        .iter()
                        .find(|control| control.action == Action::LiquidLook(look))
                        .unwrap();
                    assert_eq!(control.label, title);
                    assert_eq!(
                        control.look,
                        Look::Choice {
                            selected: look == LiquidLook::Vivid
                        }
                    );
                    assert!(surface_y < control.bounds.y && control.bounds.y < style_y);
                }

                for material in [Material::Black, Material::Glass] {
                    current.material = material;
                    let hidden = view_in(&current, width, height);
                    assert!(!hidden.labels.iter().any(|label| label.text == caption));
                    assert_eq!(hidden.bounds_of(style).unwrap().y, surface_y + 43.0);
                    assert_eq!(style_y, hidden.bounds_of(style).unwrap().y + 43.0);
                }

                for material in [Material::Black, Material::Glass, Material::Liquid] {
                    current.material = material;
                    let view = view_in(&current, width, height);
                    assert_eq!(view.body.max, 0.0);
                    let mut rects: Vec<_> = view
                        .controls
                        .iter()
                        .map(|control| control.bounds)
                        .chain(view.labels.iter().map(|label| label.bounds))
                        .collect();
                    rects.extend(view.preview);
                    for (index, rect) in rects.iter().enumerate() {
                        assert!(rect.x >= 0.0 && rect.x + rect.width <= width);
                        assert!(rect.y >= 0.0 && rect.y + rect.height <= height);
                        assert!(
                            rects[index + 1..]
                                .iter()
                                .all(|other| !overlaps(*rect, *other))
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn liquid_look_search_and_tab_order_follow_the_surface() {
        let mut current = state(Page::Appearance);
        let clear = Focus::Control(Action::LiquidLook(LiquidLook::Clear));
        let vivid = Focus::Control(Action::LiquidLook(LiquidLook::Vivid));
        let liquid = Focus::Control(Action::Material(Material::Liquid));
        let shape = Focus::Control(Action::Style(IslandStyle::Island));

        for material in [Material::Black, Material::Glass, Material::Liquid] {
            current.material = material;
            let view = view(&current);
            let order = view.focus_order(current.page);
            let after_surface = order.iter().position(|focus| *focus == liquid).unwrap() + 1;
            if material == Material::Liquid {
                assert_eq!(
                    &order[after_surface..after_surface + 3],
                    &[clear, vivid, shape]
                );
                assert_eq!(view.focus_for_key("liquid_look"), Some(clear));
            } else {
                assert!(!order.contains(&clear) && !order.contains(&vivid));
                assert_eq!(order[after_surface], shape);
                assert_eq!(
                    view.focus_for_key("liquid_look"),
                    view.focus_for_key("material")
                );
            }
        }
    }

    #[test]
    fn the_sidebar_opens_every_page_from_every_page() {
        for from in Page::ALL {
            let view = view(&state(from));
            for to in Page::ALL {
                let tab = view
                    .controls
                    .iter()
                    .find(|control| control.action == Action::Open(to))
                    .unwrap();
                assert_eq!(
                    tab.look,
                    Look::Tab {
                        selected: to == from,
                        compact: false,
                        icon: to.icon(),
                    }
                );
                let (x, y) = (tab.bounds.x + 5.0, tab.bounds.y + 5.0);
                assert_eq!(view.action_at(x, y), Some(Action::Open(to)));
            }
        }
    }

    #[test]
    fn tab_walks_the_pages_then_the_page_and_comes_round() {
        let current = state(Page::Appearance);
        let view = view(&current);
        let first = view.step_focus(current.page, None, true);
        assert_eq!(first, Some(Focus::Search));
        let order = view.focus_order(current.page);
        assert_eq!(order[1], Focus::Control(Action::Open(Page::ALL[0])));
        assert_eq!(
            order[1 + Page::ALL.len()],
            Focus::Control(Action::Material(Material::Black))
        );
        let last = *order.last().unwrap();
        assert_eq!(view.step_focus(current.page, Some(last), true), first);
        assert_eq!(view.step_focus(current.page, first, false), Some(last));
        assert_eq!(view.step_focus(current.page, None, false), Some(last));
    }

    #[test]
    fn search_view_ranks_results_and_fits_without_overlaps() {
        let mut current = state(Page::Appearance);
        current.search_query = "dalga".to_owned();
        let v = view(&current);
        assert!(v.preview.is_none());
        assert!(v.controls.iter().any(|c| c.action == Action::ClearSearch));
        assert!(v.controls.iter().any(|c| matches!(
            c.action,
            Action::SearchJump {
                section: Section::MusicPlayer,
                ..
            }
        )));
        // Ensure Tab traversal visits every control in search view without looping on duplicate sections.
        let order = v.focus_order(current.page);
        let mut cursor = v.step_focus(current.page, None, true);
        let mut visited = Vec::new();
        for _ in 0..order.len() {
            visited.push(cursor.unwrap());
            cursor = v.step_focus(current.page, cursor, true);
        }
        assert_eq!(visited, order);
        assert_eq!(cursor, Some(order[0]));
        let mut rects: Vec<Rect> = v.controls.iter().map(|c| c.bounds).collect();
        rects.extend(v.labels.iter().map(|l| l.bounds));
        if let Some(search) = v.search_field {
            rects.push(search);
        }
        for (i, a) in rects.iter().enumerate() {
            assert!(a.x >= 0.0 && a.x + a.width <= WINDOW_WIDTH);
            assert!(a.y >= 0.0 && a.y + a.height <= WINDOW_HEIGHT);
            for b in &rects[i + 1..] {
                assert!(!overlaps(*a, *b), "{a:?} {b:?}");
            }
        }
    }

    fn agent_row(view: &View, app: AgentApp) -> &Control {
        view.controls
            .iter()
            .find(|row| row.action == Action::AgentSessions(app))
            .unwrap()
    }

    #[test]
    fn agent_sessions_are_off_at_first() {
        let view = view(&state(Page::Activities));
        for (key, app) in [
            ("claude_sessions", AgentApp::Claude),
            ("codex_sessions", AgentApp::Codex),
        ] {
            assert_eq!(
                view.focus_for_key(key),
                Some(Focus::Control(Action::AgentSessions(app)))
            );
            assert_eq!(agent_row(&view, app).look, Look::Switch { on: false });
        }
    }

    #[test]
    fn the_state_line_says_what_was_found() {
        for (health, english, turkish) in [
            (
                SourceHealth::Off,
                "Shows its sessions in the island",
                "Oturumlarını adada gösterir",
            ),
            (
                SourceHealth::Found,
                "Found on this computer",
                "Bu bilgisayarda bulundu",
            ),
            (
                SourceHealth::Missing,
                "Not found on this computer",
                "Bu bilgisayarda bulunamadı",
            ),
            (
                SourceHealth::Unreadable,
                "The records of this version cannot be read",
                "Bu sürümün kayıtları okunamıyor",
            ),
        ] {
            for (language, expected) in [(Language::English, english), (Language::Turkish, turkish)]
            {
                let mut current = state(Page::Activities);
                current.language = language;
                current.agent_sessions = (health != SourceHealth::Off, health != SourceHealth::Off);
                current.agent_health = (health, health);
                let view = view(&current);
                for app in [AgentApp::Claude, AgentApp::Codex] {
                    let row = agent_row(&view, app);
                    assert_eq!(
                        row.look,
                        Look::Switch {
                            on: health != SourceHealth::Off
                        }
                    );
                    assert_eq!(row.detail.as_deref(), Some(expected));
                }
            }
        }
    }

    #[test]
    fn resetting_the_page_turns_them_off() {
        use island_core::settings::{Settings, reset_all, reset_feature};

        let text = "config_version = \"2\"\nclaude_sessions = \"on\"\ncodex_sessions = \"on\"\n";
        for reset in [
            reset_feature(text, Page::Activities.feature()),
            reset_all(text),
        ] {
            let activities = Settings::read(&reset).activities;
            let mut current = state(Page::Activities);
            current.agent_sessions = (activities.claude_sessions(), activities.codex_sessions());
            let view = view(&current);
            for app in [AgentApp::Claude, AgentApp::Codex] {
                assert_eq!(agent_row(&view, app).look, Look::Switch { on: false });
            }
        }
    }

    #[test]
    fn the_address_box_comes_before_its_save_button_on_activities() {
        let current = state(Page::Activities);
        let order = view(&current).focus_order(current.page);
        let address = order
            .iter()
            .position(|focus| *focus == Focus::Address)
            .unwrap();
        assert_eq!(order[address + 1], Focus::Control(Action::SaveCalendar));
        assert!(
            !view(&state(Page::General))
                .focus_order(Page::General)
                .contains(&Focus::Address)
        );
    }

    #[test]
    fn a_click_on_nothing_does_nothing() {
        let view = view(&state(Page::Appearance));
        let preview = view.preview.unwrap();
        assert_eq!(view.action_at(preview.x + 5.0, preview.y + 5.0), None);
        assert_eq!(view.action_at(-1.0, -1.0), None);
    }

    #[test]
    fn the_music_page_shows_whether_earbuds_pause_the_music() {
        for on in [true, false] {
            let mut current = state(Page::MusicPlayer);
            current.airpods_ear_pause = on;
            let view = view(&current);
            let control = view
                .controls
                .iter()
                .find(|control| control.action == Action::AirPodsEarPause)
                .unwrap();
            assert_eq!(control.look, Look::Switch { on });
        }
    }

    #[test]
    fn wave_choices_only_count_while_the_wave_is_shown() {
        let choices = [
            Action::WaveShape(WaveShape::PulseDots),
            Action::WavePattern(WavePattern::Ripple),
            Action::WaveStyle(WaveStyle::Calm),
        ];
        for shown in [true, false] {
            let mut current = state(Page::MusicPlayer);
            current.sound_wave = shown;
            current.wave_shape = WaveShape::PulseDots;
            for (width, height) in [
                (WINDOW_WIDTH, WINDOW_HEIGHT),
                (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT),
            ] {
                let view = view_in(&current, width, height);
                let order = view.focus_order(Page::MusicPlayer);
                for action in choices {
                    let at = view.bounds_of(action).unwrap();
                    let clicked = view.action_at(at.x + 5.0, at.y + 5.0);
                    assert_eq!(clicked, shown.then_some(action));
                    assert_eq!(order.contains(&Focus::Control(action)), shown);
                }
                // What was chosen still shows, and the switch says why it rests.
                let find = |action| view.controls.iter().find(|c| c.action == action).unwrap();
                assert_eq!(find(choices[0]).look, Look::Choice { selected: true });
                let why = find(Action::SoundWave).detail.as_deref().unwrap();
                assert_eq!(why.contains("kullanılmaz"), !shown);
                assert!(order.contains(&Focus::Control(Action::SoundWave)));
            }
        }
    }

    /// The music page in a window too low for it, which the real one never is.
    fn scrolled(offset: f32) -> View {
        let mut view = view_in(&state(Page::MusicPlayer), WINDOW_WIDTH, WINDOW_HEIGHT);
        let (controls, labels) = (view.body.controls.start, view.body.labels.start);
        // The button in the title row does not belong to the page.
        let reset = view.controls.pop().unwrap();
        let area = Rect {
            height: 200.0,
            ..view.body.area
        };
        view.scroll_from(controls, labels, area, offset);
        view.controls.push(reset);
        view
    }

    #[test]
    fn no_page_scrolls_while_it_fits() {
        for (width, height) in [
            (WINDOW_WIDTH, WINDOW_HEIGHT),
            (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT),
        ] {
            let long = [Page::SystemIndicators, Page::Activities, Page::Updates];
            for page in Page::ALL.into_iter().filter(|page| !long.contains(page)) {
                let view = view_scrolled(&state(page), width, height, 500.0);
                assert_eq!(view.body.max, 0.0, "{page:?} {width}x{height}");
                assert_eq!(view, view_in(&state(page), width, height));
                assert_eq!(view.body.thumb(), None);
            }
        }
    }

    #[test]
    fn scrolling_moves_the_page_but_not_the_title_row() {
        let top = scrolled(0.0);
        assert!(top.body.max > 100.0);
        let down = scrolled(100.0);
        for (index, (a, b)) in top.controls.iter().zip(&down.controls).enumerate() {
            let by = if top.body.controls.contains(&index) {
                100.0
            } else {
                0.0
            };
            assert_eq!(a.bounds.y - by, b.bounds.y, "{:?}", a.action);
        }
        assert_eq!(top.cards[0].y - 100.0, down.cards[0].y);
        assert_eq!(top.preview.unwrap().y - 100.0, down.preview.unwrap().y);
        // It ends at both ends.
        assert_eq!(scrolled(-50.0), top);
        assert_eq!(scrolled(9_999.0).body.offset, top.body.max);
        let last = scrolled(9_999.0);
        let area = last.body.area;
        let ear = last.bounds_of(Action::AirPodsEarPause).unwrap();
        assert!(ear.y + ear.height <= area.y + area.height);
    }

    #[test]
    fn what_is_scrolled_away_cannot_be_clicked() {
        let view = scrolled(150.0);
        let area = view.body.area;
        for (index, control) in view.controls.iter().enumerate() {
            let r = control.bounds;
            if !view.body.controls.contains(&index) {
                assert_eq!(view.visible(index), Some(r));
                continue;
            }
            let outside = r.y + r.height <= area.y || r.y >= area.y + area.height;
            let visible = view.visible(index);
            assert_eq!(visible.is_none(), outside);
            if let Some(part) = visible {
                assert!(part.y >= area.y && part.y + part.height <= area.y + area.height);
            }
            for y in [r.y + 1.0, r.y + r.height - 1.0] {
                let seen = y >= area.y && y < area.y + area.height;
                let hit = view.action_at(r.x + 5.0, y);
                assert_eq!(hit == Some(control.action), seen, "{:?}", control.action);
            }
        }
    }

    #[test]
    fn the_keyboard_never_goes_where_it_cannot_be_seen() {
        let mut offset = 0.0;
        let order = scrolled(0.0).focus_order(Page::MusicPlayer);
        for focus in order.iter().chain(order.iter().rev()) {
            offset = scrolled(offset).offset_for(*focus);
            let view = scrolled(offset);
            let Focus::Control(action) = focus else {
                continue;
            };
            let index = view
                .controls
                .iter()
                .position(|c| c.action == *action)
                .unwrap();
            if view.body.controls.contains(&index) {
                let (r, area) = (view.controls[index].bounds, view.body.area);
                assert!(
                    r.y >= area.y && r.y + r.height <= area.y + area.height,
                    "{action:?}"
                );
            }
        }
    }

    #[test]
    fn the_scroll_bar_can_be_dragged_from_end_to_end() {
        let top = scrolled(0.0).body;
        let thumb = top.thumb().unwrap();
        assert!(top.grabs(thumb.x, thumb.y + 2.0));
        assert!(!top.grabs(thumb.x - 40.0, thumb.y + 2.0));
        let end = scrolled(9_999.0).body;
        let travel = end.thumb().unwrap().y - thumb.y;
        assert!((top.dragged(0.0, travel) - top.max).abs() < 0.01);
        assert_eq!(top.dragged(0.0, 9_999.0), top.max);
        assert_eq!(end.dragged(end.max, -9_999.0), 0.0);
    }

    #[test]
    fn every_row_is_inside_a_card() {
        let pages = [
            (Page::MusicPlayer, 3),
            (Page::SystemIndicators, 4),
            (Page::SystemNotifications, 2),
            (Page::General, 3),
            (Page::Appearance, 2),
            (Page::Activities, 5),
            // The test state has a problem to show.
            (Page::Updates, 5),
        ];
        for ((page, cards), (width, height)) in pages.into_iter().flat_map(|page| {
            [
                (page, (WINDOW_WIDTH, WINDOW_HEIGHT)),
                (page, (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
            ]
        }) {
            let view = view_in(&state(page), width, height);
            assert_eq!(view.cards.len(), cards);
            for control in &view.controls[view.body.controls.clone()] {
                let r = control.bounds;
                assert!(
                    view.cards.iter().any(|card| r.x >= card.x
                        && r.y >= card.y
                        && r.x + r.width <= card.x + card.width
                        && r.y + r.height <= card.y + card.height),
                    "{:?} at {width}x{height}",
                    control.action
                );
            }
        }
    }

    #[test]
    fn appearance_and_music_and_indicators_show_effective_choices() {
        let mut current = state(Page::General);
        current.material = Material::Glass;
        current.style = IslandStyle::Notch;
        current.settings_theme = SettingsTheme::Light;
        let v = view(&current);
        assert_eq!(
            v.controls
                .iter()
                .find(|c| c.action == Action::SettingsTheme(SettingsTheme::Light))
                .unwrap()
                .look,
            Look::Choice { selected: true }
        );

        let mut music = state(Page::MusicPlayer);
        music.sound_wave = false;
        music.wave_style = WaveStyle::Calm;
        let mv = view(&music);
        assert_eq!(
            mv.controls
                .iter()
                .find(|c| c.action == Action::SoundWave)
                .unwrap()
                .look,
            Look::Switch { on: false }
        );
        assert_eq!(
            mv.controls
                .iter()
                .find(|c| c.action == Action::WaveStyle(WaveStyle::Calm))
                .unwrap()
                .look,
            Look::Choice { selected: true }
        );

        let mut ind = state(Page::SystemIndicators);
        ind.suppress_native_osd = true;
        let iv = view(&ind);
        assert_eq!(
            iv.controls
                .iter()
                .find(|c| c.action == Action::SuppressNativeOsd)
                .unwrap()
                .look,
            Look::Switch { on: true }
        );
    }

    #[test]
    fn feature_appearance_choices_are_selectable_and_keyboard_reachable() {
        for page in [Page::SystemIndicators, Page::MusicPlayer] {
            let current = state(page);
            let view = view(&current);
            let actions: Vec<Action> = match page {
                Page::SystemIndicators => IndicatorStyle::ALL
                    .into_iter()
                    .map(Action::IndicatorStyle)
                    .collect(),
                _ => MediaLayout::ALL
                    .into_iter()
                    .map(Action::MediaLayout)
                    .collect(),
            };
            for action in actions {
                let bounds = view.bounds_of(action).unwrap();
                assert_eq!(
                    view.action_at(
                        bounds.x + bounds.width / 2.0,
                        bounds.y + bounds.height / 2.0
                    ),
                    Some(action)
                );
                assert!(view.focus_order(page).contains(&Focus::Control(action)));
            }
        }
    }

    #[test]
    fn a_turned_off_notice_shows_as_off() {
        let mut current = state(Page::SystemIndicators);
        current.notices_off = vec![
            "wifi".to_owned(),
            "volume".to_owned(),
            "brightness".to_owned(),
        ];
        let view = view(&current);
        let wifi = NOTICES
            .iter()
            .position(|(setting, _)| *setting == "wifi")
            .unwrap();
        let volume = NOTICES
            .iter()
            .position(|(setting, _)| *setting == "volume")
            .unwrap();
        let brightness = NOTICES
            .iter()
            .position(|(setting, _)| *setting == "brightness")
            .unwrap();
        let switches =
            view.controls
                .iter()
                .filter_map(|control| match (control.action, control.look) {
                    (Action::Notice(index), Look::Switch { on }) => Some((index, on)),
                    _ => None,
                });
        for (index, on) in switches {
            assert_eq!(on, index != wifi && index != volume && index != brightness);
        }
    }

    #[test]
    fn the_indicators_page_has_every_notice_once() {
        assert_eq!(NOTICES.len() % NOTICES_PER_GROUP, 0);
        let view = view(&state(Page::SystemIndicators));
        for (index, (setting, _)) in NOTICES.iter().enumerate() {
            let shown = view
                .controls
                .iter()
                .filter(|control| control.action == Action::Notice(index));
            assert_eq!(shown.count(), 1, "{setting}");
        }
    }

    #[test]
    fn banners_can_only_be_hidden_while_the_island_shows_them() {
        let mut current = state(Page::SystemNotifications);
        for shown in [false, true] {
            current.windows_notifications = shown;
            let view = view(&current);
            let enabled = |action| {
                view.controls
                    .iter()
                    .find(|control| control.action == action)
                    .unwrap()
                    .enabled
            };
            assert_eq!(enabled(Action::SuppressNativeToast), shown);
            assert!(enabled(Action::WindowsNotifications));
            // It holds back Islora's own update notice too.
            assert!(enabled(Action::FocusHidesNotifications));
        }
    }

    #[test]
    fn the_page_of_older_versions_opens_where_its_setting_went() {
        assert_eq!(Page::from_id("quick_controls"), Some(Page::Activities));
        let view = view(&state(Page::Activities));
        assert!(view.focus_for_key("quick_controls_timeout").is_some());
    }

    #[test]
    fn the_timeout_buttons_say_what_comes_next() {
        let mut current = state(Page::Activities);
        for (seconds, back, on) in [
            (5, "Kendiliğinden kapanmasın", "8 saniye sonra kapansın"),
            (0, "60 saniye sonra kapansın", "5 saniye sonra kapansın"),
            (60, "30 saniye sonra kapansın", "Kendiliğinden kapanmasın"),
        ] {
            current.quick_timeout = seconds;
            let view = view(&current);
            for (next, name) in [(false, back), (true, on)] {
                let control = view
                    .controls
                    .iter()
                    .find(|control| control.action == Action::QuickTimeout { next })
                    .unwrap();
                assert_eq!(control.spoken.as_deref(), Some(name), "{seconds}");
            }
        }
    }

    #[test]
    fn signs_have_a_name_that_says_what_they_do() {
        for page in Page::ALL {
            for control in view(&state(page)).controls {
                let named = control.spoken.is_some_and(|name| name.chars().count() > 3);
                assert_eq!(
                    control.look == Look::Step,
                    named && control.look == Look::Step
                );
            }
        }
    }

    #[test]
    fn muted_apps_have_a_button_only_when_there_are_any() {
        let mut current = state(Page::SystemNotifications);
        for (count, button) in [(0, false), (3, true)] {
            current.muted_app_count = count;
            let view = view(&current);
            let found = view.bounds_of(Action::ClearMutedApps).is_some();
            assert_eq!(found, button);
        }
    }

    #[test]
    fn a_search_result_without_effect_leads_to_what_it_depends_on() {
        let mut current = state(Page::SystemNotifications);
        current.muted_app_count = 0;
        let notices = view(&current);
        assert_eq!(
            notices.focus_for_key("suppress_native_toast"),
            Some(Focus::Control(Action::WindowsNotifications))
        );
        assert_eq!(
            notices.focus_for_key("muted_apps"),
            Some(Focus::Control(Action::FocusHidesNotifications))
        );
        let mut music = state(Page::MusicPlayer);
        music.sound_wave = false;
        assert_eq!(
            view(&music).focus_for_key("wave_pattern"),
            Some(Focus::Control(Action::SoundWave))
        );
    }

    #[test]
    fn every_search_result_leads_to_its_setting() {
        for entry in island_core::settings_search::ENTRIES {
            let mut current = state(Page::from_section(entry.section));
            current.windows_notifications = true;
            current.import_preview = None;
            let view = view(&current);
            let focus = view.focus_for_key(entry.key);
            assert!(focus.is_some(), "{}", entry.key);
            assert!(
                view.focus_order(current.page).contains(&focus.unwrap()),
                "{}",
                entry.key
            );
        }
    }

    #[test]
    fn n2_notice_labels_follow_the_settings_language() {
        let screenshot = NOTICES
            .iter()
            .position(|(setting, _)| *setting == "screenshot")
            .unwrap();
        let mut current = state(Page::SystemIndicators);
        for (language, expected) in [
            (Language::English, "Screenshot"),
            (Language::Turkish, "Ekran g\u{f6}r\u{fc}nt\u{fc}s\u{fc}"),
        ] {
            current.language = language;
            let view = view(&current);
            let control = view
                .controls
                .iter()
                .find(|control| control.action == Action::Notice(screenshot))
                .unwrap();
            assert_eq!(control.label, expected);
        }
    }

    #[test]
    fn every_notice_has_its_own_setting_name() {
        let mut names: Vec<_> = NOTICES.iter().map(|(setting, _)| *setting).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), NOTICES.len());
    }

    #[test]
    fn durations_move_in_whole_steps_within_their_limits() {
        assert_eq!(stepped_preset(25, true), 30);
        assert_eq!(stepped_preset(25, false), 20);
        assert_eq!(stepped_preset(7, true), 10);
        assert_eq!(stepped_preset(7, false), 5);
        assert_eq!(stepped_preset(5, false), 5);
        assert_eq!(stepped_preset(1, false), 5);
        assert_eq!(stepped_preset(720, true), 720);
    }

    #[test]
    fn toggling_a_notice_keeps_the_others() {
        let off = vec!["wifi".to_owned(), "usb".to_owned()];
        assert_eq!(toggled_notice(&off, "usb"), vec!["wifi".to_owned()]);
        assert_eq!(
            toggled_notice(&off, "vpn"),
            vec!["wifi".to_owned(), "usb".to_owned(), "vpn".to_owned()]
        );
    }

    #[test]
    fn a_calendar_address_must_be_one_line_on_the_web() {
        assert!(is_calendar_address(""));
        assert!(is_calendar_address("https://example.com/basic.ics"));
        // What calendars offer for subscribing, and the calendar source reads.
        assert!(is_calendar_address("webcal://example.com/basic.ics"));
        assert!(!is_calendar_address("example.com/basic.ics"));
        assert!(!is_calendar_address("https://example.com/a b.ics"));
        assert!(!is_calendar_address("https://example.com/a\".ics"));
    }

    #[test]
    fn override_badges_and_confirmed_reset_buttons_render_cleanly() {
        assert_eq!(
            caption_with_source_in("Tasarım", PreferenceSource::Default, Language::Turkish),
            "Tasarım"
        );
        assert_eq!(
            caption_with_source_in("Tasarım", PreferenceSource::Custom, Language::Turkish),
            "Tasarım"
        );
        assert_eq!(
            caption_with_source_in("Tasarım", PreferenceSource::Automatic, Language::Turkish),
            "Tasarım · Otomatik"
        );
        assert_eq!(
            caption_with_source_in("Surface", PreferenceSource::Custom, Language::English),
            "Surface"
        );

        let mut app_state = state(Page::Appearance);
        app_state.overrides.material = PreferenceSource::Automatic;
        app_state.confirm_action = Some(Action::ResetFeature(Feature::Appearance));
        let v = view(&app_state);
        assert!(v.labels.iter().any(|l| l.text == "Tasarım · Otomatik"));
        let reset = v
            .controls
            .iter()
            .find(|c| c.action == Action::ResetFeature(Feature::Appearance))
            .unwrap();
        assert_eq!(reset.label, "Sıfırlamayı onayla");

        let mut general_state = state(Page::Updates);
        general_state.confirm_action = Some(Action::ResetAll);
        let gv = view(&general_state);
        let reset_all = gv
            .controls
            .iter()
            .find(|c| c.action == Action::ResetAll)
            .unwrap();
        assert_eq!(reset_all.label, "Onayla");
        assert_eq!(reset_all.spoken.as_deref(), Some("Tümünü sıfırla (onayla)"));
    }

    #[test]
    fn keyboard_only_reaches_every_control_across_all_seven_pages_and_compact_width() {
        for (width, height) in [
            (WINDOW_WIDTH, WINDOW_HEIGHT),
            (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT),
        ] {
            for page in Page::ALL {
                let s = state(page);
                let v = view_in(&s, width, height);
                let order = v.focus_order(page);
                assert!(
                    !order.is_empty(),
                    "focus order must not be empty on {page:?} at {width}x{height}"
                );
                for control in &v.controls {
                    assert!(
                        !control.label.trim().is_empty(),
                        "every control must expose a non-empty accessible label on {page:?}"
                    );
                    assert_eq!(
                        order.contains(&Focus::Control(control.action)),
                        control.enabled,
                        "control {:?} on {page:?} ({width}x{height}) must be keyboard reachable",
                        control.action
                    );
                }
                if v.search_field.is_some() {
                    assert!(order.contains(&Focus::Search));
                }
                if v.address_field.is_some() {
                    assert!(order.contains(&Focus::Address));
                }
            }
        }
    }

    #[test]
    fn no_two_controls_overlap_on_any_page_at_default_or_minimum_size() {
        for (width, height) in [
            (WINDOW_WIDTH, WINDOW_HEIGHT),
            (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT),
        ] {
            for page in Page::ALL {
                let s = state(page);
                let v = view_in(&s, width, height);
                for (i, a) in v.controls.iter().enumerate() {
                    for b in &v.controls[i + 1..] {
                        let overlap_x = a.bounds.x < b.bounds.x + b.bounds.width
                            && b.bounds.x < a.bounds.x + a.bounds.width;
                        let overlap_y = a.bounds.y < b.bounds.y + b.bounds.height
                            && b.bounds.y < a.bounds.y + a.bounds.height;
                        assert!(
                            !(overlap_x && overlap_y),
                            "controls {:?} and {:?} overlap on {page:?} at {width}x{height}",
                            a.action,
                            b.action
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn music_settings_exposes_album_artwork_color_switch_in_both_languages() {
        for (lang, expected_title, expected_desc, query) in [
            (
                Language::English,
                "Album artwork color",
                "Matches the sound wave and progress bar to the album artwork.",
                "artwork",
            ),
            (
                Language::Turkish,
                "Albüm kapağı rengi",
                "Ses dalgasını ve ilerleme çubuğunu kapaktaki renge uyarlar.",
                "kapak",
            ),
        ] {
            let mut s = state(Page::MusicPlayer);
            s.language = lang;
            assert!(!s.album_artwork_color);
            s.sound_wave = false;

            for (width, height) in [
                (WINDOW_WIDTH, WINDOW_HEIGHT),
                (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT),
            ] {
                let v = view_in(&s, width, height);
                let control = v
                    .controls
                    .iter()
                    .find(|c| c.action == Action::AlbumArtworkColor)
                    .expect("album artwork color switch must be present even when wave is off");
                assert_eq!(control.label, expected_title);
                assert_eq!(control.look, Look::Switch { on: false });
                assert_eq!(control.detail.as_deref(), Some(expected_desc));

                // Tab order places AlbumArtworkColor between MediaLayout and SoundWave.
                let order = v.focus_order(Page::MusicPlayer);
                let layout_pos = order
                    .iter()
                    .position(|f| matches!(f, Focus::Control(Action::MediaLayout(_))))
                    .unwrap();
                let color_pos = order
                    .iter()
                    .position(|f| *f == Focus::Control(Action::AlbumArtworkColor))
                    .unwrap();
                let wave_pos = order
                    .iter()
                    .position(|f| *f == Focus::Control(Action::SoundWave))
                    .unwrap();
                assert!(layout_pos < color_pos && color_pos < wave_pos);
            }

            // Toggle on reflects Look::Switch { on: true }.
            s.album_artwork_color = true;
            let on_view = view(&s);
            let on_control = on_view
                .controls
                .iter()
                .find(|c| c.action == Action::AlbumArtworkColor)
                .unwrap();
            assert_eq!(on_control.look, Look::Switch { on: true });

            // Search finds the setting in MusicPlayer with localized title and description.
            let mut search_state = state(Page::Appearance);
            search_state.language = lang;
            search_state.search_query = query.to_owned();
            let sv = view(&search_state);
            let hit = sv
                .controls
                .iter()
                .find(|c| {
                    c.action
                        == Action::SearchJump {
                            section: Section::MusicPlayer,
                            key: "album_artwork_color",
                        }
                })
                .expect("search must return album_artwork_color in MusicPlayer");
            assert!(hit.label.starts_with(expected_title), "{}", hit.label);
            assert!(sv.labels.iter().any(|l| l.text == expected_desc));
        }
    }

    #[test]
    fn search_results_follow_the_settings_language() {
        for entry in island_core::settings_search::ENTRIES {
            let mut current = state(Page::General);
            current.language = Language::English;
            current.search_query = entry.name.to_owned();
            let results = view(&current);
            let index = results
                .controls
                .iter()
                .position(|control| {
                    matches!(control.action, Action::SearchJump { key, .. } if key == entry.key)
                })
                .unwrap();
            let label = &results.controls[index].label;
            let texts =
                std::iter::once(label).chain(results.labels.iter().map(|label| &label.text));
            for text in texts {
                let text = text.replace("Türkçe", "");
                assert!(
                    !text.contains(|c| "çğıöşüÇĞİÖŞÜ".contains(c)),
                    "{}: {text}",
                    entry.key
                );
            }
            let name = label.split("  ·  ").next().unwrap();
            assert!(
                search(name).iter().any(|hit| hit.entry.key == entry.key),
                "{name}"
            );
        }
    }
}
