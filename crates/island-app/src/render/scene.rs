//! Turns a frame into what gets painted. A `Scene` is plain data, so comparing
//! two of them tells whether the pixels would change at all.

use island_core::presentation::{IndicatorStyle, MediaLayout, PresentationPreferences};
use std::sync::Arc;

use crate::app::DropButton;
use crate::i18n::{self, t, tf};
use island_core::MediaSnapshot;
use island_core::agents::{self, AgentApp, AgentState, AgentsView};
use island_core::convert::Target;
use island_core::drop::{
    CONVERT_NOTE, DropView, HEADER, Rect, SHELF_BACK, SHELF_CLEAR, SHELF_FORWARD, SHELF_TILES,
    TRANSFER_CODE, TRANSFER_DIRECT, TRANSFER_STOP, TRANSFER_TEXT_LEFT, Zone, remove_button,
    thumbnail, tile_name,
};
use island_core::layout::LiquidLook;
use island_core::layout::{AGENT_ROW_LIMIT, agent_more_rect, agent_row_rect};
use island_core::layout::{
    COMPACT_MAX_WIDTH, COMPACT_MIN_WIDTH, COVER_SIZE, COVER_X, COVER_Y, EVENT_HIDE_HEIGHT,
    EVENT_HIDE_WIDTH, HOME_SHORTCUT_SIZE, HOME_SHORTCUT_X, HOME_SHORTCUT_Y, MEDIA_BUTTON_Y,
    MODE_TAB_HEIGHT, MODE_TAB_Y, Material, MediaButton, PRESET_HEIGHT, PRESET_WIDTH, PRESET_Y,
    PROGRESS_HEIGHT, PROGRESS_WIDTH, PROGRESS_X, PROGRESS_Y, QUICK_SHORTCUT,
    SETTINGS_SHORTCUT_SIZE, SETTINGS_SHORTCUT_X, SETTINGS_SHORTCUT_Y, STRIP_HEIGHT, StartMode,
    TIMER_BUTTON_SIZE, TIMER_PRESETS, TIMER_RING_RADIUS, TIMER_RING_WIDTH, TIMER_RING_X,
    TIMER_RING_Y, TimerButton, preset_center_x,
};
use island_core::media::{RepeatMode, Sides, format_time};
use island_core::quick_controls::{
    BACK_BOUNDS, CALENDAR_SETUP_BOUNDS, Control as QuickControl, MUTE_BOUNDS, PRIVACY_BOUNDS,
    Page as QuickPage, RadioState, SETTINGS_BOUNDS, SLIDER_BOUNDS, Target as QuickTarget,
};
use island_core::receive::{self, Status as ReceiveStatus};
use island_core::scheduler::QuickControlsView;
use island_core::settings::Language;
use island_core::shelf::ShelfView;
use island_core::transfer::{Direct, Shown, TransferView};
use island_core::{
    Bubble, CalendarState, ConvertView, Frame, HomeView, Icon, Kind, Millis, PanelView, Pill,
    Presentation, ProgressStyle, TimerView,
};

use super::icons::Symbol;
use super::text::{
    Align, BarRun, Bounds, CodeRun, DropKind, DropRun, Font, ImageRun, OutlineRun, Painting,
    RingRun, ShapeRun, SymbolRun, TextRun, liquid_line,
};

const ICON_NOTE: &str = "\u{E8D6}";
const ICON_PLAY: &str = "\u{E768}";
const ICON_PAUSE: &str = "\u{E769}";
const ICON_PREVIOUS: &str = "\u{E892}";
const ICON_NEXT: &str = "\u{E893}";
const ICON_CANCEL: &str = "\u{E711}";
const ICON_STOPWATCH: &str = "\u{E916}";
const ICON_SETTINGS: &str = "\u{E713}";
const ICON_SHUFFLE: &str = "\u{E8B1}";
const ICON_REPEAT_ALL: &str = "\u{E8EE}";
const ICON_REPEAT_ONE: &str = "\u{E8ED}";
const ICON_VIDEO: &str = "\u{E714}";
const ICON_BACK_10: &str = "\u{ED3C}";
const ICON_FORWARD_30: &str = "\u{ED3D}";
/// A button the player does not take, shown so the row keeps its shape.
const UNAVAILABLE_OPACITY: f32 = 0.35;
const ICON_DOCUMENT: &str = "\u{E8A5}";
const ICON_FOLDER: &str = "\u{E8B7}";
const ICON_CLOSE: &str = "\u{E8BB}";
const ICON_BACK: &str = "\u{E76B}";
const ICON_FORWARD: &str = "\u{E76C}";

const TIMER_DROP_Y: f32 = 78.0;
const PRESSED_SCALE: f32 = 0.9;

const VIVID_BLUE: [u8; 3] = [64, 156, 255];
const VIVID_VIOLET: [u8; 3] = [182, 120, 255];
const VIVID_YELLOW: [u8; 3] = [255, 204, 64];
const VIVID_RED: [u8; 3] = [255, 92, 86];
const VIVID_AMBER: [u8; 3] = [255, 159, 10];

const SHELF_COLOR: [f32; 3] = [0.33, 0.58, 1.0];
const PHONE_COLOR: [f32; 3] = [0.25, 0.82, 0.48];
const CONVERT_COLOR: [f32; 3] = [0.68, 0.49, 1.0];
const WARNING_COLOR: [f32; 3] = [1.0, 0.76, 0.28];

fn zone_color(zone: Zone) -> [f32; 3] {
    match zone {
        Zone::Shelf => SHELF_COLOR,
        Zone::Phone => PHONE_COLOR,
        Zone::Convert => CONVERT_COLOR,
    }
}

fn zone_icon(zone: Zone) -> Icon {
    match zone {
        Zone::Shelf => Icon::Shelf,
        Zone::Phone => Icon::Phone,
        Zone::Convert => Icon::Convert,
    }
}

fn with_alpha([r, g, b]: [f32; 3], alpha: f32) -> [f32; 4] {
    [r, g, b, alpha]
}

fn glyph(icon: Icon) -> &'static str {
    match icon {
        Icon::Volume => "\u{E767}",
        Icon::Muted => "\u{E74F}",
        Icon::Brightness => "\u{E706}",
        Icon::Keyboard => "\u{E765}",
        Icon::Charging => "\u{E83E}",
        Icon::Battery => "\u{E83F}",
        Icon::BatteryLow => "\u{E851}",
        Icon::Bluetooth => "\u{E702}",
        Icon::Timer => ICON_STOPWATCH,
        Icon::Focus => "\u{E708}",
        Icon::Message => "\u{E8F2}",
        Icon::Calendar => "\u{E787}",
        Icon::Music => ICON_NOTE,
        Icon::Speaker => "\u{E7F5}",
        Icon::Microphone => "\u{E720}",
        Icon::MicrophoneOff => "\u{EC54}",
        Icon::Camera => "\u{E722}",
        Icon::Internet => "\u{E774}",
        Icon::InternetOff => "\u{F384}",
        Icon::Wifi => "\u{E701}",
        Icon::Vpn => "\u{E705}",
        Icon::Airplane => "\u{E709}",
        Icon::Usb => "\u{E88E}",
        Icon::Monitor => "\u{E7F4}",
        Icon::Clipboard => "\u{E8C8}",
        Icon::Phone => "\u{E8EA}",
        Icon::Shelf => "\u{E7B8}",
        Icon::Convert => "\u{E8AB}",
        Icon::Check => "\u{E73E}",
        Icon::Warning => "\u{E7BA}",
        Icon::Cpu => "\u{E950}",
        Icon::Memory => "\u{E964}",
        Icon::Agent => "\u{E99A}",
    }
}

fn symbol_for_glyph(glyph: &str) -> Option<Symbol> {
    Some(match glyph {
        ICON_PLAY => Symbol::Play,
        ICON_PAUSE => Symbol::Pause,
        ICON_PREVIOUS => Symbol::Previous,
        ICON_NEXT => Symbol::Next,
        ICON_SHUFFLE => Symbol::Shuffle,
        ICON_REPEAT_ALL => Symbol::Repeat,
        ICON_CANCEL | ICON_CLOSE => Symbol::Close,
        "\u{E701}" => Symbol::Wifi,
        "\u{E702}" => Symbol::Bluetooth,
        "\u{E767}" => Symbol::Volume,
        "\u{E74F}" => Symbol::Muted,
        "\u{E706}" => Symbol::Brightness,
        ICON_STOPWATCH => Symbol::Timer,
        "\u{E787}" => Symbol::Calendar,
        "\u{E72E}" => Symbol::Locked,
        "\u{E785}" => Symbol::Unlocked,
        ICON_SETTINGS => Symbol::Settings,
        "\u{E722}" => Symbol::Camera,
        "\u{E720}" => Symbol::Microphone,
        "\u{E83F}" => Symbol::Battery,
        ICON_NOTE => Symbol::Music,
        _ => return None,
    })
}

fn use_filled_icons(painting: &mut Painting<'_>) {
    let symbols = &mut painting.symbols;
    let mut keep = |run: &TextRun<'_>, color| {
        if matches!(run.font, Font::Icons)
            && let Some(symbol) = symbol_for_glyph(run.text)
        {
            // Leave room for the padding in the symbol's view box.
            let size = run.size * 1.15;
            symbols.push(SymbolRun {
                symbol,
                bounds: Bounds {
                    x: run.bounds.x + (run.bounds.width - size) / 2.0,
                    y: run.bounds.y + (run.bounds.height - size) / 2.0,
                    width: size,
                    height: size,
                },
                color: with_alpha(color, run.opacity),
                dipped: None,
            });
            false
        } else {
            true
        }
    };
    painting.texts.retain(|run| keep(run, [1.0; 3]));
    painting.colored.retain(|(run, color)| keep(run, *color));
}

/// Right edge of the compact pill reserved for the sound wave, in DIPs.
pub const WAVE_RESERVED: f32 = 42.0;
/// Right edge of the music pill kept for a task beside it, which a click opens.
pub const TASK_RESERVED: f32 = 40.0;

const ALERT_ART: f32 = 46.0;
const ALERT_ART_RADIUS: f32 = 12.0;
const ALERT_ART_TEXT_GAP: f32 = 12.0;
const COMPACT_ART: f32 = 24.0;
/// Where text starts beside the cover, which is as far in as the cover is high.
const COMPACT_ART_TEXT_X: f32 = 38.0;
const COMPACT_TEXT_SIZE: f32 = 13.0;
const COMPACT_CLOCK_SIZE: f32 = 14.0;
const COMPACT_CLOCK_PADDING: f32 = 20.0;
const COMPACT_TEXT_START: f32 = 18.0;
const COMPACT_ICON_TEXT_START: f32 = 40.0;
const COMPACT_TEXT_END: f32 = 16.0;
const COMPACT_TEXT_GAP: f32 = 12.0;
/// Text measures a little narrower than it may draw, and a cut last letter is ugly.
const MEASURE_SPARE: f32 = 2.0;
const SMALLEST_ART_RADIUS: f32 = 5.0;
const COUNTDOWN_SIZE: f32 = 34.0;
/// Past an hour the countdown has to fit two more digits inside the same ring.
const LONG_COUNTDOWN_SIZE: f32 = 26.0;
const LONG_COUNTDOWN: usize = "24:13".len();
const COUNTDOWN_LABEL_WIDTH: f32 = 96.0;
const TIMER_BACKGROUND: [f32; 4] = [5.0 / 255.0, 5.0 / 255.0, 5.0 / 255.0, 1.0];
const TIMER_MUTED: [f32; 3] = [155.0 / 255.0, 157.0 / 255.0, 164.0 / 255.0];

/// Digits differ in width, so a countdown is measured as if all were zeros, or
/// the pill would twitch every second.
fn all_zeros(text: &str) -> String {
    text.chars()
        .map(|character| {
            if character.is_ascii_digit() {
                '0'
            } else {
                character
            }
        })
        .collect()
}

/// How the compact pill fits what it shows, in DIPs.
#[derive(Clone, Copy, PartialEq)]
pub struct CompactFit {
    pub width: f32,
    /// What the value on the right takes up.
    pub trailing: f32,
}

/// The time of day, as it reads on the island.
pub struct ClockText {
    /// Such as `19:30`.
    pub time: String,
    /// Such as `Cumartesi, 31 Ekim`.
    pub date: String,
}

#[derive(Clone, PartialEq)]
pub struct MediaScene {
    pub artwork: Option<Arc<[u8]>>,
    pub artwork_accent: Option<[u8; 3]>,
    pub playing: bool,
    pub shuffle: Option<bool>,
    pub repeat: Option<RepeatMode>,
    pub sides: Sides,
    pub is_music: bool,
    pub can_previous: bool,
    pub can_next: bool,
    /// Only tracked where it is drawn, so the compact view never repaints for it.
    pub timing: Option<Timing>,
}

#[derive(Clone, PartialEq)]
pub struct Timing {
    pub elapsed: String,
    pub remaining: String,
    pub permille: u16,
    pub scrubbing: bool,
}

/// What shares the pill with the activity it shows.
#[derive(Clone, PartialEq)]
pub enum Companion {
    /// A task on the right of the music pill, by how far it got.
    Task(Shown),
    /// A running focus session or timer beside the music title.
    Timed(Bubble),
    /// Music along the bottom of the open code.
    Strip { media: MediaScene, text: String },
}

#[derive(Clone, PartialEq)]
pub struct Scene {
    pub preferences: PresentationPreferences,
    pub liquid_look: LiquidLook,
    pub presentation: Presentation,
    pub wave_visible: bool,
    pub clock: Option<String>,
    pub leading: String,
    pub trailing: String,
    pub title: String,
    pub detail: String,
    pub media: Option<MediaScene>,
    pub icon: Option<Icon>,
    pub level: Option<u8>,
    pub indicator_alert: bool,
    pub indicator_context: Option<island_core::activity::IndicatorContext>,
    /// For an open timer view: whether it runs, and whether it has buttons.
    pub timer: Option<TimerView>,
    pub home: Option<HomeScene>,
    /// An event, which its open view offers to hide.
    pub hideable: bool,
    pub fit: CompactFit,
    pub preview: Option<Arc<[u8]>>,
    /// A view a drop opened, or the panel for files being dragged.
    pub panel: Option<PanelView>,
    pub transfer: Option<TransferView>,
    agents: Option<AgentScene>,
    /// The alert's file is shown in its folder, which a button on it offers.
    pub reveal: bool,
    pub companion: Option<Companion>,
}

#[derive(Clone, PartialEq)]
struct AgentScene {
    rows: Vec<AgentRowScene>,
    more: Option<String>,
}

#[derive(Clone, PartialEq)]
struct AgentRowScene {
    app: AgentApp,
    project: String,
    name: String,
    state: AgentState,
    label: String,
}

impl AgentScene {
    fn new(view: &AgentsView, now: Millis) -> Self {
        Self {
            rows: view
                .rows
                .iter()
                .take(AGENT_ROW_LIMIT)
                .map(|row| AgentRowScene {
                    app: row.app,
                    project: row.project.clone(),
                    name: row.name.clone(),
                    state: row.state,
                    label: agents::state_text(row, now),
                })
                .collect(),
            more: (view.more > 0).then(|| agents::more_text(view.more)),
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct HomeEvent {
    pub title: String,
    pub when: String,
    /// `when` with the place added, for when there is room for it.
    pub detail: String,
}

#[derive(Clone, PartialEq)]
pub struct HomeScene {
    pub today: String,
    pub events: Vec<HomeEvent>,
    pub calendar: CalendarState,
    pub mode: StartMode,
    pub modes_offered: bool,
    pub presets: [u64; TIMER_PRESETS.len()],
}

const DEFAULT_FIT: CompactFit = CompactFit {
    width: Pill::COMPACT.width,
    trailing: 0.0,
};

/// The space kept after the title: the wave only takes room while it is
/// there, and a task beside the music takes it instead.
fn compact_media_end(media: &MediaScene, companion: Option<&Companion>, wave_visible: bool) -> f32 {
    match companion {
        Some(Companion::Task(_) | Companion::Timed(_)) => TASK_RESERVED,
        _ if media.playing && wave_visible => WAVE_RESERVED,
        _ => COMPACT_TEXT_END,
    }
}

fn media_scene(media: &MediaSnapshot, timing: Option<Timing>) -> MediaScene {
    MediaScene {
        artwork: media.artwork.clone(),
        artwork_accent: None,
        playing: media.playing,
        shuffle: media.shuffle,
        repeat: media.repeat,
        sides: media.sides(),
        is_music: media.is_music,
        can_previous: media.can_previous,
        can_next: media.can_next,
        timing,
    }
}

impl HomeScene {
    fn new(home: &HomeView, clock: &ClockText) -> Self {
        let events = home.coming.iter().map(|event| HomeEvent {
            title: event.name().to_owned(),
            when: event.when.clone(),
            detail: match &event.location {
                Some(location) => format!("{} · {location}", event.when),
                None => event.when.clone(),
            },
        });
        Self {
            today: format!("{} · {}", clock.date, clock.time),
            events: events.collect(),
            calendar: home.calendar,
            mode: home.mode,
            modes_offered: home.modes_offered,
            presets: home.presets,
        }
    }
}

impl Scene {
    /// `scrub` is where the user is dragging the position bar, from 0 to 1.
    pub fn new(
        frame: &Frame,
        clock: &ClockText,
        now: Millis,
        scrub: Option<f32>,
        wave_visible: bool,
    ) -> Self {
        let presentation = frame.presentation;
        let Some(activity) = &frame.activity else {
            let home = frame.home.as_ref().map(|home| HomeScene::new(home, clock));
            return Self {
                preferences: PresentationPreferences::default(),
                liquid_look: LiquidLook::default(),
                presentation,
                wave_visible,
                clock: (home.is_none() && frame.panel.is_none()).then(|| clock.time.clone()),
                leading: String::new(),
                trailing: String::new(),
                title: String::new(),
                detail: String::new(),
                media: None,
                icon: None,
                level: None,
                indicator_alert: false,
                indicator_context: None,
                timer: None,
                home,
                hideable: false,
                fit: DEFAULT_FIT,
                preview: None,
                panel: frame.panel.clone(),
                transfer: None,
                agents: None,
                reveal: false,
                companion: None,
            };
        };
        let media = activity.media.as_ref().map(|media| {
            let timing = (presentation == Presentation::Expanded)
                .then(|| {
                    media.progress_at(now).map(|progress| {
                        let progress = scrub.unwrap_or(progress);
                        let position = (media.duration_ms as f32 * progress) as u64;
                        Timing {
                            elapsed: format_time(position),
                            remaining: format!(
                                "-{}",
                                format_time(media.duration_ms.saturating_sub(position))
                            ),
                            permille: (progress * 1000.0) as u16,
                            scrubbing: scrub.is_some(),
                        }
                    })
                })
                .flatten();
            media_scene(media, timing)
        });
        let companion = frame
            .companion
            .as_ref()
            .and_then(|other| match presentation {
                Presentation::Compact => other
                    .transfer
                    .as_ref()
                    .map(|view| Companion::Task(view.shown.clone()))
                    .or_else(|| {
                        matches!(
                            other.kind,
                            Kind::Focus | Kind::TimerRunning | Kind::ClockTimer
                        )
                        .then(|| Companion::Timed(other.bubble()))
                    }),
                Presentation::Expanded => other.media.as_ref().map(|media| Companion::Strip {
                    media: media_scene(media, None),
                    text: if other.detail.is_empty() {
                        other.title.clone()
                    } else {
                        format!("{} · {}", other.title, other.detail)
                    },
                }),
                _ => None,
            });
        Self {
            preferences: PresentationPreferences::default(),
            liquid_look: LiquidLook::default(),
            presentation,
            wave_visible,
            clock: None,
            leading: if media.is_some() && activity.leading.trim().is_empty() {
                "Media".to_owned()
            } else {
                activity.leading.clone()
            },
            trailing: activity.trailing.clone(),
            title: if media.is_some() && activity.title.trim().is_empty() {
                "Media".to_owned()
            } else {
                activity.title.clone()
            },
            detail: activity.indicator_percent.map_or_else(
                || activity.detail.clone(),
                |value| i18n::percent(value.min(100)),
            ),
            media,
            icon: activity.icon,
            level: activity.level.or(activity.indicator_percent),
            indicator_alert: activity.indicator_percent.is_some(),
            indicator_context: activity.indicator_context.clone(),
            timer: activity.timer,
            home: None,
            hideable: activity.kind == Kind::Upcoming,
            fit: DEFAULT_FIT,
            preview: activity.preview.clone(),
            panel: None,
            transfer: activity.transfer.clone(),
            agents: activity
                .agents
                .as_ref()
                .filter(|_| presentation == Presentation::Expanded && activity.kind == Kind::Agents)
                .map(|view| AgentScene::new(view, now)),
            reveal: activity.reveal && activity.file.is_some(),
            companion,
        }
    }

    pub fn set_artwork_accent(&mut self, artwork: &Arc<[u8]>, rgb: [u8; 3]) {
        if let Some(media) = &mut self.media
            && media.is_music
            && media
                .artwork
                .as_ref()
                .is_some_and(|cover| Arc::ptr_eq(cover, artwork))
        {
            media.artwork_accent = Some(rgb);
        }
    }

    pub fn artwork_accent(&self) -> Option<[u8; 3]> {
        self.media
            .as_ref()
            .filter(|media| media.is_music)?
            .artwork_accent
    }

    pub fn vivid_artwork_accent(&self, look: LiquidLook) -> Option<[u8; 3]> {
        if look != LiquidLook::Vivid
            || !matches!(
                self.presentation,
                Presentation::Compact | Presentation::Expanded
            )
            || self.panel.is_some()
            || self.home.is_some()
            || (self.presentation == Presentation::Expanded
                && (self.timer.is_some() || self.transfer.is_some()))
        {
            return None;
        }
        self.media.as_ref()?.artwork.as_ref()?;
        self.artwork_accent()
    }

    /// Music along the bottom of the open code, which makes the pill taller.
    pub fn has_strip(&self) -> bool {
        matches!(self.companion, Some(Companion::Strip { .. }))
    }

    /// A task on the right of the music pill.
    pub fn has_task_beside(&self) -> bool {
        matches!(
            self.companion,
            Some(Companion::Task(_) | Companion::Timed(_))
        )
    }

    /// Everything the fit depends on, so it is only measured when that changes.
    pub fn fit_key(&self) -> String {
        let cover = self.media.as_ref().map(|media| media.playing);
        format!(
            "{cover:?}|{}|{}|{}|{}|{}|{}|{:?}|{}",
            self.wave_visible,
            self.has_task_beside(),
            self.icon.is_some(),
            self.clock.as_deref().map(all_zeros).unwrap_or_default(),
            self.leading,
            all_zeros(&self.trailing),
            self.preferences.media_layout.setting(),
            if self.preferences.media_layout != MediaLayout::Compact && self.media.is_some() {
                &self.detail
            } else {
                ""
            },
        )
    }

    /// Works out how wide the compact pill should be. `measure` takes a text,
    /// its size and whether it is bold.
    pub fn fit(&self, measure: impl Fn(&str, f32, bool) -> f32) -> CompactFit {
        let text =
            |value: &str, bold| measure(value, COMPACT_TEXT_SIZE, bold).ceil() + MEASURE_SPARE;
        let trailing = if self.trailing.is_empty() {
            0.0
        } else {
            text(&all_zeros(&self.trailing), false)
        };
        let wanted = if let Some(clock) = &self.clock {
            measure(&all_zeros(clock), COMPACT_CLOCK_SIZE, true).ceil()
                + COMPACT_CLOCK_PADDING * 2.0
        } else if let Some(media) = &self.media {
            let title = text(&self.leading, true);
            let artist = if self.preferences.media_layout != MediaLayout::Compact
                && !self.detail.is_empty()
            {
                measure(&self.detail, 10.0, false).ceil() + MEASURE_SPARE
            } else {
                0.0
            };
            COMPACT_ART_TEXT_X
                + title.max(artist)
                + compact_media_end(media, self.companion.as_ref(), self.wave_visible)
        } else {
            let gap = if trailing > 0.0 {
                COMPACT_TEXT_GAP
            } else {
                0.0
            };
            self.text_start() + text(&self.leading, true) + gap + trailing + COMPACT_TEXT_END
        };
        CompactFit {
            width: wanted.clamp(COMPACT_MIN_WIDTH, COMPACT_MAX_WIDTH),
            trailing,
        }
    }

    fn text_start(&self) -> f32 {
        if self.icon.is_some() {
            COMPACT_ICON_TEXT_START
        } else {
            COMPACT_TEXT_START
        }
    }

    /// Same content apart from a value that ticks, such as the running time or
    /// a volume step. Those update in place, as a fade each time would flicker.
    pub fn differs_only_in_value(&self, other: &Scene) -> bool {
        let without_value = |scene: &Scene| {
            let mut scene = scene.clone();
            if let Some(media) = &mut scene.media {
                media.timing = None;
                media.shuffle = media.shuffle.map(|_| false);
                media.repeat = media.repeat.map(|_| RepeatMode::Off);
            }
            if scene.level.is_some() {
                scene.level = Some(0);
                scene.detail.clear();
            }
            if let Some(timer) = &mut scene.timer {
                timer.running = false;
                timer.left = None;
                scene.title.clear();
                scene.detail.clear();
            }
            if let Some(agents) = &mut scene.agents {
                // Keep the list in place as sessions appear, finish or tick.
                agents.rows.clear();
                agents.more = None;
                scene.leading.clear();
                scene.title.clear();
            }
            if let Some(clock) = &mut scene.clock {
                clock.clear();
            }
            if let Some(home) = &mut scene.home {
                home.today.clear();
                home.mode = StartMode::default();
            }
            let without_progress = |shown: &Shown| match shown {
                Shown::Preparing => Shown::Preparing,
                Shown::Waiting { .. } => Shown::Waiting {
                    left: String::new(),
                },
                Shown::Sending { .. } => Shown::Sending {
                    permille: 0,
                    amount: String::new(),
                },
                Shown::Done => Shown::Done,
            };
            if let Some(transfer) = &mut scene.transfer {
                transfer.shown = without_progress(&transfer.shown);
            }
            if let Some(Companion::Task(shown)) = &mut scene.companion {
                *shown = without_progress(shown);
            }
            if let Some(Companion::Timed(Bubble::Count { value, ring, .. })) = &mut scene.companion
            {
                value.clear();
                *ring = None;
            }
            match &mut scene.panel {
                Some(PanelView::Drop(view)) => view.hovered = None,
                Some(PanelView::Shelf(view)) => {
                    view.items.iter_mut().for_each(|item| item.thumbnail = None)
                }
                Some(PanelView::Convert(view)) => view.busy = false,
                Some(PanelView::QuickControls(view)) => {
                    // Level and keyboard-focus updates repaint the current panel
                    // in place instead of fading the entire panel on every step.
                    view.focused = None;
                    view.volume = view.volume.map(|_| (0, false));
                    view.brightness = view.brightness.map(|_| 0);
                    view.wifi = RadioState::Unknown;
                    view.bluetooth = RadioState::Unknown;
                }
                None => {}
            }
            // Changing the button look keeps the open view in place.
            scene.liquid_look = LiquidLook::default();
            scene.trailing.clear();
            scene
        };
        without_value(self) == without_value(other)
    }

    pub fn shows_wave(&self) -> bool {
        self.wave_visible
            && self.presentation == Presentation::Compact
            && self.media.as_ref().is_some_and(|media| media.playing)
            && !self.has_task_beside()
    }

    /// `corner` is how round the pill's corners look, in DIPs.
    /// `notch` says the top edge joins the screen's.
    /// `material` is the effective material used by the compositor.
    pub fn painting(
        &self,
        pill: Pill,
        scale: f32,
        corner: f32,
        notch: bool,
        material: Material,
    ) -> Painting<'_> {
        let text_scale = if self.agents.is_some() {
            use crate::platform::accessibility;
            accessibility::text_scale_factor().clamp(1.0, accessibility::ISLAND_MAX_TEXT_SCALE)
        } else {
            1.0
        };
        self.painting_at_text_scale(pill, scale, corner, notch, material, text_scale)
    }

    fn painting_at_text_scale(
        &self,
        pill: Pill,
        scale: f32,
        corner: f32,
        notch: bool,
        material: Material,
        text_scale: f32,
    ) -> Painting<'_> {
        let mut painting = self.paint_scene(pill, scale, corner, notch, material, text_scale);
        if material == Material::Liquid {
            use_filled_icons(&mut painting);
        }
        painting
    }

    pub fn shows_drop_view(&self, button: DropButton) -> bool {
        if self.presentation != Presentation::Expanded || self.home.is_some() {
            return false;
        }
        if let Some(panel) = &self.panel {
            return matches!(button, DropButton::Quick(_))
                && matches!(panel, PanelView::QuickControls(view) if view.page == QuickPage::Main);
        }
        if self.transfer.is_some() {
            return false;
        }
        match button {
            DropButton::Media(_) | DropButton::MediaShortcut => self.media.is_some(),
            DropButton::Timer(_) | DropButton::TimerShortcut => {
                self.timer.is_some_and(|timer| timer.has_controls)
            }
            DropButton::Quick(_) => false,
        }
    }

    pub fn painting_with_press(
        &self,
        pill: Pill,
        scale: f32,
        corner: f32,
        notch: bool,
        material: Material,
        pressed: Option<DropButton>,
    ) -> Painting<'_> {
        let mut painting = self.painting(pill, scale, corner, notch, material);
        if material == Material::Liquid
            && let Some(button) = pressed.filter(|&button| self.shows_drop_view(button))
        {
            press_drop(&mut painting, button, scale);
        }
        painting
    }

    fn paint_scene(
        &self,
        pill: Pill,
        scale: f32,
        corner: f32,
        notch: bool,
        material: Material,
        text_scale: f32,
    ) -> Painting<'_> {
        let glass = material != Material::Black;
        let canvas = Canvas {
            scale,
            width: pill.width / scale,
            height: pill.height / scale,
            corner,
            notch,
            liquid: material == Material::Liquid,
            vivid: material == Material::Liquid && self.liquid_look == LiquidLook::Vivid,
        };
        if let Some(clock) = &self.clock {
            let mut painting = Painting::default();
            let bounds = canvas.bounds(0.0, 0.0, canvas.width, canvas.height);
            painting.texts.push(canvas.text(
                clock,
                bounds,
                COMPACT_CLOCK_SIZE,
                true,
                1.0,
                Align::Center,
            ));
            return painting;
        }
        if let Some(panel) = &self.panel {
            return match panel {
                PanelView::Drop(view) => drop_panel(view, &canvas),
                PanelView::Shelf(view) => shelf_panel(view, &canvas),
                PanelView::Convert(view) => convert_panel(view, &canvas),
                PanelView::QuickControls(view) => {
                    quick_controls_panel(view, &canvas, i18n::current(), glass)
                }
            };
        }
        if let Some(home) = &self.home {
            return self.home_view(home, &canvas);
        }
        if let (Presentation::Expanded, Some(transfer)) = (self.presentation, &self.transfer) {
            return self.expanded_transfer(transfer, &canvas);
        }
        if let (Presentation::Expanded, Some(timer)) = (self.presentation, self.timer) {
            return self.expanded_timer(timer, &canvas, glass);
        }
        if let Some(agents) = &self.agents {
            return expanded_agents(agents, &canvas, text_scale);
        }
        if self.presentation == Presentation::Alert && self.indicator_alert {
            return self.level_bar(&canvas);
        }
        match (self.presentation, &self.media) {
            (Presentation::Compact, Some(media)) => self.compact_media(media, &canvas),
            (Presentation::Expanded, Some(media)) => self.expanded_media(media, &canvas),
            (Presentation::Compact, None) => self.compact_text(&canvas),
            (Presentation::Level, _) => self.level_bar(&canvas),
            (Presentation::Alert, _) => self.alert(&canvas),
            (Presentation::Expanded, None) => self.expanded_text(&canvas),
            (Presentation::Hidden, _) => Painting::default(),
        }
    }

    fn compact_text(&self, canvas: &Canvas) -> Painting<'_> {
        let mut painting = Painting::default();
        let height = canvas.height;
        let left = self.text_start();
        let sending = self
            .transfer
            .as_ref()
            .and_then(|transfer| match transfer.shown {
                Shown::Sending { permille, .. } => Some(permille),
                _ => None,
            });
        if let Some(permille) = sending {
            painting.rings.push(RingRun {
                center_x: 24.0 * canvas.scale,
                center_y: height / 2.0 * canvas.scale,
                radius: 7.0 * canvas.scale,
                width: 2.2 * canvas.scale,
                fraction: f32::from(permille) / 1000.0,
                opacity: 1.0,
                track_color: None,
            });
        } else if let Some(icon) = self.icon {
            let run = canvas.icon(glyph(icon), canvas.bounds(12.0, 0.0, 24.0, height), 15.0);
            if icon == Icon::Check {
                painting.colored.push((run, PHONE_COLOR));
            } else {
                painting.texts.push(run);
            }
        }
        let trailing = self.fit.trailing;
        let gap = if trailing > 0.0 {
            COMPACT_TEXT_GAP
        } else {
            0.0
        };
        let first = canvas.width - left - gap - trailing - COMPACT_TEXT_END;
        let leading = canvas.bounds(left, 0.0, first, height);
        painting.texts.push(canvas.text(
            &self.leading,
            leading,
            COMPACT_TEXT_SIZE,
            true,
            1.0,
            Align::Leading,
        ));
        let value = canvas.bounds(left + first + gap, 0.0, trailing, height);
        painting.texts.push(canvas.text(
            &self.trailing,
            value,
            COMPACT_TEXT_SIZE,
            false,
            0.75,
            Align::Trailing,
        ));
        painting
    }

    fn compact_media<'a>(&'a self, media: &'a MediaScene, canvas: &Canvas) -> Painting<'a> {
        let mut painting = Painting::default();
        let inset = (canvas.height - COMPACT_ART) / 2.0;
        // Corners inside corners only look right when they share a centre.
        let radius = (canvas.corner - inset).clamp(SMALLEST_ART_RADIUS, COMPACT_ART / 2.0);
        canvas.artwork(&mut painting, media, inset, inset, COMPACT_ART, radius);

        let width = canvas.width
            - COMPACT_ART_TEXT_X
            - compact_media_end(media, self.companion.as_ref(), self.wave_visible);
        if self.preferences.media_layout != MediaLayout::Compact && !self.detail.is_empty() {
            painting.texts.push(canvas.text(
                &self.leading,
                canvas.bounds(COMPACT_ART_TEXT_X, 2.0, width, 17.0),
                11.5,
                true,
                1.0,
                Align::Leading,
            ));
            painting.texts.push(canvas.text(
                &self.detail,
                canvas.bounds(COMPACT_ART_TEXT_X, 18.0, width, 15.0),
                10.0,
                false,
                0.7,
                Align::Leading,
            ));
        } else {
            let bounds = canvas.bounds(COMPACT_ART_TEXT_X, 0.0, width, canvas.height);
            painting.texts.push(canvas.text(
                &self.leading,
                bounds,
                COMPACT_TEXT_SIZE,
                true,
                1.0,
                Align::Leading,
            ));
        }
        if let Some(Companion::Task(shown)) = &self.companion {
            // As far in from the end as the cover is from the start.
            let center_x = canvas.width - inset - COMPACT_ART / 2.0;
            task_mark(&mut painting, shown, canvas, center_x, canvas.height / 2.0);
        } else if let Some(Companion::Timed(badge)) = &self.companion {
            let center_x = canvas.width - inset - COMPACT_ART / 2.0;
            timed_mark(&mut painting, badge, canvas, center_x, canvas.height / 2.0);
        }
        painting
    }

    fn level_bar(&self, canvas: &Canvas) -> Painting<'_> {
        let mut painting = Painting::default();
        let layout = self.preferences.indicator_style.level_layout();
        let icon_bounds = canvas.rect(layout.icon);
        if self.preferences.indicator_style != IndicatorStyle::Ring {
            painting.shapes.push(ShapeRun {
                bounds: icon_bounds,
                radius: 11.0 * canvas.scale,
                fill: with_alpha(super::tokens::SURFACE, 1.0),
                border: None,
            });
        }
        if let Some(icon) = self.icon {
            painting
                .texts
                .push(canvas.icon(glyph(icon), icon_bounds, 18.0));
        }
        let value = self.level.unwrap_or(0).min(100);
        painting.texts.push(canvas.text(
            &self.detail,
            canvas.rect(layout.value),
            15.0,
            true,
            1.0,
            Align::Center,
        ));
        if self.preferences.indicator_style == IndicatorStyle::Ring && self.level.is_some() {
            let ring = layout.progress;
            painting.rings.push(RingRun {
                center_x: (ring.x + ring.width / 2.0) * canvas.scale,
                center_y: (ring.y + ring.height / 2.0) * canvas.scale,
                radius: 9.0 * canvas.scale,
                width: 3.0 * canvas.scale,
                fraction: f32::from(value) / 100.0,
                opacity: 1.0,
                track_color: Some(super::tokens::INDICATOR_TRACK),
            });
        } else if self.preferences.indicator_style != IndicatorStyle::Ring {
            let label = if self.title.is_empty() {
                &self.leading
            } else {
                &self.title
            };
            painting.texts.push(canvas.text(
                label,
                canvas.rect(layout.title),
                14.0,
                true,
                1.0,
                Align::Leading,
            ));
            let fallback = indicator_fallback(self.icon, i18n::current());
            let context = self
                .indicator_context
                .as_ref()
                .and_then(|context| context.subtitle.as_deref())
                .unwrap_or(fallback);
            painting.texts.push(canvas.text(
                context,
                canvas.rect(layout.detail),
                11.0,
                false,
                0.65,
                Align::Leading,
            ));
            let track = layout.progress;
            painting.shapes.push(ShapeRun {
                bounds: canvas.rect(track),
                radius: track.height * canvas.scale / 2.0,
                fill: with_alpha(super::tokens::INDICATOR_TRACK, 1.0),
                border: None,
            });
            if value > 0 {
                let width = track.width * f32::from(value) / 100.0;
                painting.shapes.push(ShapeRun {
                    bounds: canvas.bounds(track.x, track.y, width, track.height),
                    radius: (width.min(track.height) / 2.0) * canvas.scale,
                    fill: with_alpha(super::tokens::PRIMARY, 1.0),
                    border: None,
                });
            }
            if self.preferences.indicator_style == IndicatorStyle::Context {
                let chips = self
                    .indicator_context
                    .as_ref()
                    .map_or(&[][..], |context| context.chips.as_slice());
                for (label, rect) in chips
                    .iter()
                    .zip(island_core::layout::indicator_chip_bounds(chips))
                {
                    let bounds = canvas.rect(rect);
                    painting.shapes.push(ShapeRun {
                        bounds,
                        radius: 7.0 * canvas.scale,
                        fill: with_alpha(super::tokens::SURFACE, 1.0),
                        border: None,
                    });
                    painting.texts.push(canvas.text(
                        label,
                        bounds,
                        9.0,
                        false,
                        0.85,
                        Align::Center,
                    ));
                }
            }
        }
        painting
    }

    fn alert(&self, canvas: &Canvas) -> Painting<'_> {
        let mut painting = Painting::default();
        let art = ALERT_ART;
        let inset = (canvas.height - art) / 2.0;
        let left = match (&self.preview, self.icon) {
            (Some(_), _) => inset + art + ALERT_ART_TEXT_GAP,
            (None, Some(_)) => 62.0,
            (None, None) => 28.0,
        };
        if let Some(encoded) = &self.preview {
            painting.images.push(ImageRun {
                encoded,
                x: inset * canvas.scale,
                y: inset * canvas.scale,
                size: art * canvas.scale,
                radius: ALERT_ART_RADIUS * canvas.scale,
            });
        } else if let Some(icon) = self.icon {
            painting.texts.push(canvas.icon(
                glyph(icon),
                canvas.bounds(20.0, 0.0, 34.0, canvas.height),
                22.0,
            ));
        }
        const REVEAL_WIDTH: f32 = 64.0;
        let button = if self.reveal {
            REVEAL_WIDTH + 10.0
        } else {
            0.0
        };
        let inner = canvas.width - left - 28.0 - button;
        painting.texts.push(canvas.text(
            &self.title,
            canvas.bounds(left, 12.0, inner, 22.0),
            14.0,
            true,
            1.0,
            Align::Leading,
        ));
        painting.texts.push(canvas.text(
            &self.detail,
            canvas.bounds(left, 33.0, inner, 20.0),
            12.5,
            false,
            0.7,
            Align::Leading,
        ));
        if self.reveal {
            let bounds = canvas.bounds(
                canvas.width - 22.0 - REVEAL_WIDTH,
                (canvas.height - 28.0) / 2.0,
                REVEAL_WIDTH,
                28.0,
            );
            painting.bars.push(BarRun {
                bounds,
                opacity: 0.16,
                rgb: None,
            });
            painting.texts.push(canvas.text(
                t("Show", "G\u{f6}ster"),
                bounds,
                12.5,
                true,
                1.0,
                Align::Center,
            ));
        }
        painting
    }

    fn expanded_transfer<'a>(
        &'a self,
        transfer: &'a TransferView,
        canvas: &Canvas,
    ) -> Painting<'a> {
        let mut painting = Painting::default();
        let code = canvas.rect(TRANSFER_CODE);
        let middle_x = TRANSFER_CODE.x + TRANSFER_CODE.width / 2.0;
        let middle_y = TRANSFER_CODE.y + TRANSFER_CODE.height / 2.0;
        let title = match &transfer.shown {
            Shown::Preparing => {
                let icon =
                    canvas.bounds(TRANSFER_CODE.x, middle_y - 30.0, TRANSFER_CODE.width, 40.0);
                painting
                    .texts
                    .push(canvas.icon(glyph(Icon::Phone), icon, 30.0));
                let note =
                    canvas.bounds(TRANSFER_CODE.x, middle_y + 14.0, TRANSFER_CODE.width, 20.0);
                painting.texts.push(canvas.text(
                    preparing_transfer_note(i18n::current()),
                    note,
                    12.0,
                    false,
                    0.7,
                    Align::Center,
                ));
                t("Send to phone", "Telefona g\u{f6}nder")
            }
            Shown::Waiting { left } => {
                // The time left shares the row under the name with the network.
                let time = canvas.bounds(
                    TRANSFER_TEXT_LEFT,
                    70.0,
                    canvas.width - TRANSFER_TEXT_LEFT - 26.0,
                    18.0,
                );
                if !left.is_empty() {
                    painting
                        .texts
                        .push(canvas.text(left, time, 12.0, false, 0.6, Align::Trailing));
                }
                match (transfer.receive, &transfer.direct) {
                    (Some(status), _) => {
                        match status {
                            ReceiveStatus::Waiting => painting.codes.push(CodeRun {
                                bounds: code,
                                code: &transfer.code,
                            }),
                            ReceiveStatus::Pending | ReceiveStatus::Connected => {
                                let icon = if status == ReceiveStatus::Connected {
                                    Icon::Check
                                } else {
                                    Icon::Phone
                                };
                                painting.texts.push(canvas.icon(glyph(icon), code, 36.0));
                            }
                        }
                        receive::title(i18n::current())
                    }
                    (None, Some(Direct::Preparing)) => {
                        let icon = canvas.bounds(
                            TRANSFER_CODE.x,
                            middle_y - 30.0,
                            TRANSFER_CODE.width,
                            40.0,
                        );
                        painting
                            .texts
                            .push(canvas.icon(glyph(Icon::Wifi), icon, 30.0));
                        let note = canvas.bounds(
                            TRANSFER_CODE.x,
                            middle_y + 14.0,
                            TRANSFER_CODE.width,
                            20.0,
                        );
                        painting.texts.push(canvas.text(
                            t("Setting up network\u{2026}", "A\u{11f} kuruluyor\u{2026}"),
                            note,
                            12.0,
                            false,
                            0.7,
                            Align::Center,
                        ));
                        t("Send without Wi-Fi", "Wi-Fi's\u{131}z g\u{f6}nder")
                    }
                    (None, Some(Direct::Ready { code: join, .. })) => {
                        painting.codes.push(CodeRun {
                            bounds: code,
                            code: join,
                        });
                        t("1/2 Connect your phone", "1/2 Telefonu ba\u{11f}la")
                    }
                    (None, Some(Direct::Joined { .. })) => {
                        painting.codes.push(CodeRun {
                            bounds: code,
                            code: &transfer.code,
                        });
                        t("2/2 Download the files", "2/2 Dosyalar\u{131} indir")
                    }
                    // No code without a network: Wi-Fi in its place, dimmed.
                    (None, None) if transfer.offline => {
                        let icon = canvas.bounds(
                            TRANSFER_CODE.x,
                            middle_y - 30.0,
                            TRANSFER_CODE.width,
                            40.0,
                        );
                        let mut run = canvas.icon(glyph(Icon::Wifi), icon, 30.0);
                        run.opacity = 0.45;
                        painting.texts.push(run);
                        let note = canvas.bounds(
                            TRANSFER_CODE.x,
                            middle_y + 14.0,
                            TRANSFER_CODE.width,
                            20.0,
                        );
                        painting.texts.push(canvas.text(
                            t("Wi-Fi is off", "Wi-Fi kapal\u{131}"),
                            note,
                            12.0,
                            false,
                            0.7,
                            Align::Center,
                        ));
                        t("Send to phone", "Telefona g\u{f6}nder")
                    }
                    (None, _) => {
                        painting.codes.push(CodeRun {
                            bounds: code,
                            code: &transfer.code,
                        });
                        t("Send to phone", "Telefona g\u{f6}nder")
                    }
                }
            }
            Shown::Sending { permille, .. } => {
                let fraction = f32::from(*permille) / 1000.0;
                // Labels made while painting are sized by their height.
                let percent =
                    canvas.bounds(TRANSFER_CODE.x, middle_y - 47.0, TRANSFER_CODE.width, 94.0);
                match transfer.style {
                    ProgressStyle::Ring => {
                        painting.rings.push(RingRun {
                            center_x: middle_x * canvas.scale,
                            center_y: middle_y * canvas.scale,
                            radius: 54.0 * canvas.scale,
                            width: 7.0 * canvas.scale,
                            fraction,
                            opacity: 1.0,
                            track_color: None,
                        });
                        painting.owned_labels.push((
                            i18n::percent(permille / 10),
                            canvas.bounds(
                                TRANSFER_CODE.x,
                                middle_y - 36.0,
                                TRANSFER_CODE.width,
                                72.0,
                            ),
                        ));
                    }
                    ProgressStyle::Edge => {
                        let whole = canvas.bounds(0.0, 0.0, canvas.width, canvas.height);
                        let radius = canvas.corner * canvas.scale;
                        painting.outlines.push(OutlineRun {
                            bounds: whole,
                            radius,
                            width: 7.0 * canvas.scale,
                            color: with_alpha(PHONE_COLOR, 0.22),
                            fraction,
                            dash: None,
                            open_top: canvas.notch,
                        });
                        painting.outlines.push(OutlineRun {
                            bounds: whole,
                            radius,
                            width: 2.5 * canvas.scale,
                            color: with_alpha(PHONE_COLOR, 1.0),
                            fraction,
                            dash: None,
                            open_top: canvas.notch,
                        });
                        painting
                            .owned_labels
                            .push((i18n::percent(permille / 10), percent));
                    }
                    ProgressStyle::Fill => {
                        let reach = canvas.width * fraction;
                        let filled = canvas.bounds(0.0, 0.0, reach, canvas.height);
                        painting.shapes.push(ShapeRun {
                            bounds: filled,
                            radius: 0.0,
                            fill: with_alpha(PHONE_COLOR, 0.26),
                            border: None,
                        });
                        // A brighter front edge, so it reads as moving rather than as a colour.
                        let front = canvas.bounds(reach - 2.0, 0.0, 2.0, canvas.height);
                        painting.shapes.push(ShapeRun {
                            bounds: front,
                            radius: 0.0,
                            fill: with_alpha(PHONE_COLOR, 0.8),
                            border: None,
                        });
                        painting
                            .owned_labels
                            .push((i18n::percent(permille / 10), percent));
                    }
                }
                t("Sending", "G\u{f6}nderiliyor")
            }
            Shown::Done => {
                let circle = canvas.bounds(middle_x - 40.0, middle_y - 40.0, 80.0, 80.0);
                painting.shapes.push(ShapeRun {
                    bounds: circle,
                    radius: 40.0 * canvas.scale,
                    fill: with_alpha(PHONE_COLOR, 1.0),
                    border: None,
                });
                painting
                    .texts
                    .push(canvas.icon(glyph(Icon::Check), circle, 38.0));
                t("Sent", "G\u{f6}nderildi")
            }
        };

        let left = TRANSFER_TEXT_LEFT;
        let width = canvas.width - left - 26.0;
        painting.texts.push(canvas.text(
            title,
            canvas.bounds(left, 22.0, width, 24.0),
            16.0,
            true,
            1.0,
            Align::Leading,
        ));
        painting.texts.push(canvas.text(
            &transfer.summary,
            canvas.bounds(left, 47.0, width, 20.0),
            13.0,
            false,
            0.75,
            Align::Leading,
        ));
        let line = canvas.bounds(left, 70.0, width, 18.0);
        // Room on the right of the row for the time left.
        let line_beside_time = canvas.bounds(left, 70.0, width - 44.0, 18.0);
        let note = canvas.bounds(left, 89.0, width, 18.0);
        let waiting_note = |painting: &mut Painting<'a>, hint, opacity, color| {
            if let Some(warning) = &transfer.warning {
                painting.colored.push((
                    canvas.text(warning, note, 12.0, false, 1.0, Align::Leading),
                    WARNING_COLOR,
                ));
            } else if let Some(finished) = &transfer.finished
                // Joining the own network comes first, and only the hint says so.
                && !matches!(transfer.direct, Some(Direct::Ready { .. }))
            {
                painting
                    .texts
                    .push(canvas.text(finished, note, 12.0, false, 0.6, Align::Leading));
            } else {
                let run = canvas.text(hint, note, 12.0, false, opacity, Align::Leading);
                if let Some(color) = color {
                    painting.colored.push((run, color));
                } else {
                    painting.texts.push(run);
                }
            }
        };
        match &transfer.shown {
            Shown::Preparing => {}
            Shown::Waiting { .. } => match &transfer.direct {
                None if transfer.offline => {
                    painting.colored.push((
                        canvas.text(
                            t("Wi-Fi is off", "Wi-Fi kapal\u{131}"),
                            line_beside_time,
                            12.0,
                            false,
                            1.0,
                            Align::Leading,
                        ),
                        WARNING_COLOR,
                    ));
                    painting.texts.push(canvas.text(
                        t(
                            "Turn on Wi-Fi to generate the code",
                            "Wi-Fi a\u{e7}\u{131}l\u{131}nca kod haz\u{131}rlan\u{131}r",
                        ),
                        note,
                        12.0,
                        false,
                        0.6,
                        Align::Leading,
                    ));
                }
                None => {
                    painting.texts.push(canvas.text(
                        &transfer.network,
                        line_beside_time,
                        12.0,
                        false,
                        0.6,
                        Align::Leading,
                    ));
                    if let Some(status) = transfer.receive {
                        let hint = match status {
                            ReceiveStatus::Waiting if transfer.nudge => t(
                                "Check that the phone is on this Wi-Fi",
                                "Telefonun bu Wi-Fi ağında olduğunu kontrol et",
                            ),
                            ReceiveStatus::Waiting => t(
                                "Scan with your phone's camera",
                                "Telefonun kamerasıyla okut",
                            ),
                            ReceiveStatus::Pending => t(
                                "Your phone is asking to connect",
                                "Telefonun bağlanmak istiyor",
                            ),
                            ReceiveStatus::Connected => t("Phone connected", "Telefon bağlandı"),
                        };
                        waiting_note(&mut painting, hint, 0.75, None);
                        if status == ReceiveStatus::Pending || transfer.finished.is_some() {
                            let action = canvas.rect(TRANSFER_DIRECT);
                            painting.bars.push(BarRun {
                                bounds: action,
                                opacity: 0.3,
                                rgb: None,
                            });
                            painting.texts.push(canvas.text(
                                if status == ReceiveStatus::Pending {
                                    t("Approve", "Onayla")
                                } else {
                                    t("Open folder", "Klasörü aç")
                                },
                                action,
                                12.5,
                                true,
                                1.0,
                                Align::Center,
                            ));
                        }
                    } else {
                        // Some networks keep phones away from computers.
                        let (hint, opacity) = if transfer.nudge {
                            (
                                t(
                                    "Not opening? Try No shared Wi-Fi",
                                    "A\u{e7}\u{131}lmad\u{131} m\u{131}? Ortak Wi-Fi yok'a bas",
                                ),
                                0.9,
                            )
                        } else {
                            (
                                t(
                                    "Scan with your phone's camera",
                                    "Telefonun kameras\u{131}yla okut",
                                ),
                                0.6,
                            )
                        };
                        waiting_note(&mut painting, hint, opacity, None);
                        let other = canvas.rect(TRANSFER_DIRECT);
                        painting.bars.push(BarRun {
                            bounds: other,
                            opacity: if transfer.nudge { 0.3 } else { 0.14 },
                            rgb: None,
                        });
                        painting.texts.push(canvas.text(
                            t("No shared Wi-Fi", "Ortak Wi-Fi yok"),
                            other,
                            11.5,
                            true,
                            1.0,
                            Align::Center,
                        ));
                    }
                }
                Some(Direct::Hotspot { network }) => {
                    painting.texts.push(canvas.text(
                        network,
                        line_beside_time,
                        12.0,
                        true,
                        0.9,
                        Align::Leading,
                    ));
                    waiting_note(
                        &mut painting,
                        t(
                            "Scan if your phone is on the hotspot",
                            "Telefon etkin noktadaysa okut",
                        ),
                        0.6,
                        None,
                    );
                }
                Some(Direct::Preparing) => {
                    painting.texts.push(canvas.text(
                        t(
                            "Islora makes a network",
                            "Islora kendi a\u{11f}\u{131}n\u{131} kuruyor",
                        ),
                        line_beside_time,
                        12.0,
                        false,
                        0.6,
                        Align::Leading,
                    ));
                    painting.texts.push(canvas.text(
                        t(
                            "For when you share no Wi-Fi",
                            "Telefon ba\u{15f}ka bir a\u{11f}daysa",
                        ),
                        note,
                        12.0,
                        false,
                        0.6,
                        Align::Leading,
                    ));
                }
                Some(Direct::Ready { network, .. }) => {
                    painting.texts.push(canvas.text(
                        network,
                        line_beside_time,
                        12.0,
                        true,
                        0.9,
                        Align::Leading,
                    ));
                    waiting_note(
                        &mut painting,
                        t("Scan it and tap Join", "Kodu okut, \"Kat\u{131}l\"a bas"),
                        0.6,
                        None,
                    );
                }
                Some(Direct::Joined { network }) => {
                    painting.texts.push(canvas.text(
                        network,
                        line_beside_time,
                        12.0,
                        false,
                        0.6,
                        Align::Leading,
                    ));
                    waiting_note(
                        &mut painting,
                        t(
                            "Connected. Now scan this",
                            "Ba\u{11f}land\u{131}, \u{15f}imdi bunu okut",
                        ),
                        1.0,
                        Some(PHONE_COLOR),
                    );
                }
            },
            Shown::Sending { amount, .. } => {
                painting
                    .texts
                    .push(canvas.text(amount, line, 12.0, false, 0.6, Align::Leading));
            }
            Shown::Done => {
                painting.texts.push(canvas.text(
                    &transfer.network,
                    line,
                    12.0,
                    false,
                    0.6,
                    Align::Leading,
                ));
            }
        }
        if transfer.shown != Shown::Done {
            let stop = canvas.rect(TRANSFER_STOP);
            painting.bars.push(BarRun {
                bounds: stop,
                opacity: 0.14,
                rgb: None,
            });
            painting.texts.push(canvas.text(
                t("Stop", "Durdur"),
                stop,
                12.5,
                true,
                1.0,
                Align::Center,
            ));
        }
        if let Some(Companion::Strip { media, text }) = &self.companion {
            music_strip(&mut painting, media, text, canvas);
        }
        painting
    }

    fn expanded_text(&self, canvas: &Canvas) -> Painting<'_> {
        let mut painting = Painting::default();
        canvas.home_shortcut(&mut painting);
        let inner = canvas.width - 64.0 - HOME_SHORTCUT_SIZE;
        painting.texts.push(canvas.text(
            &self.title,
            canvas.bounds(32.0, 30.0, inner, 30.0),
            19.0,
            true,
            1.0,
            Align::Leading,
        ));
        painting.texts.push(canvas.text(
            &self.detail,
            canvas.bounds(32.0, 62.0, inner, 24.0),
            14.0,
            false,
            0.7,
            Align::Leading,
        ));
        if self.hideable {
            let left = (canvas.width - EVENT_HIDE_WIDTH) / 2.0;
            let bounds = canvas.bounds(
                left,
                MEDIA_BUTTON_Y - EVENT_HIDE_HEIGHT / 2.0,
                EVENT_HIDE_WIDTH,
                EVENT_HIDE_HEIGHT,
            );
            painting.bars.push(BarRun {
                bounds,
                opacity: 0.14,
                rgb: None,
            });
            painting.texts.push(canvas.text(
                t("Hide", "Gizle"),
                bounds,
                13.0,
                true,
                1.0,
                Align::Center,
            ));
        }
        painting
    }

    fn expanded_timer(&self, timer: TimerView, canvas: &Canvas, glass: bool) -> Painting<'_> {
        let mut painting = Painting::default();
        if let Some(fill) = panel_background(glass, true) {
            painting.shapes.push(ShapeRun {
                bounds: canvas.bounds(0.0, 0.0, canvas.width, canvas.height),
                radius: canvas.corner * canvas.scale,
                fill,
                border: None,
            });
        }
        let disc_radius = TIMER_RING_RADIUS - TIMER_RING_WIDTH / 2.0 - 5.0;
        painting.shapes.push(ShapeRun {
            bounds: canvas.bounds(
                TIMER_RING_X - disc_radius,
                TIMER_RING_Y - disc_radius,
                disc_radius * 2.0,
                disc_radius * 2.0,
            ),
            radius: disc_radius * canvas.scale,
            fill: if canvas.liquid {
                [0.0, 0.0, 0.0, 0.45]
            } else {
                [0.055, 0.055, 0.06, 1.0]
            },
            border: None,
        });
        if !canvas.liquid {
            painting.shapes.push(ShapeRun {
                bounds: canvas.bounds(
                    HOME_SHORTCUT_X - HOME_SHORTCUT_SIZE / 2.0,
                    HOME_SHORTCUT_Y - HOME_SHORTCUT_SIZE / 2.0,
                    HOME_SHORTCUT_SIZE,
                    HOME_SHORTCUT_SIZE,
                ),
                radius: 12.0 * canvas.scale,
                fill: with_alpha(super::tokens::SURFACE, 1.0),
                border: None,
            });
        }
        canvas.home_shortcut(&mut painting);
        let opacity = 1.0;
        let header_icon = self.icon.unwrap_or(Icon::Timer);
        let header = if header_icon == Icon::Focus {
            t("Focus", "Odak")
        } else {
            t("Timer", "Zamanlay\u{131}c\u{131}")
        };
        {
            painting.texts.push(canvas.icon(
                glyph(header_icon),
                canvas.bounds(18.0, 14.0, 20.0, 20.0),
                15.0,
            ));
            painting.colored.push((
                canvas.text(
                    header,
                    canvas.bounds(42.0, 14.0, 74.0, 20.0),
                    13.0,
                    true,
                    1.0,
                    Align::Leading,
                ),
                super::tokens::PRIMARY,
            ));
        }
        if canvas.liquid {
            // The track needs its own opacity to let the glass show through.
            let half = TIMER_RING_RADIUS + TIMER_RING_WIDTH / 2.0;
            let bounds = canvas.centered_bounds(TIMER_RING_X, TIMER_RING_Y, half);
            let fraction = timer.left.map_or(0.0, |left| left as f32 / 1000.0);
            for (fraction, alpha) in [(1.0, 0.16), (fraction, 1.0)] {
                painting.outlines.push(OutlineRun {
                    bounds,
                    radius: half * canvas.scale,
                    width: TIMER_RING_WIDTH * canvas.scale,
                    color: if canvas.vivid && alpha == 1.0 {
                        with_alpha(VIVID_AMBER.map(|channel| f32::from(channel) / 255.0), alpha)
                    } else {
                        [1.0, 1.0, 1.0, alpha]
                    },
                    fraction,
                    dash: None,
                    open_top: false,
                });
            }
        } else {
            painting.rings.push(RingRun {
                center_x: TIMER_RING_X * canvas.scale,
                center_y: TIMER_RING_Y * canvas.scale,
                radius: TIMER_RING_RADIUS * canvas.scale,
                width: TIMER_RING_WIDTH * canvas.scale,
                fraction: timer.left.map_or(0.0, |left| left as f32 / 1000.0),
                opacity,
                track_color: Some(super::tokens::SURFACE),
            });
        }

        let size = if self.title.len() > 8 {
            21.0
        } else if self.title.len() > LONG_COUNTDOWN {
            LONG_COUNTDOWN_SIZE
        } else {
            COUNTDOWN_SIZE
        };
        let inside = (TIMER_RING_RADIUS - TIMER_RING_WIDTH / 2.0) * 2.0;
        let countdown = canvas.bounds(
            TIMER_RING_X - inside / 2.0,
            TIMER_RING_Y - 28.0,
            inside,
            44.0,
        );
        painting.colored.push((
            TextRun {
                even_digits: true,
                ..canvas.text(&self.title, countdown, size, true, opacity, Align::Center)
            },
            if canvas.liquid {
                [1.0; 3]
            } else {
                super::tokens::PRIMARY
            },
        ));
        let label = canvas.bounds(
            TIMER_RING_X - COUNTDOWN_LABEL_WIDTH / 2.0,
            TIMER_RING_Y + 18.0,
            COUNTDOWN_LABEL_WIDTH,
            18.0,
        );
        let state = if header_icon == Icon::Timer && timer.has_controls {
            timer_state_label(timer.running, i18n::current())
        } else {
            &self.detail
        };
        painting.colored.push((
            canvas.text(state, label, 11.5, false, 1.0, Align::Center),
            if canvas.liquid { [1.0; 3] } else { TIMER_MUTED },
        ));

        let buttons: &[TimerButton] = if timer.has_controls {
            &TimerButton::ALL
        } else {
            &[]
        };
        for &button in buttons {
            let glyph = match button {
                TimerButton::Toggle if timer.running => ICON_PAUSE,
                TimerButton::Toggle => ICON_PLAY,
                TimerButton::Cancel => ICON_CANCEL,
            };
            let half = TIMER_BUTTON_SIZE / 2.0;
            let top = TIMER_RING_Y - half;
            let (label_bounds, label_size, label_bold) = if canvas.liquid {
                // The drop reaches seven DIPs above the hit area.
                let bounds = canvas.centered_bounds(button.center_x(), TIMER_DROP_Y, half);
                let accent = canvas.vivid.then_some(match button {
                    TimerButton::Toggle => VIVID_AMBER,
                    TimerButton::Cancel => VIVID_RED,
                });
                let kind = if accent.is_some() {
                    DropKind::Main
                } else {
                    DropKind::Clear
                };
                canvas.drop(&mut painting, bounds, kind, [1.0; 3], None, accent);
                painting.texts.push(canvas.icon(glyph, bounds, 20.0));
                (
                    canvas.bounds(button.center_x() - 40.0, 105.0, 80.0, 18.0),
                    11.0,
                    true,
                )
            } else {
                let bounds = canvas.bounds(
                    button.center_x() - half,
                    TIMER_RING_Y - half,
                    TIMER_BUTTON_SIZE,
                    TIMER_BUTTON_SIZE,
                );
                painting.shapes.push(ShapeRun {
                    bounds,
                    radius: 18.0 * canvas.scale,
                    fill: if button == TimerButton::Toggle {
                        [0.23, 0.235, 0.26, 1.0]
                    } else {
                        with_alpha(super::tokens::SURFACE, 1.0)
                    },
                    border: None,
                });
                painting.texts.push(canvas.icon(
                    glyph,
                    canvas.bounds(button.center_x() - half, top + 6.0, TIMER_BUTTON_SIZE, 21.0),
                    16.0,
                ));
                (
                    canvas.bounds(
                        button.center_x() - half,
                        top + 28.0,
                        TIMER_BUTTON_SIZE,
                        16.0,
                    ),
                    10.0,
                    false,
                )
            };
            let label = timer_button_label(button, timer.running, i18n::current());
            painting.colored.push((
                canvas.text(
                    label,
                    label_bounds,
                    label_size,
                    label_bold,
                    1.0,
                    Align::Center,
                ),
                super::tokens::PRIMARY,
            ));
        }
        painting
    }

    fn home_view<'a>(&'a self, home: &'a HomeScene, canvas: &Canvas) -> Painting<'a> {
        let mut painting = Painting::default();
        const MARGIN: f32 = 30.0;
        let inner = canvas.width - MARGIN * 2.0;
        let label = canvas.bounds(MARGIN, 14.0, inner, 16.0);
        painting
            .texts
            .push(canvas.text(&home.today, label, 11.5, false, 0.6, Align::Trailing));
        match home.events.as_slice() {
            [] => {
                let (title, detail) = match home.calendar {
                    CalendarState::Ready => {
                        (t("No upcoming events", "Yakla\u{15f}an etkinlik yok"), "")
                    }
                    CalendarState::NotSet => (
                        t(
                            "Calendar is not connected",
                            "Takvim ba\u{11f}l\u{131} de\u{11f}il",
                        ),
                        t(
                            "Add your calendar address in Settings",
                            "Ayarlar'dan takvim adresini ekle",
                        ),
                    ),
                    CalendarState::Unreachable => (
                        t(
                            "Couldn't reach the calendar",
                            "Takvime ula\u{15f}\u{131}lamad\u{131}",
                        ),
                        t(
                            "Islora will retry when you're back online",
                            "Ba\u{11f}lant\u{131} gelince yeniden denenecek",
                        ),
                    ),
                };
                painting.texts.push(canvas.text(
                    title,
                    canvas.bounds(MARGIN, 30.0, inner, 24.0),
                    14.0,
                    false,
                    0.8,
                    Align::Leading,
                ));
                painting.texts.push(canvas.text(
                    detail,
                    canvas.bounds(MARGIN, 54.0, inner, 20.0),
                    12.5,
                    false,
                    0.6,
                    Align::Leading,
                ));
            }
            [only] => {
                painting.texts.push(canvas.text(
                    t("Up next", "S\u{131}radaki"),
                    label,
                    11.5,
                    false,
                    0.6,
                    Align::Leading,
                ));
                painting.texts.push(canvas.text(
                    &only.title,
                    canvas.bounds(MARGIN, 30.0, inner, 24.0),
                    15.0,
                    true,
                    1.0,
                    Align::Leading,
                ));
                painting.texts.push(canvas.text(
                    &only.detail,
                    canvas.bounds(MARGIN, 54.0, inner, 20.0),
                    12.5,
                    false,
                    0.7,
                    Align::Leading,
                ));
            }
            several => {
                const WHEN_WIDTH: f32 = 96.0;
                painting.texts.push(canvas.text(
                    t("Up next", "S\u{131}radaki"),
                    label,
                    11.5,
                    false,
                    0.6,
                    Align::Leading,
                ));
                for (index, event) in several.iter().enumerate() {
                    let top = 32.0 + index as f32 * 23.0;
                    let title = canvas.bounds(MARGIN, top, inner - WHEN_WIDTH - 8.0, 22.0);
                    let when = canvas.bounds(MARGIN + inner - WHEN_WIDTH, top, WHEN_WIDTH, 22.0);
                    painting.texts.push(canvas.text(
                        &event.title,
                        title,
                        13.5,
                        true,
                        1.0,
                        Align::Leading,
                    ));
                    painting.texts.push(canvas.text(
                        &event.when,
                        when,
                        12.0,
                        false,
                        0.7,
                        Align::Trailing,
                    ));
                }
            }
        }
        if home.modes_offered {
            for mode in StartMode::ALL {
                let (left, width) = mode.tab();
                let bounds = canvas.bounds(
                    left,
                    MODE_TAB_Y - MODE_TAB_HEIGHT / 2.0,
                    width,
                    MODE_TAB_HEIGHT,
                );
                let chosen = mode == home.mode;
                if chosen {
                    painting.bars.push(BarRun {
                        bounds,
                        opacity: 0.16,
                        rgb: None,
                    });
                }
                let opacity = if chosen { 1.0 } else { 0.6 };
                painting.texts.push(canvas.text(
                    start_mode_label(mode, i18n::current()),
                    bounds,
                    11.5,
                    chosen,
                    opacity,
                    Align::Center,
                ));
            }
        } else {
            let bounds = canvas.bounds(MARGIN, MODE_TAB_Y - 8.0, inner, 16.0);
            painting.texts.push(canvas.text(
                t("Start a timer", "Zamanlay\u{131}c\u{131} ba\u{15f}lat"),
                bounds,
                11.5,
                false,
                0.6,
                Align::Leading,
            ));
        }
        for (index, minutes) in home.presets.iter().enumerate() {
            let center = preset_center_x(index);
            let bounds = canvas.bounds(
                center - PRESET_WIDTH / 2.0,
                PRESET_Y - PRESET_HEIGHT / 2.0,
                PRESET_WIDTH,
                PRESET_HEIGHT,
            );
            painting.bars.push(BarRun {
                bounds,
                opacity: 0.14,
                rgb: None,
            });
            painting
                .owned_labels
                .push((format!("{minutes} {}", t("min", "dk")), bounds));
        }
        let half = SETTINGS_SHORTCUT_SIZE / 2.0;
        let gear = canvas.bounds(
            SETTINGS_SHORTCUT_X - half,
            SETTINGS_SHORTCUT_Y - half,
            SETTINGS_SHORTCUT_SIZE,
            SETTINGS_SHORTCUT_SIZE,
        );
        painting.texts.push(canvas.icon(ICON_SETTINGS, gear, 15.0));
        let quick = canvas.rect(QUICK_SHORTCUT);
        painting.bars.push(BarRun {
            bounds: quick,
            opacity: 0.16,
            rgb: None,
        });
        painting.texts.push(canvas.text(
            crate::i18n::t("Quick Controls", "Hızlı Kontroller"),
            quick,
            10.5,
            true,
            1.0,
            Align::Center,
        ));
        painting
    }

    fn expanded_media<'a>(&'a self, media: &'a MediaScene, canvas: &Canvas) -> Painting<'a> {
        let mut painting = Painting::default();
        const MARGIN: f32 = COVER_X;
        const ART: f32 = COVER_SIZE;
        canvas.artwork(&mut painting, media, MARGIN, COVER_Y, ART, 14.0);

        let text_x = MARGIN + ART + 14.0;
        let text_width = canvas.width - text_x - MARGIN - HOME_SHORTCUT_SIZE;
        canvas.home_shortcut(&mut painting);
        painting.texts.push(canvas.text(
            &self.title,
            canvas.bounds(text_x, 26.0, text_width, 28.0),
            16.0,
            true,
            1.0,
            Align::Leading,
        ));
        if self.preferences.media_layout != MediaLayout::Compact && !self.detail.is_empty() {
            painting.texts.push(canvas.text(
                &self.detail,
                canvas.bounds(text_x, 53.0, text_width, 22.0),
                13.0,
                false,
                0.7,
                Align::Leading,
            ));
        }
        if self.preferences.media_layout == MediaLayout::Informative {
            painting.texts.push(canvas.text(
                if media.playing {
                    t("Playing", "\u{c7}al\u{131}yor")
                } else {
                    t("Paused", "Duraklat\u{131}ld\u{131}")
                },
                canvas.bounds(text_x, 76.0, text_width, 16.0),
                10.0,
                false,
                0.65,
                Align::Leading,
            ));
        }

        if let Some(timing) = &media.timing {
            // Thicker with a handle while dragging, so it is clear what moves.
            const KNOB: f32 = 14.0;
            let height = if timing.scrubbing {
                PROGRESS_HEIGHT + 2.0
            } else {
                PROGRESS_HEIGHT
            };
            let top = PROGRESS_Y + (PROGRESS_HEIGHT - height) / 2.0;
            let filled = PROGRESS_WIDTH * timing.permille as f32 / 1000.0;
            let accent = if media.is_music {
                media.artwork_accent
            } else {
                None
            };
            painting.bars.push(BarRun {
                bounds: canvas.bounds(PROGRESS_X, top, PROGRESS_WIDTH, height),
                opacity: 0.2,
                rgb: None,
            });
            painting.bars.push(BarRun {
                bounds: canvas.bounds(PROGRESS_X, top, filled.max(height), height),
                opacity: 1.0,
                rgb: accent,
            });
            if timing.scrubbing {
                let middle = PROGRESS_Y + PROGRESS_HEIGHT / 2.0;
                let bounds = canvas.bounds(
                    PROGRESS_X + filled - KNOB / 2.0,
                    middle - KNOB / 2.0,
                    KNOB,
                    KNOB,
                );
                painting.bars.push(BarRun {
                    bounds,
                    opacity: 1.0,
                    rgb: accent,
                });
            }

            let label_y = MEDIA_BUTTON_Y - 9.0;
            painting.texts.push(canvas.text(
                &timing.elapsed,
                canvas.bounds(MARGIN, label_y, 72.0, 18.0),
                11.0,
                false,
                0.6,
                Align::Leading,
            ));
            painting.texts.push(canvas.text(
                &timing.remaining,
                canvas.bounds(canvas.width - MARGIN - 72.0, label_y, 72.0, 18.0),
                11.0,
                false,
                0.6,
                Align::Trailing,
            ));
        }

        let accent = self
            .vivid_artwork_accent(self.liquid_look)
            .filter(|_| canvas.vivid);
        for button in MediaButton::TRANSPORT {
            let (glyph, size, opacity) = match (button, media.sides) {
                (MediaButton::PlayPause, _) if media.playing => (ICON_PAUSE, 25.0, 1.0),
                (MediaButton::PlayPause, _) => (ICON_PLAY, 25.0, 1.0),
                (MediaButton::Previous, Sides::Jumps) => (ICON_BACK_10, 21.0, 1.0),
                (MediaButton::Previous, Sides::Tracks) if media.can_previous => {
                    (ICON_PREVIOUS, 19.0, 1.0)
                }
                (MediaButton::Previous, _) => (ICON_PREVIOUS, 19.0, UNAVAILABLE_OPACITY),
                (_, Sides::Jumps) => (ICON_FORWARD_30, 21.0, 1.0),
                (_, Sides::Tracks) if media.can_next => (ICON_NEXT, 19.0, 1.0),
                _ => (ICON_NEXT, 19.0, UNAVAILABLE_OPACITY),
            };
            let half = 21.0;
            let bounds = canvas.bounds(
                button.center_x() - half,
                MEDIA_BUTTON_Y - half,
                half * 2.0,
                half * 2.0,
            );
            let icon = TextRun {
                opacity,
                ..canvas.icon(glyph, bounds, size)
            };
            if canvas.liquid {
                let main = button == MediaButton::PlayPause;
                let drop = canvas.centered_bounds(
                    button.center_x(),
                    MEDIA_BUTTON_Y,
                    if main { 23.0 } else { 19.0 },
                );
                canvas.drop(
                    &mut painting,
                    drop,
                    if main {
                        DropKind::Main
                    } else {
                        DropKind::Clear
                    },
                    [opacity; 3],
                    None,
                    accent.filter(|_| main),
                );
                if main && accent.is_none() {
                    painting.colored.push((icon, [0.09, 0.075, 0.12]));
                    continue;
                }
            }
            painting.texts.push(icon);
        }
        if let Some(on) = media.shuffle {
            canvas.mode_button(
                &mut painting,
                MediaButton::Shuffle,
                ICON_SHUFFLE,
                on,
                accent,
            );
        }
        if let Some(repeat) = media.repeat {
            let glyph = if repeat == RepeatMode::One {
                ICON_REPEAT_ONE
            } else {
                ICON_REPEAT_ALL
            };
            canvas.mode_button(
                &mut painting,
                MediaButton::Repeat,
                glyph,
                repeat != RepeatMode::Off,
                accent,
            );
        }
        painting
    }
}

fn press_drop(painting: &mut Painting<'_>, button: DropButton, scale: f32) {
    let (x, y) = match button {
        DropButton::Media(button) => (button.center_x(), MEDIA_BUTTON_Y),
        DropButton::Timer(button) => (button.center_x(), TIMER_DROP_Y),
        DropButton::MediaShortcut | DropButton::TimerShortcut => (HOME_SHORTCUT_X, HOME_SHORTCUT_Y),
        DropButton::Quick(target) => {
            let area = match target {
                QuickTarget::Control(control) => control.bounds(),
                QuickTarget::Privacy => PRIVACY_BOUNDS,
                QuickTarget::Settings => SETTINGS_BOUNDS,
                _ => return,
            };
            (area.x + area.width / 2.0, area.y + area.height / 2.0)
        }
    };
    let (x, y) = (x * scale, y * scale);
    // The drop and icon share a centre, including at fractional display scales.
    let centered = |b: Bounds| {
        (b.x + b.width / 2.0 - x).abs() < 0.01 && (b.y + b.height / 2.0 - y).abs() < 0.01
    };
    let shrink = |b: Bounds| Bounds {
        x: b.x + b.width * (1.0 - PRESSED_SCALE) / 2.0,
        y: b.y + b.height * (1.0 - PRESSED_SCALE) / 2.0,
        width: b.width * PRESSED_SCALE,
        height: b.height * PRESSED_SCALE,
    };
    let Some(drop) = painting.drops.iter_mut().find(|drop| centered(drop.bounds)) else {
        return;
    };
    drop.bounds = shrink(drop.bounds);
    drop.radius *= PRESSED_SCALE;
    drop.scale *= PRESSED_SCALE;
    // The original bars, including the on dots, paint over the highlight.
    painting.bars.insert(
        0,
        BarRun {
            bounds: drop.bounds,
            opacity: 0.08,
            rgb: None,
        },
    );

    if let Some(icon) = painting
        .symbols
        .iter_mut()
        .find(|icon| centered(icon.bounds))
    {
        icon.bounds = shrink(icon.bounds);
        if let Some((line, _)) = &mut icon.dipped {
            *line = y + (*line - y) * PRESSED_SCALE;
        }
    } else if let Some(icon) = painting
        .texts
        .iter_mut()
        .chain(painting.colored.iter_mut().map(|(icon, _)| icon))
        .find(|icon| matches!(icon.font, Font::Icons) && centered(icon.bounds))
    {
        icon.bounds = shrink(icon.bounds);
        icon.size *= PRESSED_SCALE;
    }
}

fn preparing_transfer_note(lang: Language) -> &'static str {
    tf(
        lang,
        "Preparing\u{2026}",
        "Haz\u{131}rlan\u{131}yor\u{2026}",
    )
}

/// A task's state in a small space: the phone while the code waits, a ring
/// as the files go, and a green tick once they are there.
fn task_mark(
    painting: &mut Painting<'_>,
    shown: &Shown,
    canvas: &Canvas,
    center_x: f32,
    center_y: f32,
) {
    const SIZE: f32 = 24.0;
    let bounds = canvas.bounds(center_x - SIZE / 2.0, center_y - SIZE / 2.0, SIZE, SIZE);
    match shown {
        Shown::Preparing | Shown::Waiting { .. } => {
            painting
                .texts
                .push(canvas.icon(glyph(Icon::Phone), bounds, 14.0))
        }
        Shown::Sending { permille, .. } => painting.rings.push(RingRun {
            center_x: center_x * canvas.scale,
            center_y: center_y * canvas.scale,
            radius: 8.0 * canvas.scale,
            width: 2.2 * canvas.scale,
            fraction: f32::from(*permille) / 1000.0,
            opacity: 1.0,
            track_color: None,
        }),
        Shown::Done => painting
            .colored
            .push((canvas.icon(glyph(Icon::Check), bounds, 15.0), PHONE_COLOR)),
    }
}

fn timed_mark<'a>(
    painting: &mut Painting<'a>,
    badge: &'a Bubble,
    canvas: &Canvas,
    center_x: f32,
    center_y: f32,
) {
    const SIZE: f32 = 28.0;
    let bounds = canvas.bounds(center_x - SIZE / 2.0, center_y - SIZE / 2.0, SIZE, SIZE);
    match badge {
        Bubble::Count { value, ring, .. } => {
            if let Some(percent) = ring {
                painting.rings.push(RingRun {
                    center_x: center_x * canvas.scale,
                    center_y: center_y * canvas.scale,
                    radius: 13.0 * canvas.scale,
                    width: 2.0 * canvas.scale,
                    fraction: *percent as f32 / 100.0,
                    opacity: 1.0,
                    track_color: None,
                });
            }
            painting
                .texts
                .push(canvas.text(value, bounds, 11.0, true, 1.0, Align::Center));
        }
        Bubble::Symbol(icon) => painting.texts.push(canvas.icon(glyph(*icon), bounds, 15.0)),
        Bubble::Artwork(_) => {}
    }
}

/// Music along the bottom of the open code: its cover and what plays.
fn music_strip<'a>(
    painting: &mut Painting<'a>,
    media: &'a MediaScene,
    text: &'a str,
    canvas: &Canvas,
) {
    const ART: f32 = 14.0;
    // Far enough in that the rounded bottom corners never cut the cover.
    const LEFT: f32 = 40.0;
    let top = Pill::EXPANDED.height;
    painting.bars.push(BarRun {
        bounds: canvas.bounds(24.0, top - 1.0, canvas.width - 48.0, 1.0),
        opacity: 0.12,
        rgb: None,
    });
    let middle = top + (STRIP_HEIGHT - 4.0) / 2.0;
    canvas.artwork(painting, media, LEFT, middle - ART / 2.0, ART, 4.0);
    let text_left = LEFT + ART + 8.0;
    let bounds = canvas.bounds(
        text_left,
        middle - 9.0,
        canvas.width - text_left - LEFT,
        18.0,
    );
    painting
        .texts
        .push(canvas.text(text, bounds, 11.5, false, 0.75, Align::Leading));
}

/// What the small bubble beside the pill shows.
pub fn bubble_painting(bubble: &Bubble, size: f32, scale: f32, material: Material) -> Painting<'_> {
    let canvas = Canvas {
        scale,
        width: size / scale,
        height: size / scale,
        corner: size / scale / 2.0,
        notch: false,
        liquid: material == Material::Liquid,
        vivid: false,
    };
    let middle = canvas.width / 2.0;
    let mut painting = Painting::default();
    match bubble {
        Bubble::Artwork(encoded) => painting.images.push(ImageRun {
            encoded,
            x: 0.0,
            y: 0.0,
            size,
            radius: size / 2.0,
        }),
        Bubble::Symbol(icon) => {
            let bounds = canvas.bounds(0.0, 0.0, canvas.width, canvas.height);
            let run = canvas.icon(glyph(*icon), bounds, 16.0);
            // A finished task ticks green wherever it shows.
            if *icon == Icon::Check {
                painting.colored.push((run, PHONE_COLOR));
            } else {
                painting.texts.push(run);
            }
        }
        Bubble::Count { value, icon, ring } => {
            if let Some(percent) = ring {
                painting.rings.push(RingRun {
                    center_x: middle * scale,
                    center_y: middle * scale,
                    radius: (middle - 3.0) * scale,
                    width: 2.0 * scale,
                    fraction: *percent as f32 / 100.0,
                    opacity: 1.0,
                    track_color: None,
                });
            }
            let (text_top, text_height) = match icon {
                Some(icon) => {
                    painting.texts.push(canvas.icon(
                        glyph(*icon),
                        canvas.bounds(0.0, 5.0, canvas.width, 12.0),
                        10.0,
                    ));
                    (16.0, 15.0)
                }
                None => (0.0, canvas.height),
            };
            let bounds = canvas.bounds(0.0, text_top, canvas.width, text_height);
            painting
                .texts
                .push(canvas.text(value, bounds, 12.0, true, 1.0, Align::Center));
        }
    }
    if canvas.liquid {
        use_filled_icons(&mut painting);
    }
    painting
}

fn indicator_fallback(icon: Option<Icon>, lang: Language) -> &'static str {
    match icon {
        Some(Icon::Muted) => tf(lang, "Muted", "Sessize al\u{131}nd\u{131}"),
        Some(Icon::Volume) => tf(lang, "System volume", "Sistem sesi"),
        Some(Icon::Brightness) => tf(
            lang,
            "Screen brightness",
            "Ekran parlakl\u{131}\u{11f}\u{131}",
        ),
        Some(Icon::Charging) => tf(lang, "External power", "Harici g\u{fc}\u{e7}"),
        Some(Icon::Battery) => tf(lang, "Battery power", "Pil g\u{fc}c\u{fc}"),
        Some(Icon::BatteryLow) => tf(lang, "Low battery", "Pil seviyesi d\u{fc}\u{15f}\u{fc}k"),
        Some(Icon::Cpu) => tf(
            lang,
            "High CPU usage",
            "\u{130}\u{15f}lemci kullan\u{131}m\u{131} y\u{fc}ksek",
        ),
        Some(Icon::Memory) => tf(
            lang,
            "High memory usage",
            "Bellek kullan\u{131}m\u{131} y\u{fc}ksek",
        ),
        _ => "",
    }
}

fn timer_state_label(running: bool, lang: Language) -> &'static str {
    if running {
        tf(lang, "Running", "\u{c7}al\u{131}\u{15f}\u{131}yor")
    } else {
        tf(lang, "Paused", "Duraklat\u{131}ld\u{131}")
    }
}

fn timer_button_label(button: TimerButton, running: bool, lang: Language) -> &'static str {
    match button {
        TimerButton::Toggle if running => tf(lang, "Pause", "Duraklat"),
        TimerButton::Toggle => tf(lang, "Resume", "S\u{fc}rd\u{fc}r"),
        TimerButton::Cancel => tf(lang, "Stop", "Durdur"),
    }
}

fn start_mode_label(mode: StartMode, lang: Language) -> &'static str {
    let en = match mode {
        StartMode::Focus => "Focus",
        StartMode::Timer => "Timer",
    };
    tf(lang, en, mode.label())
}

fn panel_background(glass: bool, timer_page: bool) -> Option<[f32; 4]> {
    if glass {
        None
    } else if timer_page {
        Some(TIMER_BACKGROUND)
    } else {
        Some([0.0, 0.0, 0.0, 1.0])
    }
}

fn quick_controls_panel<'a>(
    view: &'a QuickControlsView,
    canvas: &Canvas,
    lang: Language,
    glass: bool,
) -> Painting<'a> {
    let mut painting = Painting::default();
    let round = canvas.liquid && view.page == QuickPage::Main;
    if let Some(fill) = panel_background(glass, view.page == QuickPage::Timer) {
        painting.shapes.push(ShapeRun {
            bounds: canvas.bounds(0.0, 0.0, canvas.width, canvas.height),
            radius: canvas.corner * canvas.scale,
            fill,
            border: None,
        });
    }
    let title = match view.page {
        QuickPage::Main => tf(lang, "Quick Controls", "H\u{131}zl\u{131} Kontroller"),
        QuickPage::Timer => tf(lang, "Timer", "Zamanlay\u{131}c\u{131}"),
        QuickPage::Calendar => tf(lang, "Calendar", "Takvim"),
        QuickPage::Volume => tf(lang, "Volume", "Ses"),
        QuickPage::Brightness => tf(lang, "Brightness", "Parlakl\u{131}k"),
    };
    let title_x = if view.page == QuickPage::Main {
        22.0
    } else {
        60.0
    };
    painting.texts.push(canvas.text(
        title,
        canvas.bounds(title_x, 14.0, 270.0, 32.0),
        17.0,
        true,
        1.0,
        Align::Leading,
    ));
    if view.page != QuickPage::Main {
        let back = canvas.rect(BACK_BOUNDS);
        painting.texts.push(canvas.icon("\u{E72B}", back, 17.0));
        if view.focused == Some(QuickTarget::Back) {
            quick_focus(&mut painting, canvas, back, 8.0);
        }
    }
    let privacy = canvas.rect(PRIVACY_BOUNDS);
    let settings = canvas.rect(SETTINGS_BOUNDS);
    if round {
        for bounds in [privacy, settings] {
            canvas.drop(&mut painting, bounds, DropKind::Clear, [1.0; 3], None, None);
        }
        if view.privacy {
            // Bars are drawn over the glass, so the mark still shows when focused.
            painting.bars.push(BarRun {
                bounds: canvas.bounds(PRIVACY_BOUNDS.x + 24.0, PRIVACY_BOUNDS.y + 24.0, 5.0, 5.0),
                opacity: 1.0,
                rgb: Some([255, 159, 10]),
            });
        }
    } else if view.privacy {
        painting.shapes.push(ShapeRun {
            bounds: privacy,
            radius: 8.0 * canvas.scale,
            fill: [1.0, 0.624, 0.039, 0.28],
            border: Some(([1.0, 0.624, 0.039, 0.78], 1.2 * canvas.scale)),
        });
    }
    painting.texts.push(canvas.icon(
        if view.privacy { "\u{E72E}" } else { "\u{E785}" },
        privacy,
        16.0,
    ));
    let header_radius = if round { 17.0 } else { 8.0 };
    if view.focused == Some(QuickTarget::Privacy) {
        quick_focus(&mut painting, canvas, privacy, header_radius);
    }
    painting
        .texts
        .push(canvas.icon(ICON_SETTINGS, settings, 18.0));
    if view.focused == Some(QuickTarget::Settings) {
        quick_focus(&mut painting, canvas, settings, header_radius);
    }
    if view.page == QuickPage::Calendar {
        if view.calendar.coming.is_empty() {
            let label = match view.calendar.state {
                CalendarState::Ready => {
                    tf(lang, "No upcoming events", "Yakla\u{15f}an etkinlik yok")
                }
                CalendarState::NotSet => tf(
                    lang,
                    "Calendar is not connected",
                    "Takvim ba\u{11f}l\u{131} de\u{11f}il",
                ),
                CalendarState::Unreachable => tf(
                    lang,
                    "Calendar is unavailable",
                    "Takvime ula\u{15f}\u{131}lam\u{131}yor",
                ),
            };
            painting.texts.push(canvas.text(
                label,
                canvas.bounds(36.0, 62.0, 328.0, 24.0),
                14.0,
                false,
                0.8,
                Align::Center,
            ));
            if view.calendar.state == CalendarState::NotSet {
                let bounds = canvas.rect(CALENDAR_SETUP_BOUNDS);
                painting.bars.push(BarRun {
                    bounds,
                    opacity: 0.18,
                    rgb: None,
                });
                painting.texts.push(canvas.text(
                    tf(lang, "Set up calendar", "Takvim ayarla"),
                    bounds,
                    12.0,
                    true,
                    1.0,
                    Align::Center,
                ));
                if view.focused == Some(QuickTarget::CalendarSetup) {
                    quick_focus(&mut painting, canvas, bounds, 8.0);
                }
            }
        } else {
            for (index, event) in view.calendar.coming.iter().enumerate() {
                let y = 60.0 + index as f32 * 42.0;
                painting.texts.push(canvas.text(
                    event.name(),
                    canvas.bounds(32.0, y, 220.0, 24.0),
                    14.0,
                    true,
                    1.0,
                    Align::Leading,
                ));
                painting.texts.push(canvas.text(
                    &event.when,
                    canvas.bounds(252.0, y, 116.0, 24.0),
                    12.0,
                    false,
                    0.7,
                    Align::Trailing,
                ));
                if let Some(location) = event
                    .location
                    .as_deref()
                    .filter(|location| !location.is_empty())
                {
                    painting.texts.push(canvas.text(
                        location,
                        canvas.bounds(32.0, y + 23.0, 336.0, 16.0),
                        10.0,
                        false,
                        0.7,
                        Align::Leading,
                    ));
                }
            }
        }
        return painting;
    }
    if view.page == QuickPage::Timer {
        if view.modes_offered {
            painting.shapes.push(ShapeRun {
                bounds: canvas.bounds(24.0, 56.0, 352.0, 34.0),
                radius: 12.0 * canvas.scale,
                fill: with_alpha(super::tokens::SURFACE, 1.0),
                border: None,
            });
            for mode in StartMode::ALL {
                let area = island_core::quick_controls::timer_mode_bounds(mode);
                let bounds = canvas.rect(area);
                let chosen = view.mode == mode;
                if chosen {
                    painting.shapes.push(ShapeRun {
                        bounds: canvas.bounds(
                            area.x + 3.0,
                            area.y + 3.0,
                            area.width - 6.0,
                            area.height - 6.0,
                        ),
                        radius: 9.0 * canvas.scale,
                        fill: [0.29, 0.30, 0.32, 1.0],
                        border: None,
                    });
                }
                painting.colored.push((
                    canvas.text(
                        start_mode_label(mode, lang),
                        bounds,
                        12.5,
                        chosen,
                        1.0,
                        Align::Center,
                    ),
                    if chosen {
                        super::tokens::PRIMARY
                    } else {
                        TIMER_MUTED
                    },
                ));
                if view.focused == Some(QuickTarget::TimerMode(mode)) {
                    quick_focus(&mut painting, canvas, bounds, 8.0);
                }
            }
        } else {
            painting.colored.push((
                canvas.text(
                    tf(lang, "Timer", "Zamanlay\u{131}c\u{131}"),
                    canvas.bounds(24.0, 58.0, 352.0, 30.0),
                    12.5,
                    false,
                    1.0,
                    Align::Leading,
                ),
                TIMER_MUTED,
            ));
        }
        for (index, minutes) in view.presets.iter().enumerate() {
            let Some(area) = island_core::quick_controls::timer_preset_bounds(index) else {
                continue;
            };
            let bounds = canvas.rect(area);
            painting.shapes.push(ShapeRun {
                bounds,
                radius: 14.0 * canvas.scale,
                fill: with_alpha(super::tokens::SURFACE, 1.0),
                border: None,
            });
            painting.owned_colored_labels.push((
                format!("{minutes} {}", tf(lang, "min", "dk")),
                bounds,
                super::tokens::PRIMARY,
            ));
            if view.focused == Some(QuickTarget::TimerPreset(index as u8)) {
                quick_focus(&mut painting, canvas, bounds, 8.0);
            }
        }
        return painting;
    }
    if matches!(view.page, QuickPage::Volume | QuickPage::Brightness) {
        let value = if view.page == QuickPage::Volume {
            view.volume.map(|(level, _)| level)
        } else {
            view.brightness
        };
        if let Some(value) = value {
            let bounds = canvas.rect(SLIDER_BOUNDS);
            painting.shapes.push(ShapeRun {
                bounds,
                radius: 12.0 * canvas.scale,
                fill: [0.16, 0.16, 0.18, 1.0],
                border: None,
            });
            let fill = canvas.bounds(
                SLIDER_BOUNDS.x,
                SLIDER_BOUNDS.y,
                SLIDER_BOUNDS.width * f32::from(value) / 100.0,
                SLIDER_BOUNDS.height,
            );
            painting.shapes.push(ShapeRun {
                bounds: fill,
                radius: 12.0 * canvas.scale,
                fill: [0.6, 0.6, 0.65, 1.0],
                border: None,
            });
            painting
                .owned_labels
                .push((i18n::percent_in(lang, value), bounds));
        } else {
            let bounds = canvas.rect(SLIDER_BOUNDS);
            painting.bars.push(BarRun {
                bounds,
                opacity: 0.18,
                rgb: None,
            });
            let fallback = if view.page == QuickPage::Volume {
                tf(
                    lang,
                    "Open Windows sound settings",
                    "Windows ses ayarlar\u{131}n\u{131} a\u{e7}",
                )
            } else {
                tf(
                    lang,
                    "Open Windows display settings",
                    "Windows ekran ayarlar\u{131}n\u{131} a\u{e7}",
                )
            };
            painting
                .texts
                .push(canvas.text(fallback, bounds, 12.5, true, 0.95, Align::Center));
        }
        if view.page == QuickPage::Volume
            && let Some((_, muted)) = view.volume
        {
            let bounds = canvas.rect(MUTE_BOUNDS);
            painting.bars.push(BarRun {
                bounds,
                opacity: 0.16,
                rgb: None,
            });
            painting.texts.push(canvas.text(
                if muted {
                    tf(lang, "Unmute", "Sesi a\u{e7}")
                } else {
                    tf(lang, "Mute", "Sessize al")
                },
                bounds,
                12.0,
                true,
                1.0,
                Align::Center,
            ));
            if view.focused == Some(QuickTarget::Mute) {
                quick_focus(&mut painting, canvas, bounds, 8.0);
            }
        }
        if view.focused == Some(QuickTarget::Slider) {
            quick_focus(&mut painting, canvas, canvas.rect(SLIDER_BOUNDS), 8.0);
        }
        return painting;
    }
    for control in QuickControl::ALL {
        let area = control.bounds();
        let bounds = canvas.rect(area);
        let radio = match control {
            QuickControl::Wifi => Some(view.wifi),
            QuickControl::Bluetooth => Some(view.bluetooth),
            _ => None,
        };
        let focus_bounds = if round {
            let drop =
                canvas.centered_bounds(area.x + area.width / 2.0, area.y + area.height / 2.0, 25.0);
            let kind = if radio == Some(RadioState::On) {
                DropKind::Lit
            } else {
                DropKind::Clear
            };
            let level = match control {
                QuickControl::Volume => view
                    .volume
                    .and_then(|(level, muted)| (!muted).then_some(level)),
                QuickControl::Brightness => view.brightness,
                _ => None,
            };
            let accent = match control {
                QuickControl::Wifi | QuickControl::Bluetooth if radio == Some(RadioState::On) => {
                    Some(VIVID_BLUE)
                }
                QuickControl::Volume if level.is_some_and(|level| level > 0) => Some(VIVID_VIOLET),
                QuickControl::Brightness if level.is_some_and(|level| level > 0) => {
                    Some(VIVID_YELLOW)
                }
                _ => None,
            };
            canvas.drop(
                &mut painting,
                drop,
                kind,
                [1.0; 3],
                level.map(|level| f32::from(level) / 100.0),
                accent.filter(|_| canvas.vivid),
            );
            drop
        } else {
            painting.shapes.push(ShapeRun {
                bounds,
                radius: 12.0 * canvas.scale,
                fill: [0.16, 0.16, 0.18, 1.0],
                border: None,
            });
            bounds
        };
        let (icon, label) = match control {
            QuickControl::Wifi => (Icon::Wifi, "Wi-Fi"),
            QuickControl::Bluetooth => (Icon::Bluetooth, "Bluetooth"),
            QuickControl::Volume => {
                let icon = if round && view.volume.is_some_and(|(_, muted)| muted) {
                    Icon::Muted
                } else {
                    Icon::Volume
                };
                (icon, tf(lang, "Volume", "Ses"))
            }
            QuickControl::Brightness => {
                (Icon::Brightness, tf(lang, "Brightness", "Parlakl\u{131}k"))
            }
            QuickControl::Timer => (Icon::Timer, tf(lang, "Timer", "Saya\u{e7}")),
            QuickControl::Calendar => (Icon::Calendar, tf(lang, "Calendar", "Takvim")),
        };
        let bright = painting
            .drops
            .last()
            .filter(|drop| round && drop.bright)
            .and_then(|drop| Some((drop.bounds, drop.level?)));
        if let Some((drop, level)) = bright {
            // White would vanish in yellow, and a dark icon in the glass above it.
            let size = 22.0 * 1.15 / 2.0;
            let (x, y) = (area.x + area.width / 2.0, area.y + area.height / 2.0);
            painting.symbols.push(SymbolRun {
                symbol: Symbol::Brightness,
                bounds: canvas.centered_bounds(x, y, size),
                color: [1.0; 4],
                dipped: Some((
                    liquid_line(drop, canvas.scale, level),
                    [0.09, 0.075, 0.12, 1.0],
                )),
            });
        } else {
            painting.texts.push(canvas.icon(glyph(icon), bounds, 22.0));
        }
        painting.texts.push(canvas.text(
            label,
            canvas.bounds(
                area.x - 4.0,
                area.y + area.height + 5.0,
                area.width + 8.0,
                18.0,
            ),
            10.0,
            false,
            0.9,
            Align::Center,
        ));
        if let Some(state) = radio {
            let label = match state {
                RadioState::On => tf(lang, "On", "A\u{e7}\u{131}k"),
                RadioState::Off => tf(lang, "Off", "Kapal\u{131}"),
                RadioState::Unknown => "—",
            };
            painting.texts.push(canvas.text(
                label,
                canvas.bounds(area.x, area.y + area.height + 22.0, area.width, 14.0),
                9.0,
                false,
                0.6,
                Align::Center,
            ));
        }
        let value = match control {
            QuickControl::Volume => view.volume.map(|(level, muted)| {
                if muted {
                    tf(lang, "Muted", "Sessiz").to_owned()
                } else {
                    i18n::percent_in(lang, level)
                }
            }),
            QuickControl::Brightness => view.brightness.map(|level| i18n::percent_in(lang, level)),
            _ => None,
        };
        if let Some(value) = value {
            painting.owned_texts.push((
                value,
                canvas.bounds(area.x, area.y + area.height + 22.0, area.width, 14.0),
                9.0 * canvas.scale,
                false,
                0.6,
                Align::Center,
            ));
        }
        if view.focused == Some(QuickTarget::Control(control)) {
            quick_focus(
                &mut painting,
                canvas,
                focus_bounds,
                if round { 25.0 } else { 12.0 },
            );
        }
    }
    painting
}

fn quick_focus(painting: &mut Painting<'_>, canvas: &Canvas, bounds: Bounds, radius: f32) {
    painting.outlines.push(OutlineRun {
        bounds,
        radius: radius * canvas.scale,
        width: 2.0 * canvas.scale,
        color: [1.0, 1.0, 1.0, 1.0],
        fraction: 1.0,
        dash: None,
        open_top: false,
    });
}

fn drop_panel<'a>(view: &'a DropView, canvas: &Canvas) -> Painting<'a> {
    let mut painting = Painting::default();
    painting.texts.push(canvas.text(
        &view.header,
        canvas.rect(HEADER),
        13.0,
        true,
        0.9,
        Align::Center,
    ));
    for zone in Zone::ALL {
        let area = zone.bounds();
        let bounds = canvas.rect(area);
        let color = zone_color(zone);
        let refusal = view
            .refusal(zone)
            .map(|reason| reason.text(crate::i18n::current()));
        let lit = view.hovered == Some(zone) && refusal.is_none();
        let radius = 16.0 * canvas.scale;
        if lit {
            let glow = canvas.bounds(
                area.x - 3.0,
                area.y - 3.0,
                area.width + 6.0,
                area.height + 6.0,
            );
            painting.shapes.push(ShapeRun {
                bounds: glow,
                radius: radius + 3.0 * canvas.scale,
                fill: with_alpha(color, 0.16),
                border: None,
            });
        }
        let fill = match (refusal, lit) {
            (Some(_), _) => 0.05,
            (None, true) => 0.34,
            (None, false) => 0.14,
        };
        let edge = match (refusal, lit) {
            (Some(_), _) => 0.25,
            (None, true) => 1.0,
            (None, false) => 0.6,
        };
        painting.shapes.push(ShapeRun {
            bounds,
            radius,
            fill: with_alpha(color, fill),
            border: None,
        });
        let width = 1.5 * canvas.scale;
        // The shelf only holds on to where files are, which a dashed edge suggests.
        let dash = (zone == Zone::Shelf).then_some(4.0);
        painting.outlines.push(OutlineRun {
            bounds,
            radius,
            width,
            color: with_alpha(color, edge),
            fraction: 1.0,
            dash,
            open_top: false,
        });

        let opacity = if refusal.is_some() { 0.4 } else { 1.0 };
        let icon = canvas.bounds(area.x, area.y + 16.0, area.width, 34.0);
        painting.texts.push(TextRun {
            opacity,
            ..canvas.icon(glyph(zone_icon(zone)), icon, 22.0)
        });
        let title = zone.label(crate::i18n::current());
        let label = canvas.bounds(area.x + 6.0, area.y + 56.0, area.width - 12.0, 20.0);
        painting
            .texts
            .push(canvas.text(title, label, 13.0, true, opacity, Align::Center));
        let hint = refusal.unwrap_or(match zone {
            Zone::Shelf => t("Drag out later", "Sonra s\u{fc}r\u{fc}kle"),
            Zone::Phone => t("Use a QR code", "QR kod ile"),
            Zone::Convert => t("JPG, PNG, resize", "JPG, PNG, k\u{fc}\u{e7}\u{fc}lt"),
        });
        let note = canvas.bounds(area.x + 6.0, area.y + 78.0, area.width - 12.0, 18.0);
        painting
            .texts
            .push(canvas.text(hint, note, 11.0, false, 0.6 * opacity, Align::Center));
    }
    painting
}

fn shelf_title(total: usize, lang: Language) -> String {
    match lang {
        Language::English if total == 1 => "Shelf · 1 file".to_owned(),
        Language::English => format!("Shelf · {total} files"),
        Language::Turkish => format!("Raf · {total} dosya"),
    }
}

const AGENT_TEXT_SIZE: f32 = 12.5;
const AGENT_APP_WIDTH: f32 = 43.0;
const AGENT_STATE_WIDTH: f32 = 71.0;

/// Measure the two columns that must show the whole label, and fit the footer
/// to its shorter line. Use the same font and tabular digits as the painter.
fn measure_agent_text(
    agents: &AgentScene,
    text_scale: f32,
) -> windows::core::Result<(f32, f32, f32)> {
    use windows::Win32::Graphics::DirectWrite::*;
    use windows::core::w;

    let size = AGENT_TEXT_SIZE * text_scale;
    let mut app_width = AGENT_APP_WIDTH;
    let mut state_width = AGENT_STATE_WIDTH;
    let mut footer_size = AGENT_TEXT_SIZE;
    // SAFETY: The shared DirectWrite factory owns the formats and layouts.
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let format = |weight| {
            factory.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("tr-tr"),
            )
        };
        let app = format(DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let state = format(DWRITE_FONT_WEIGHT_NORMAL)?;
        let digits = factory.CreateTypography()?;
        digits.AddFontFeature(DWRITE_FONT_FEATURE {
            nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
            parameter: 1,
        })?;
        let measure = |text: &str, format: &IDWriteTextFormat, tabular| {
            let utf16: Vec<_> = text.encode_utf16().collect();
            let layout = factory.CreateTextLayout(&utf16, format, 4096.0, 4096.0)?;
            if tabular {
                layout.SetTypography(
                    &digits,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: utf16.len() as u32,
                    },
                )?;
            }
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            Ok::<_, windows::core::Error>(metrics)
        };
        for row in &agents.rows {
            let app = measure(row.app.name(), &app, false)?;
            let state = measure(&row.label, &state, true)?;
            app_width = app_width.max(app.widthIncludingTrailingWhitespace.ceil());
            state_width = state_width.max(state.widthIncludingTrailingWhitespace.ceil());
        }
        if let Some(text) = &agents.more {
            let height = measure(text, &state, false)?.height;
            let available = agent_more_rect(agents.rows.len()).height;
            if height > available {
                footer_size *= (available - 0.5) / height;
            }
        }
    }
    Ok((app_width, state_width, footer_size))
}

/// The sessions in the open list, with each label trimmed to its own column.
fn expanded_agents<'a>(agents: &'a AgentScene, canvas: &Canvas, text_scale: f32) -> Painting<'a> {
    let mut painting = Painting::default();
    canvas.home_shortcut(&mut painting);
    let more = agents.more.is_some();
    let (app_width, state_width, footer_size) = measure_agent_text(agents, text_scale).unwrap_or((
        AGENT_APP_WIDTH * text_scale,
        AGENT_STATE_WIDTH * text_scale,
        AGENT_TEXT_SIZE / text_scale,
    ));
    let app_left = 41.0;
    let app_right = app_left + app_width;
    let project_left = app_right + 9.0;
    for (index, row) in agents.rows.iter().enumerate() {
        let rect = agent_row_rect(index, agents.rows.len(), more);
        let row_right = rect.x + rect.width;
        let state_left = row_right - state_width;
        let name_right = state_left - 8.0;
        let names_width = name_right - project_left - 10.0;
        let project_right = project_left + names_width * 71.0 / 158.0;
        let name_left = project_right + 10.0;
        let middle = rect.y + rect.height / 2.0;
        let mark_x = rect.x + 7.0;
        match row.state {
            AgentState::Working => painting.shapes.push(ShapeRun {
                bounds: canvas.centered_bounds(mark_x, middle, 3.0),
                radius: 3.0 * canvas.scale,
                fill: with_alpha(VIVID_AMBER.map(|channel| f32::from(channel) / 255.0), 1.0),
                border: None,
            }),
            // A ring, so that it differs from a working session without colour.
            AgentState::Waiting => painting.shapes.push(ShapeRun {
                bounds: canvas.centered_bounds(mark_x, middle, 5.0),
                radius: 5.0 * canvas.scale,
                fill: [0.0; 4],
                border: Some((
                    with_alpha(VIVID_AMBER.map(|channel| f32::from(channel) / 255.0), 1.0),
                    2.0 * canvas.scale,
                )),
            }),
            AgentState::Ready => painting.texts.push(canvas.icon(
                glyph(Icon::Check),
                canvas.centered_bounds(mark_x, middle, 7.0),
                12.0,
            )),
        }

        let label = |text, left, right, bold, opacity, align| {
            canvas.text(
                text,
                canvas.bounds(left, rect.y, right - left, rect.height),
                AGENT_TEXT_SIZE,
                bold,
                opacity,
                align,
            )
        };

        painting.texts.push(label(
            row.app.name(),
            app_left,
            app_right,
            true,
            1.0,
            Align::Leading,
        ));
        if !row.project.is_empty() {
            let end = if row.name.is_empty() {
                name_right
            } else {
                project_right
            };
            painting.texts.push(label(
                &row.project,
                project_left,
                end,
                false,
                1.0,
                Align::Leading,
            ));
        }
        if !row.name.is_empty() {
            let start = if row.project.is_empty() {
                project_left
            } else {
                name_left
            };
            painting.texts.push(label(
                &row.name,
                start,
                name_right,
                false,
                0.7,
                Align::Leading,
            ));
        }
        painting.texts.push(TextRun {
            even_digits: true,
            ..label(
                &row.label,
                state_left,
                row_right,
                false,
                1.0,
                Align::Trailing,
            )
        });
    }
    if let Some(text) = &agents.more {
        painting.texts.push(canvas.text(
            text,
            canvas.rect(agent_more_rect(agents.rows.len())),
            footer_size,
            false,
            0.6,
            Align::Center,
        ));
    }
    painting
}

/// The files kept on the shelf, a few at a time.
fn shelf_panel<'a>(view: &'a ShelfView, canvas: &Canvas) -> Painting<'a> {
    let mut painting = Painting::default();
    let title = canvas.bounds(24.0, SHELF_CLEAR.y, 220.0, SHELF_CLEAR.height);
    painting.owned_texts.push((
        shelf_title(view.total, i18n::current()),
        title,
        14.0 * canvas.scale,
        true,
        1.0,
        Align::Leading,
    ));
    let clear = canvas.rect(SHELF_CLEAR);
    painting.bars.push(BarRun {
        bounds: clear,
        opacity: 0.14,
        rgb: None,
    });
    painting
        .texts
        .push(canvas.text(t("Clear", "Temizle"), clear, 12.0, true, 1.0, Align::Center));

    for (slot, item) in view.items.iter().enumerate() {
        let picture = thumbnail(slot);
        match &item.thumbnail {
            Some(encoded) => painting.images.push(ImageRun {
                encoded,
                x: picture.x * canvas.scale,
                y: picture.y * canvas.scale,
                size: picture.width * canvas.scale,
                radius: 10.0 * canvas.scale,
            }),
            None => {
                let bounds = canvas.rect(picture);
                painting.shapes.push(ShapeRun {
                    bounds,
                    radius: 10.0 * canvas.scale,
                    fill: [1.0, 1.0, 1.0, 0.1],
                    border: None,
                });
                let folder = !item.name.contains('.');
                painting.texts.push(canvas.icon(
                    if folder { ICON_FOLDER } else { ICON_DOCUMENT },
                    bounds,
                    24.0,
                ));
            }
        }
        painting.texts.push(canvas.text(
            &item.name,
            canvas.rect(tile_name(slot)),
            11.0,
            false,
            0.8,
            Align::Center,
        ));
        let cross = canvas.rect(remove_button(slot));
        painting.shapes.push(ShapeRun {
            bounds: cross,
            radius: cross.width / 2.0,
            fill: [0.24, 0.24, 0.26, 1.0],
            border: Some(([0.0, 0.0, 0.0, 1.0], canvas.scale)),
        });
        painting.texts.push(canvas.icon(ICON_CLOSE, cross, 8.0));
    }

    if view.total > SHELF_TILES {
        let back = view.first > 0;
        let forward = view.first + SHELF_TILES < view.total;
        painting.texts.push(TextRun {
            opacity: if back { 1.0 } else { 0.3 },
            ..canvas.icon(ICON_BACK, canvas.rect(SHELF_BACK), 12.0)
        });
        painting.texts.push(TextRun {
            opacity: if forward { 1.0 } else { 0.3 },
            ..canvas.icon(ICON_FORWARD, canvas.rect(SHELF_FORWARD), 12.0)
        });
        let place = canvas.bounds(
            SHELF_BACK.x + SHELF_BACK.width,
            SHELF_BACK.y,
            SHELF_FORWARD.x - SHELF_BACK.x - SHELF_BACK.width,
            SHELF_BACK.height,
        );
        painting
            .texts
            .push(canvas.text(&view.page, place, 11.5, false, 0.6, Align::Center));
    }
    painting
}

/// The formats pictures can be saved in.
fn convert_panel<'a>(view: &'a ConvertView, canvas: &Canvas) -> Painting<'a> {
    let mut painting = Painting::default();
    painting.texts.push(canvas.text(
        &view.header,
        canvas.rect(HEADER),
        13.0,
        true,
        0.9,
        Align::Center,
    ));
    let opacity = if view.busy { 0.4 } else { 1.0 };
    for target in Target::ALL {
        let area = target.bounds();
        let bounds = canvas.rect(area);
        painting.shapes.push(ShapeRun {
            bounds,
            radius: 14.0 * canvas.scale,
            fill: with_alpha(CONVERT_COLOR, 0.16 * opacity),
            border: None,
        });
        let title = target.label(crate::i18n::current());
        let label = canvas.bounds(area.x, area.y + 16.0, area.width, 26.0);
        painting
            .texts
            .push(canvas.text(title, label, 17.0, true, opacity, Align::Center));
        let hint = canvas.bounds(area.x + 4.0, area.y + 46.0, area.width - 8.0, 18.0);
        painting.texts.push(canvas.text(
            target.hint(crate::i18n::current()),
            hint,
            11.0,
            false,
            0.6 * opacity,
            Align::Center,
        ));
    }
    let note = if view.busy {
        t(
            "Converting\u{2026}",
            "D\u{f6}n\u{fc}\u{15f}t\u{fc}r\u{fc}l\u{fc}yor\u{2026}",
        )
    } else {
        t(
            "The new file is saved next to the original",
            "Yeni dosya asl\u{131}n\u{131}n yan\u{131}na kaydedilir",
        )
    };
    painting.texts.push(canvas.text(
        note,
        canvas.rect(CONVERT_NOTE),
        11.5,
        false,
        0.6,
        Align::Center,
    ));
    painting
}

/// Converts layout written in DIPs to the pixels the surface is drawn in.
struct Canvas {
    scale: f32,
    width: f32,
    height: f32,
    corner: f32,
    notch: bool,
    liquid: bool,
    vivid: bool,
}

impl Canvas {
    fn rect(&self, rect: Rect) -> Bounds {
        self.bounds(rect.x, rect.y, rect.width, rect.height)
    }

    fn bounds(&self, x: f32, y: f32, width: f32, height: f32) -> Bounds {
        let scale = self.scale;
        Bounds {
            x: x * scale,
            y: y * scale,
            width: width * scale,
            height: height * scale,
        }
    }

    fn centered_bounds(&self, x: f32, y: f32, half: f32) -> Bounds {
        self.bounds(x - half, y - half, 2.0 * half, 2.0 * half)
    }

    fn drop(
        &self,
        painting: &mut Painting<'_>,
        bounds: Bounds,
        kind: DropKind,
        tint: [f32; 3],
        level: Option<f32>,
        accent: Option<[u8; 3]>,
    ) {
        painting.drops.push(DropRun {
            bounds,
            radius: bounds.width / 2.0,
            scale: self.scale,
            tint,
            kind,
            level,
            accent,
            bright: accent == Some(VIVID_YELLOW),
        });
    }

    fn text<'a>(
        &self,
        text: &'a str,
        bounds: Bounds,
        size: f32,
        bold: bool,
        opacity: f32,
        align: Align,
    ) -> TextRun<'a> {
        TextRun {
            text,
            bounds,
            size: size * self.scale,
            bold,
            opacity,
            align,
            font: Font::Text,
            even_digits: false,
        }
    }

    fn icon<'a>(&self, glyph: &'a str, bounds: Bounds, size: f32) -> TextRun<'a> {
        TextRun {
            text: glyph,
            bounds,
            size: size * self.scale,
            bold: false,
            opacity: 1.0,
            align: Align::Center,
            font: Font::Icons,
            even_digits: false,
        }
    }

    /// A switch beside the transport buttons, with a dot under it while on.
    fn mode_button(
        &self,
        painting: &mut Painting<'_>,
        button: MediaButton,
        glyph: &'static str,
        on: bool,
        accent: Option<[u8; 3]>,
    ) {
        const DOT: f32 = 4.0;
        let (center, half) = (button.center_x(), 21.0);
        let bounds = self.bounds(center - half, MEDIA_BUTTON_Y - half, half * 2.0, half * 2.0);
        let opacity = if on { 1.0 } else { 0.5 };
        painting.texts.push(TextRun {
            opacity,
            ..self.icon(glyph, bounds, 16.0)
        });
        if self.liquid {
            self.drop(
                painting,
                self.centered_bounds(center, MEDIA_BUTTON_Y, 16.0),
                if on { DropKind::Lit } else { DropKind::Clear },
                [1.0; 3],
                None,
                accent.filter(|_| on),
            );
        }
        if on {
            // Keep the dot inside the rim on liquid so the switch has a clear on state.
            let offset = if self.liquid { 11.0 } else { 13.0 };
            let bounds = self.bounds(center - DOT / 2.0, MEDIA_BUTTON_Y + offset, DOT, DOT);
            painting.bars.push(BarRun {
                bounds,
                opacity: 1.0,
                rgb: None,
            });
        }
    }

    /// The Quick Controls shortcut, in the same spot on expanded activity views.
    fn home_shortcut(&self, painting: &mut Painting<'_>) {
        if self.liquid {
            self.drop(
                painting,
                self.centered_bounds(HOME_SHORTCUT_X, HOME_SHORTCUT_Y, 17.0),
                DropKind::Clear,
                [1.0; 3],
                None,
                None,
            );
            painting.symbols.push(SymbolRun {
                symbol: Symbol::Sliders,
                bounds: self.centered_bounds(HOME_SHORTCUT_X, HOME_SHORTCUT_Y, 8.5),
                color: [1.0; 4],
                dipped: None,
            });
            return;
        }
        for (offset, knob) in [(-6.0, -3.0), (0.0, 3.0), (6.0, -2.0)] {
            painting.shapes.push(ShapeRun {
                bounds: self.bounds(
                    HOME_SHORTCUT_X - 8.0,
                    HOME_SHORTCUT_Y + offset - 0.75,
                    16.0,
                    1.5,
                ),
                radius: self.scale,
                fill: [0.75, 0.75, 0.75, 1.0],
                border: None,
            });
            painting.shapes.push(ShapeRun {
                bounds: self.bounds(
                    HOME_SHORTCUT_X + knob - 2.0,
                    HOME_SHORTCUT_Y + offset - 2.0,
                    4.0,
                    4.0,
                ),
                radius: 2.0 * self.scale,
                fill: [1.0, 1.0, 1.0, 1.0],
                border: None,
            });
        }
    }

    fn artwork<'a>(
        &self,
        painting: &mut Painting<'a>,
        media: &'a MediaScene,
        x: f32,
        y: f32,
        size: f32,
        radius: f32,
    ) {
        match &media.artwork {
            Some(encoded) => painting.images.push(ImageRun {
                encoded,
                x: x * self.scale,
                y: y * self.scale,
                size: size * self.scale,
                radius: radius * self.scale,
            }),
            None => {
                let glyph = if media.is_music {
                    ICON_NOTE
                } else {
                    ICON_VIDEO
                };
                painting
                    .texts
                    .push(self.icon(glyph, self.bounds(x, y, size, size), size * 0.62));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    fn phone_scene(shown: Shown) -> Scene {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Expanded;
        scene.transfer = Some(TransferView {
            receive: None,
            code: Arc::new(island_core::qr::QrMatrix::encode("Islora").unwrap()),
            summary: "Folder".into(),
            network: "Wi-Fi".into(),
            warning: None,
            shown,
            finished: None,
            style: ProgressStyle::Edge,
            direct: None,
            offline: false,
            nudge: false,
        });
        scene
    }

    #[test]
    fn preparing_a_folder_shows_a_phone_and_stop_instead_of_a_code() {
        assert_eq!(
            preparing_transfer_note(Language::English),
            "Preparing\u{2026}"
        );
        assert_eq!(
            preparing_transfer_note(Language::Turkish),
            "Haz\u{131}rlan\u{131}yor\u{2026}"
        );
        let scene = phone_scene(Shown::Preparing);
        let pill = Pill::EXPANDED;
        let painted = scene.painting(pill, 1.0, pill.radius, false, Material::Black);
        assert!(painted.codes.is_empty());
        assert!(
            painted
                .texts
                .iter()
                .any(|run| run.text == glyph(Icon::Phone))
        );
        assert!(painted.texts.iter().any(|run| {
            run.text == "Preparing\u{2026}" || run.text == "Haz\u{131}rlan\u{131}yor\u{2026}"
        }));
        assert!(painted.texts.iter().any(|run| {
            matches!(run.text, "Stop" | "Durdur") && run.bounds.y == TRANSFER_STOP.y
        }));
    }

    #[test]
    fn receiving_replaces_the_qr_with_an_approval_button_only_when_requested() {
        let mut scene = phone_scene(Shown::Waiting {
            left: "5:00".into(),
        });
        let pill = Pill::EXPANDED;
        for status in [
            ReceiveStatus::Waiting,
            ReceiveStatus::Pending,
            ReceiveStatus::Connected,
        ] {
            scene.transfer.as_mut().unwrap().receive = Some(status);
            let painted = scene.painting(pill, 1.0, pill.radius, false, Material::Black);
            assert_eq!(
                painted.codes.len(),
                usize::from(status == ReceiveStatus::Waiting)
            );
            assert_eq!(
                painted
                    .texts
                    .iter()
                    .any(|run| matches!(run.text, "Approve" | "Onayla")),
                status == ReceiveStatus::Pending
            );
            assert!(
                !painted
                    .texts
                    .iter()
                    .any(|run| { matches!(run.text, "No shared Wi-Fi" | "Ortak Wi-Fi yok") })
            );
        }
    }

    #[test]
    fn a_firewall_warning_replaces_the_hint_on_direct_networks() {
        let mut scene = phone_scene(Shown::Waiting {
            left: "5:00".into(),
        });
        let code = scene.transfer.as_ref().unwrap().code.clone();
        for direct in [
            Direct::Hotspot {
                network: "Hotspot".into(),
            },
            Direct::Ready {
                network: "Own network".into(),
                code,
            },
            Direct::Joined {
                network: "Own network".into(),
            },
        ] {
            let transfer = scene.transfer.as_mut().unwrap();
            transfer.warning = Some("Firewall warning".into());
            transfer.finished = Some("1/3 sent".into());
            transfer.direct = Some(direct);
            let pill = Pill::EXPANDED;
            let painted = scene.painting(pill, 1.0, pill.radius, false, Material::Black);
            assert_eq!(painted.codes.len(), 1);
            assert!(painted.colored.iter().any(|(run, color)| {
                run.text == "Firewall warning" && run.bounds.y == 89.0 && *color == WARNING_COLOR
            }));
            assert!(!painted.texts.iter().any(|run| run.bounds.y == 89.0));
        }
    }

    #[test]
    fn waiting_shows_finished_items_before_the_nudge_and_after_the_warning() {
        let mut scene = phone_scene(Shown::Waiting {
            left: "5:00".into(),
        });
        let transfer = scene.transfer.as_mut().unwrap();
        transfer.nudge = true;
        transfer.finished = Some("1/3 sent".into());
        let pill = Pill::EXPANDED;
        let painted = scene.painting(pill, 1.0, pill.radius, false, Material::Black);
        let note = painted
            .texts
            .iter()
            .find(|run| run.bounds.y == 89.0)
            .unwrap();
        assert_eq!(note.text, "1/3 sent");

        let transfer = scene.transfer.as_mut().unwrap();
        transfer.direct = Some(Direct::Ready {
            network: "Own network".into(),
            code: transfer.code.clone(),
        });
        let painted = scene.painting(pill, 1.0, pill.radius, false, Material::Black);
        assert!(!painted.texts.iter().any(|run| run.text == "1/3 sent"));

        scene.transfer.as_mut().unwrap().warning = Some("Firewall warning".into());
        let painted = scene.painting(pill, 1.0, pill.radius, false, Material::Black);
        assert!(!painted.texts.iter().any(|run| run.bounds.y == 89.0));
        assert!(painted.colored.iter().any(|(run, color)| {
            run.text == "Firewall warning" && run.bounds.y == 89.0 && *color == WARNING_COLOR
        }));
    }

    #[test]
    fn a_liquid_press_moves_only_the_drop_and_its_icon() {
        let mut media = playing_music(false);
        media.presentation = Presentation::Expanded;
        let track = media.media.as_mut().unwrap();
        track.shuffle = Some(true);
        track.repeat = Some(RepeatMode::One);
        let mut timer = media.clone();
        timer.media = None;
        timer.timer = Some(TimerView {
            has_controls: true,
            running: true,
            left: Some(500),
        });
        let mut quick = timer.clone();
        quick.timer = None;
        let mut view = quick_view(QuickPage::Main);
        view.privacy = true;
        view.focused = Some(QuickTarget::Control(QuickControl::Brightness));
        quick.panel = Some(PanelView::QuickControls(view));
        let brightness = QuickControl::Brightness.bounds();

        for (mut scene, buttons) in [
            (
                media,
                [
                    (
                        DropButton::Media(MediaButton::Shuffle),
                        MediaButton::Shuffle.center_x(),
                        MEDIA_BUTTON_Y,
                    ),
                    (DropButton::MediaShortcut, HOME_SHORTCUT_X, HOME_SHORTCUT_Y),
                ]
                .as_slice(),
            ),
            (
                timer,
                [
                    (
                        DropButton::Timer(TimerButton::Toggle),
                        TimerButton::Toggle.center_x(),
                        78.0,
                    ),
                    (DropButton::TimerShortcut, HOME_SHORTCUT_X, HOME_SHORTCUT_Y),
                ]
                .as_slice(),
            ),
            (
                quick,
                [
                    (
                        DropButton::Quick(QuickTarget::Control(QuickControl::Brightness)),
                        brightness.x + brightness.width / 2.0,
                        brightness.y + brightness.height / 2.0,
                    ),
                    (DropButton::Quick(QuickTarget::Privacy), 325.0, 31.0),
                ]
                .as_slice(),
            ),
        ] {
            for look in [LiquidLook::Clear, LiquidLook::Vivid] {
                scene.liquid_look = look;
                for &(button, x, y) in buttons {
                    let pill = Pill::EXPANDED.scaled(1.25);
                    let paint = |material, press| {
                        scene.painting_with_press(pill, 1.25, pill.radius, false, material, press)
                    };
                    let mut before = paint(Material::Liquid, None);
                    let mut after = paint(Material::Liquid, Some(button));
                    let highlight = after.bars.remove(0);
                    assert!((0.0..0.2).contains(&highlight.opacity) && highlight.opacity > 0.0);
                    assert_eq!(highlight.rgb, None);
                    let index = before
                        .drops
                        .iter()
                        .position(|drop| {
                            let (drop_x, drop_y) = center(drop.bounds);
                            (drop_x - x * 1.25).abs() < 0.001 && (drop_y - y * 1.25).abs() < 0.001
                        })
                        .unwrap();
                    let drop = before.drops.remove(index);
                    let pressed = after.drops.remove(index);
                    assert_shrunk(drop.bounds, pressed.bounds);
                    assert_eq!(rect_key(pressed.bounds), rect_key(highlight.bounds));
                    assert!((pressed.scale - 0.9 * drop.scale).abs() < 0.001);
                    assert!((pressed.radius - 0.9 * drop.radius).abs() < 0.001);
                    assert_eq!(
                        (
                            pressed.kind,
                            pressed.tint,
                            pressed.level,
                            pressed.accent,
                            pressed.bright
                        ),
                        (drop.kind, drop.tint, drop.level, drop.accent, drop.bright)
                    );

                    let index = before
                        .symbols
                        .iter()
                        .position(|symbol| {
                            let (x, y) = center(symbol.bounds);
                            let (drop_x, drop_y) = center(drop.bounds);
                            (x - drop_x).abs() < 0.001 && (y - drop_y).abs() < 0.001
                        })
                        .unwrap();
                    let symbol = before.symbols.remove(index);
                    let pressed_symbol = after.symbols.remove(index);
                    assert_shrunk(symbol.bounds, pressed_symbol.bounds);
                    assert_eq!(pressed_symbol.symbol, symbol.symbol);
                    assert_eq!(pressed_symbol.color, symbol.color);
                    if let Some((line, color)) = symbol.dipped {
                        let (pressed_line, pressed_color) = pressed_symbol.dipped.unwrap();
                        let y = center(symbol.bounds).1;
                        assert!((pressed_line - (y + 0.9 * (line - y))).abs() < 0.001);
                        assert_eq!(pressed_color, color);
                    } else {
                        assert_eq!(pressed_symbol.dipped, None);
                    }
                    assert_same_painting(&before, &after);

                    for material in [Material::Black, Material::Glass] {
                        assert_same_painting(
                            &paint(material, None),
                            &paint(material, Some(button)),
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_pressed_glyph_keeps_its_centre_when_it_has_no_filled_symbol() {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Expanded;
        scene.media.as_mut().unwrap().repeat = Some(RepeatMode::One);
        let pill = Pill::EXPANDED;
        let paint = |pressed| {
            scene.painting_with_press(pill, 1.0, pill.radius, false, Material::Liquid, pressed)
        };
        let mut before = paint(None);
        let mut after = paint(Some(DropButton::Media(MediaButton::Repeat)));
        let icon = before
            .texts
            .iter()
            .position(|run| run.text == ICON_REPEAT_ONE)
            .unwrap();
        let icon_before = before.texts.remove(icon);
        let icon_after = after.texts.remove(icon);
        assert_eq!(icon_after.text, icon_before.text);
        assert_shrunk(icon_before.bounds, icon_after.bounds);
        assert!((icon_after.size - 0.9 * icon_before.size).abs() < 0.001);
    }

    fn assert_shrunk(before: Bounds, after: Bounds) {
        let (x, y) = center(before);
        let (after_x, after_y) = center(after);
        assert!((after_x - x).abs() < 0.001);
        assert!((after_y - y).abs() < 0.001);
        assert!((after.width - 0.9 * before.width).abs() < 0.001);
        assert!((after.height - 0.9 * before.height).abs() < 0.001);
    }

    fn rect_key(bounds: Bounds) -> [f32; 4] {
        [bounds.x, bounds.y, bounds.width, bounds.height]
    }

    fn assert_same_painting(a: &Painting<'_>, b: &Painting<'_>) {
        macro_rules! runs {
            ($field:ident, $key:expr) => {{
                assert_eq!(a.$field.len(), b.$field.len(), stringify!($field));
                for (a, b) in a.$field.iter().zip(&b.$field) {
                    assert_eq!($key(a), $key(b), stringify!($field));
                }
            }};
        }
        let shape = |r: &ShapeRun| (rect_key(r.bounds), r.radius, r.fill, r.border);
        let text = |r: &TextRun<'_>| {
            (
                r.text.to_owned(),
                rect_key(r.bounds),
                r.size,
                r.bold,
                r.opacity,
                r.align as u8,
                r.font as u8,
                r.even_digits,
            )
        };
        runs!(shapes, shape);
        runs!(clipped, |(r, bounds, radius): &(ShapeRun, Bounds, f32)| (
            shape(r),
            rect_key(*bounds),
            *radius
        ));
        runs!(drops, |r: &DropRun| (
            rect_key(r.bounds),
            r.radius,
            r.scale,
            r.tint,
            r.kind,
            r.level,
            r.accent,
            r.bright
        ));
        runs!(symbols, |r: &SymbolRun| (
            r.symbol,
            rect_key(r.bounds),
            r.color,
            r.dipped
        ));
        runs!(outlines, |r: &OutlineRun| (
            rect_key(r.bounds),
            r.radius,
            r.width,
            r.color,
            r.fraction,
            r.dash,
            r.open_top
        ));
        runs!(codes, |r: &CodeRun<'_>| (
            rect_key(r.bounds),
            std::ptr::from_ref(r.code)
        ));
        runs!(texts, text);
        runs!(colored, |(r, color): &(TextRun<'_>, [f32; 3])| (
            text(r),
            *color
        ));
        runs!(bars, |r: &BarRun| (rect_key(r.bounds), r.opacity, r.rgb));
        runs!(rings, |r: &RingRun| (
            r.center_x,
            r.center_y,
            r.radius,
            r.width,
            r.fraction,
            r.opacity,
            r.track_color
        ));
        runs!(images, |r: &ImageRun<'_>| (
            Arc::as_ptr(r.encoded),
            r.x,
            r.y,
            r.size,
            r.radius
        ));
        runs!(owned_labels, |(text, bounds): &(String, Bounds)| (
            text.clone(),
            rect_key(*bounds)
        ));
        runs!(owned_colored_labels, |(text, bounds, color): &(
            String,
            Bounds,
            [f32; 3]
        )| (
            text.clone(),
            rect_key(*bounds),
            *color
        ));
        runs!(
            owned_texts,
            |(text, bounds, size, bold, opacity, align): &(
                String,
                Bounds,
                f32,
                bool,
                f32,
                Align
            )| (
                text.clone(),
                rect_key(*bounds),
                *size,
                *bold,
                *opacity,
                *align as u8
            )
        );
    }

    use super::*;

    #[test]
    fn n2_indicator_fallback_is_localized() {
        assert_eq!(
            indicator_fallback(Some(Icon::Brightness), Language::English),
            "Screen brightness"
        );
        assert_eq!(
            indicator_fallback(Some(Icon::Brightness), Language::Turkish),
            "Ekran parlakl\u{131}\u{11f}\u{131}"
        );
    }

    fn icon_count(painting: &Painting<'_>) -> usize {
        painting
            .texts
            .iter()
            .chain(painting.colored.iter().map(|(run, _)| run))
            .filter(|run| matches!(run.font, Font::Icons))
            .count()
            + painting.symbols.len()
    }

    #[test]
    fn liquid_scene_icons_keep_unmapped_glyphs() {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Expanded;
        let media = scene.media.as_mut().unwrap();
        media.sides = Sides::Jumps;
        media.repeat = Some(RepeatMode::One);

        let pill = Pill::EXPANDED;
        let paint = |material| scene.painting(pill, 1.0, pill.radius, false, material);
        let glass = paint(Material::Glass);
        let liquid = paint(Material::Liquid);
        assert_eq!(icon_count(&liquid), icon_count(&glass) + 1);
        assert!(liquid.symbols.iter().any(|run| run.symbol == Symbol::Pause));
        for glyph in [ICON_BACK_10, ICON_FORWARD_30, ICON_REPEAT_ONE] {
            assert!(liquid.texts.iter().any(|run| run.text == glyph));
        }
    }

    fn check_liquid_icons(black: &Painting<'_>, glass: &Painting<'_>, liquid: &Painting<'_>) {
        for painting in [black, glass] {
            assert!(painting.drops.is_empty());
            assert!(painting.symbols.is_empty());
        }
        assert!(icon_count(glass) > 0);
        assert!(icon_count(liquid) >= icon_count(glass));
        assert!(!liquid.symbols.is_empty());
    }

    fn check_scene_icons(scene: &Scene, pill: Pill) {
        let paint = |material| scene.painting(pill, 1.0, pill.radius, false, material);
        check_liquid_icons(
            &paint(Material::Black),
            &paint(Material::Glass),
            &paint(Material::Liquid),
        );
    }

    #[test]
    fn liquid_icons_cover_music_compact_alert_and_bubble() {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Expanded;
        check_scene_icons(&scene, Pill::EXPANDED);
        scene.media = None;
        scene.icon = Some(Icon::Camera);
        scene.presentation = Presentation::Compact;
        check_scene_icons(&scene, Pill::COMPACT);
        scene.presentation = Presentation::Alert;
        check_scene_icons(&scene, Pill::ALERT);

        let bubble = Bubble::Symbol(Icon::Camera);
        let paint = |material| bubble_painting(&bubble, Pill::BUBBLE.width, 1.0, material);
        check_liquid_icons(
            &paint(Material::Black),
            &paint(Material::Glass),
            &paint(Material::Liquid),
        );
    }

    fn center(bounds: Bounds) -> (f32, f32) {
        (
            bounds.x + bounds.width / 2.0,
            bounds.y + bounds.height / 2.0,
        )
    }

    fn check_drop_spacing(painting: &Painting<'_>, pill: Pill) {
        for (index, drop) in painting.drops.iter().enumerate() {
            let (x, y) = center(drop.bounds);
            let dx = x - x.clamp(pill.radius, pill.width - pill.radius);
            let dy = y - y.clamp(pill.radius, pill.height - pill.radius);
            assert!(dx.hypot(dy) + drop.radius <= pill.radius);
            for other in &painting.drops[..index] {
                let (other_x, other_y) = center(other.bounds);
                assert!((x - other_x).hypot(y - other_y) >= drop.radius + other.radius);
            }
        }
    }

    #[test]
    fn liquid_media_drops_follow_transport_and_show_active_switches() {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Expanded;
        let pill = Pill::EXPANDED;
        fn paint(scene: &Scene) -> Painting<'_> {
            let pill = Pill::EXPANDED;
            scene.painting(pill, 1.0, pill.radius, false, Material::Liquid)
        }
        let media = scene.media.as_mut().unwrap();
        media.shuffle = Some(true);
        media.repeat = Some(RepeatMode::All);
        media.can_previous = false;
        {
            let painting = paint(&scene);
            assert_eq!(painting.drops.len(), 6);
            check_drop_spacing(&painting, pill);
            assert_eq!(
                painting
                    .drops
                    .iter()
                    .filter(|drop| matches!(drop.kind, DropKind::Main))
                    .count(),
                1
            );
            let hit = |drop: &DropRun| {
                let (x, y) = center(drop.bounds);
                MediaButton::at(x, y)
            };
            for (button, radius) in [
                (MediaButton::Previous, 19.0),
                (MediaButton::PlayPause, 23.0),
                (MediaButton::Next, 19.0),
                (MediaButton::Shuffle, 16.0),
                (MediaButton::Repeat, 16.0),
            ] {
                let drop = painting
                    .drops
                    .iter()
                    .find(|drop| hit(drop) == Some(button))
                    .unwrap();
                assert_eq!(center(drop.bounds), (button.center_x(), MEDIA_BUTTON_Y));
                assert_eq!(drop.radius, radius);
                match button {
                    MediaButton::Shuffle | MediaButton::Repeat => {
                        assert!(matches!(drop.kind, DropKind::Lit));
                        assert!(painting.bars.iter().any(|bar| {
                            let (x, y) = center(bar.bounds);
                            x == button.center_x()
                                && (MEDIA_BUTTON_Y..MEDIA_BUTTON_Y + radius).contains(&y)
                        }));
                    }
                    MediaButton::Previous => assert_eq!(drop.tint, [UNAVAILABLE_OPACITY; 3]),
                    _ => {}
                }
            }
            assert!(painting.symbols.iter().any(|run| {
                run.symbol == Symbol::Previous && run.color[3] == UNAVAILABLE_OPACITY
            }));
            assert!(painting.symbols.iter().any(|run| {
                run.symbol == Symbol::Pause && run.color == [0.09, 0.075, 0.12, 1.0]
            }));
            check_home_drop(&painting);
        }
        let media = scene.media.as_mut().unwrap();
        media.shuffle = Some(false);
        media.repeat = Some(RepeatMode::Off);
        {
            let painting = paint(&scene);
            assert_eq!(painting.drops.len(), 6);
            assert!(painting.bars.is_empty());
            assert!(
                !painting
                    .drops
                    .iter()
                    .any(|drop| matches!(drop.kind, DropKind::Lit))
            );
        }
        let media = scene.media.as_mut().unwrap();
        media.shuffle = None;
        media.repeat = None;
        assert_eq!(paint(&scene).drops.len(), 4);
    }

    #[test]
    fn vivid_music_uses_the_cover_for_play_and_active_modes() {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Expanded;
        scene.liquid_look = LiquidLook::Vivid;
        let cover: Arc<[u8]> = Arc::from([1, 2, 3]);
        scene.media.as_mut().unwrap().artwork = Some(cover.clone());
        let accent = [255, 255, 255];
        scene.set_artwork_accent(&cover, accent);
        let media = scene.media.as_mut().unwrap();
        media.shuffle = Some(true);
        media.repeat = Some(RepeatMode::One);
        let pill = Pill::EXPANDED;
        let drops = |scene: &Scene, material| {
            scene
                .painting(pill, 1.0, pill.radius, false, material)
                .drops
                .into_iter()
                .map(|drop| {
                    let (x, y) = center(drop.bounds);
                    (
                        MediaButton::at(x, y),
                        drop.kind,
                        drop.tint,
                        drop.level,
                        drop.accent,
                    )
                })
                .collect::<Vec<_>>()
        };
        let vivid = drops(&scene, Material::Liquid);
        for (button, kind, tint, level, color) in vivid {
            let (expected_kind, expected_color) = match button {
                Some(MediaButton::PlayPause) => (DropKind::Main, Some(accent)),
                Some(MediaButton::Shuffle | MediaButton::Repeat) => (DropKind::Lit, Some(accent)),
                _ => (DropKind::Clear, None),
            };
            assert_eq!(
                (kind, tint, level, color),
                (expected_kind, [1.0; 3], None, expected_color)
            );
        }
        let paint = scene.painting(pill, 1.0, pill.radius, false, Material::Liquid);
        assert!(
            paint
                .symbols
                .iter()
                .any(|run| { run.symbol == Symbol::Pause && run.color == [1.0; 4] })
        );

        let media = scene.media.as_mut().unwrap();
        media.shuffle = Some(false);
        media.repeat = Some(RepeatMode::Off);
        assert_eq!(
            drops(&scene, Material::Liquid)
                .iter()
                .filter(|drop| drop.4.is_some())
                .count(),
            1
        );

        let mut clear = scene.clone();
        clear.liquid_look = LiquidLook::Clear;
        for material in [Material::Black, Material::Glass] {
            assert_eq!(drops(&scene, material), drops(&clear, material));
            assert!(drops(&scene, material).is_empty());
        }
        let clear_drops = drops(&clear, Material::Liquid);
        let mut no_accent = scene.clone();
        no_accent.media.as_mut().unwrap().artwork_accent = None;
        assert_eq!(drops(&no_accent, Material::Liquid), clear_drops);
        let mut no_cover = scene.clone();
        no_cover.media.as_mut().unwrap().artwork = None;
        assert_eq!(drops(&no_cover, Material::Liquid), clear_drops);
        scene.media.as_mut().unwrap().is_music = false;
        assert_eq!(drops(&scene, Material::Liquid), clear_drops);
        let fallback = scene.painting(pill, 1.0, pill.radius, false, Material::Liquid);
        assert!(
            fallback.symbols.iter().any(|run| {
                run.symbol == Symbol::Pause && run.color == [0.09, 0.075, 0.12, 1.0]
            })
        );
    }

    fn check_home_drop(painting: &Painting<'_>) {
        assert!(painting.drops.iter().any(|drop| {
            let (x, y) = center(drop.bounds);
            drop.radius == 17.0 && island_core::layout::on_home_shortcut(x, y)
        }));
    }

    #[test]
    fn liquid_timer_drops_stay_within_reach() {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Expanded;
        scene.media = None;
        scene.title = "05:00".into();
        let pill = Pill::EXPANDED;
        for has_controls in [true, false] {
            scene.timer = Some(TimerView {
                has_controls,
                running: true,
                left: Some(500),
            });
            let painting = scene.painting(pill, 1.0, pill.radius, false, Material::Liquid);
            assert_eq!(painting.drops.len(), if has_controls { 3 } else { 1 });
            assert_eq!(painting.shapes.len(), 1);
            assert_eq!(painting.shapes[0].fill, [0.0, 0.0, 0.0, 0.45]);
            assert_eq!(painting.outlines[0].color, [1.0, 1.0, 1.0, 0.16]);
            assert_eq!(painting.outlines[1].color, [1.0; 4]);
            assert!(painting.drops.iter().all(|drop| {
                drop.kind == DropKind::Clear
                    && drop.tint == [1.0; 3]
                    && drop.level.is_none()
                    && drop.accent.is_none()
            }));
            check_drop_spacing(&painting, pill);
            check_home_drop(&painting);
            if has_controls {
                for button in TimerButton::ALL {
                    let drop = painting
                        .drops
                        .iter()
                        .find(|drop| {
                            let (x, y) = center(drop.bounds);
                            TimerButton::at(x, y) == Some(button)
                        })
                        .unwrap();
                    assert_eq!(center(drop.bounds), (button.center_x(), 78.0));
                    assert_eq!(drop.radius, 26.0);
                    assert!((TIMER_RING_Y - TIMER_BUTTON_SIZE / 2.0 - drop.bounds.y) <= 7.0);
                }
                for label in ["Stop", "Pause"] {
                    assert!(painting.colored.iter().any(|(run, _)| {
                        run.text == label && run.size == 11.0 && run.bold && run.bounds.y >= 104.0
                    }));
                }
            }
        }
    }

    #[test]
    fn liquid_quick_drops_follow_targets_and_values() {
        let mut view = quick_view(QuickPage::Main);
        view.wifi = RadioState::On;
        view.bluetooth = RadioState::Off;
        view.privacy = true;
        let mut scene = playing_music(false);
        let pill = Pill::EXPANDED;
        for (volume, brightness, focused) in [
            (Some((42, false)), Some(75), QuickTarget::Privacy),
            (
                Some((42, true)),
                Some(0),
                QuickTarget::Control(QuickControl::Volume),
            ),
            (None, None, QuickTarget::Settings),
        ] {
            view.volume = volume;
            view.brightness = brightness;
            view.focused = Some(focused);
            scene.panel = Some(PanelView::QuickControls(view.clone()));
            let painting = scene.painting(pill, 1.0, pill.radius, false, Material::Liquid);
            assert_eq!(painting.drops.len(), QuickTarget::ALL.len());
            check_drop_spacing(&painting, pill);
            for target in QuickTarget::ALL {
                let drop = painting
                    .drops
                    .iter()
                    .find(|drop| {
                        let (x, y) = center(drop.bounds);
                        QuickTarget::at(x, y) == Some(target)
                    })
                    .unwrap();
                let (radius, level) = match target {
                    QuickTarget::Control(QuickControl::Volume) => (
                        25.0,
                        volume.and_then(|(percent, muted)| {
                            (!muted).then_some(f32::from(percent) / 100.0)
                        }),
                    ),
                    QuickTarget::Control(QuickControl::Brightness) => {
                        (25.0, brightness.map(|percent| f32::from(percent) / 100.0))
                    }
                    QuickTarget::Control(_) => (25.0, None),
                    _ => (17.0, None),
                };
                assert_eq!(drop.level, level);
                assert_eq!(drop.tint, [1.0; 3]);
                assert_eq!(drop.accent, None);
                assert_eq!(drop.radius, radius);
                assert_eq!(
                    matches!(drop.kind, DropKind::Lit),
                    target == QuickTarget::Control(QuickControl::Wifi)
                );
                if target == focused {
                    assert_eq!(painting.outlines.len(), 1);
                    assert_eq!(painting.outlines[0].radius, radius);
                    assert_eq!(center(painting.outlines[0].bounds), center(drop.bounds));
                }
            }
            let expected = if volume.is_some_and(|(_, muted)| muted) {
                Symbol::Muted
            } else {
                Symbol::Volume
            };
            assert!(painting.symbols.iter().any(|run| run.symbol == expected));
            assert!(
                painting
                    .symbols
                    .iter()
                    .any(|run| run.symbol == Symbol::Locked)
            );
            assert!(
                painting
                    .bars
                    .iter()
                    .any(|bar| bar.rgb == Some([255, 159, 10]))
            );
        }
    }

    #[test]
    fn vivid_timer_colors_only_the_buttons_and_filled_ring() {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Expanded;
        scene.liquid_look = LiquidLook::Vivid;
        scene.media = None;
        scene.timer = Some(TimerView {
            has_controls: true,
            running: true,
            left: Some(580),
        });
        let pill = Pill::EXPANDED;
        let paint = scene.painting(pill, 1.0, pill.radius, false, Material::Liquid);
        for drop in &paint.drops {
            let (x, y) = center(drop.bounds);
            let accent = match TimerButton::at(x, y) {
                Some(TimerButton::Cancel) => Some([255, 92, 86]),
                Some(TimerButton::Toggle) => Some([255, 159, 10]),
                None => None,
            };
            assert_eq!(drop.accent, accent);
        }
        assert_eq!(
            paint
                .drops
                .iter()
                .filter(|drop| drop.accent.is_some())
                .count(),
            2
        );
        assert_eq!(paint.outlines[0].color, [1.0, 1.0, 1.0, 0.16]);
        assert_eq!(
            paint.outlines[1].color,
            [1.0, 159.0 / 255.0, 10.0 / 255.0, 1.0]
        );
        assert_eq!(paint.outlines[1].fraction, 0.58);
    }

    #[test]
    fn vivid_quick_controls_color_only_radios_on_and_liquid_levels() {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Expanded;
        scene.liquid_look = LiquidLook::Vivid;
        let pill = Pill::EXPANDED;
        let mut view = quick_view(QuickPage::Main);
        for state in [RadioState::On, RadioState::Off, RadioState::Unknown] {
            view.wifi = state;
            view.bluetooth = state;
            let on = state == RadioState::On;
            view.volume = Some((72, !on));
            view.brightness = Some(if on { 80 } else { 0 });
            scene.panel = Some(PanelView::QuickControls(view.clone()));
            let paint = scene.painting(pill, 1.0, pill.radius, false, Material::Liquid);
            assert_eq!(paint.drops.len(), QuickTarget::ALL.len());
            for drop in &paint.drops {
                let (x, y) = center(drop.bounds);
                let (accent, level) = match QuickTarget::at(x, y).unwrap() {
                    QuickTarget::Control(QuickControl::Wifi | QuickControl::Bluetooth) if on => {
                        (Some([64, 156, 255]), None)
                    }
                    QuickTarget::Control(QuickControl::Volume) if on => {
                        (Some([182, 120, 255]), Some(0.72))
                    }
                    QuickTarget::Control(QuickControl::Brightness) if on => {
                        (Some([255, 204, 64]), Some(0.8))
                    }
                    QuickTarget::Control(QuickControl::Brightness) => (None, Some(0.0)),
                    _ => (None, None),
                };
                assert_eq!((drop.accent, drop.level), (accent, level));
            }
        }
    }

    fn quick_view(page: QuickPage) -> QuickControlsView {
        QuickControlsView {
            page,
            focused: None,
            calendar: island_core::scheduler::QuickCalendarView {
                state: CalendarState::NotSet,
                coming: Vec::new(),
            },
            presets: TIMER_PRESETS,
            mode: StartMode::Timer,
            modes_offered: true,
            volume: Some((42, false)),
            brightness: Some(75),
            wifi: RadioState::Unknown,
            bluetooth: RadioState::Unknown,
            privacy: false,
        }
    }

    #[test]
    fn known_volume_and_brightness_draw_a_slider_not_the_settings_button() {
        let canvas = Canvas {
            scale: 1.0,
            width: 400.0,
            height: 170.0,
            corner: 42.0,
            notch: false,
            liquid: false,
            vivid: false,
        };
        for (page, button) in [
            (QuickPage::Volume, "Open Windows sound settings"),
            (QuickPage::Brightness, "Open Windows display settings"),
        ] {
            for level in [None, Some(0), Some(42), Some(100)] {
                let mut view = quick_view(page);
                view.volume = level.map(|level| (level, false));
                view.brightness = level;
                let painting = quick_controls_panel(&view, &canvas, Language::English, false);
                assert_eq!(
                    painting.texts.iter().any(|text| text.text == button),
                    level.is_none(),
                    "{page:?} {level:?}"
                );
                assert_eq!(painting.owned_labels.len(), usize::from(level.is_some()));
            }
        }
    }

    #[test]
    fn g1_panel_background_follows_material() {
        assert_eq!(panel_background(true, false), None);
        assert_eq!(panel_background(true, true), None);
        assert_eq!(panel_background(false, false), Some([0.0, 0.0, 0.0, 1.0]));
        assert_eq!(panel_background(false, true), Some(TIMER_BACKGROUND));
    }

    #[test]
    fn g1_glass_painting_has_no_full_canvas_opaque_shape() {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Expanded;
        scene.media = None;
        scene.icon = Some(Icon::Timer);
        scene.title = "05:00".into();
        scene.timer = Some(TimerView {
            running: true,
            has_controls: true,
            left: Some(500),
        });

        let pill = Pill::EXPANDED;
        let covers_canvas = |shape: &ShapeRun| {
            let bounds = shape.bounds;
            shape.fill[3] == 1.0
                && bounds.x <= 0.0
                && bounds.y <= 0.0
                && bounds.x + bounds.width >= pill.width
                && bounds.y + bounds.height >= pill.height
        };
        for page in [
            Some(QuickPage::Main),
            Some(QuickPage::Timer),
            Some(QuickPage::Calendar),
            Some(QuickPage::Volume),
            Some(QuickPage::Brightness),
            None,
        ] {
            scene.panel = page.map(|page| PanelView::QuickControls(quick_view(page)));
            let black = scene.painting(pill, 1.0, pill.radius, false, Material::Black);
            let glass = scene.painting(pill, 1.0, pill.radius, false, Material::Glass);
            let liquid = scene.painting(pill, 1.0, pill.radius, false, Material::Liquid);
            check_liquid_icons(&black, &glass, &liquid);
            if page.is_some_and(|page| page != QuickPage::Main) {
                assert!(liquid.drops.is_empty(), "{page:?}");
            }
            assert!(covers_canvas(&black.shapes[0]), "{page:?}");
            assert!(!glass.shapes.iter().any(covers_canvas), "{page:?}");
            assert_eq!(black.shapes.len(), glass.shapes.len() + 1, "{page:?}");
        }
    }

    #[test]
    fn quick_timer_controls_fit_at_supported_scales_and_keep_focus() {
        let mut view = QuickControlsView {
            page: QuickPage::Timer,
            focused: Some(QuickTarget::TimerPreset(3)),
            calendar: island_core::scheduler::QuickCalendarView {
                state: CalendarState::NotSet,
                coming: Vec::new(),
            },
            presets: [5, 10, 15, 720],
            mode: StartMode::Timer,
            modes_offered: true,
            volume: None,
            brightness: None,
            wifi: RadioState::Unknown,
            bluetooth: RadioState::Unknown,
            privacy: false,
        };
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let canvas = Canvas {
                scale,
                width: 400.0,
                height: 170.0,
                corner: 42.0,
                notch: false,
                liquid: false,
                vivid: false,
            };
            let painting = quick_controls_panel(&view, &canvas, Language::Turkish, false);
            assert_eq!(painting.owned_colored_labels.len(), 4);
            assert_eq!(painting.owned_colored_labels[3].0, "720 dk");
            assert_eq!(painting.outlines.len(), 1);
            assert!(
                painting
                    .colored
                    .iter()
                    .any(|(text, color)| text.text == StartMode::Timer.label()
                        && *color == super::super::tokens::PRIMARY)
            );
            for (_, bounds, _) in &painting.owned_colored_labels {
                assert!(bounds.x >= 0.0 && bounds.x + bounds.width <= canvas.width * scale);
                assert!(bounds.y >= 0.0 && bounds.y + bounds.height <= canvas.height * scale);
            }
            for shape in &painting.shapes {
                assert!(
                    shape.bounds.x >= 0.0
                        && shape.bounds.x + shape.bounds.width <= canvas.width * scale + 0.01
                );
                assert!(
                    shape.bounds.y >= 0.0
                        && shape.bounds.y + shape.bounds.height <= canvas.height * scale + 0.01
                );
            }
        }
        view.modes_offered = false;
        let canvas = Canvas {
            scale: 1.0,
            width: 400.0,
            height: 170.0,
            corner: 42.0,
            notch: false,
            liquid: false,
            vivid: false,
        };
        let painting = quick_controls_panel(&view, &canvas, Language::Turkish, false);
        assert_eq!(painting.owned_colored_labels.len(), 4);
        assert!(
            !painting
                .colored
                .iter()
                .any(|(run, _)| run.text == StartMode::Focus.label())
        );
    }

    #[test]
    fn expanded_timer_paints_readable_states_and_targets_at_supported_scales() {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Expanded;
        scene.media = None;
        scene.icon = Some(Icon::Timer);
        for running in [true, false] {
            scene.timer = Some(TimerView {
                running,
                has_controls: true,
                left: Some(500),
            });
            for title in ["05:00", "12:00:00"] {
                scene.title = title.into();
                for scale in [1.0, 1.25, 1.5, 2.0] {
                    let painting = scene.painting(
                        Pill::EXPANDED.scaled(scale),
                        scale,
                        Pill::EXPANDED.radius,
                        false,
                        Material::Black,
                    );
                    assert_eq!(painting.rings.len(), 1);
                    assert!(
                        painting
                            .colored
                            .iter()
                            .any(|(run, _)| run.text == title && run.even_digits)
                    );
                    assert!(
                        painting
                            .colored
                            .iter()
                            .any(|(run, _)| run.text == if running { "Pause" } else { "Resume" })
                    );
                    assert!(painting.colored.iter().any(|(run, _)| run.text == "Stop"));
                    for (run, _) in &painting.colored {
                        assert!(
                            run.bounds.x >= 0.0
                                && run.bounds.x + run.bounds.width
                                    <= Pill::EXPANDED.width * scale + 0.01
                        );
                        assert!(
                            run.bounds.y >= 0.0
                                && run.bounds.y + run.bounds.height
                                    <= Pill::EXPANDED.height * scale + 0.01
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn quick_controls_paint_six_buttons_inside_the_panel_at_supported_scales() {
        let view = island_core::scheduler::QuickControlsView {
            page: QuickPage::Main,
            focused: None,
            calendar: island_core::scheduler::QuickCalendarView {
                state: CalendarState::NotSet,
                coming: Vec::new(),
            },
            presets: TIMER_PRESETS,
            mode: StartMode::Focus,
            modes_offered: true,
            volume: None,
            brightness: None,
            wifi: RadioState::Unknown,
            bluetooth: RadioState::Unknown,
            privacy: false,
        };
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let canvas = Canvas {
                scale,
                width: 400.0,
                height: 170.0,
                corner: 42.0,
                notch: false,
                liquid: false,
                vivid: false,
            };
            let painting = quick_controls_panel(&view, &canvas, Language::Turkish, false);
            assert_eq!(painting.shapes.len(), 7);
            assert_eq!(painting.texts.len(), 17);
            for shape in painting.shapes.iter().skip(1) {
                assert!(
                    shape.bounds.x >= 0.0
                        && shape.bounds.x + shape.bounds.width <= canvas.width * scale
                );
                assert!(
                    shape.bounds.y >= 0.0
                        && shape.bounds.y + shape.bounds.height <= canvas.height * scale
                );
            }
            for text in &painting.texts {
                assert!(
                    text.bounds.x >= 0.0
                        && text.bounds.x + text.bounds.width <= canvas.width * scale
                );
            }
        }
    }

    #[test]
    fn quick_controls_keep_confirmed_levels_at_each_scale() {
        let view = QuickControlsView {
            page: QuickPage::Main,
            focused: Some(QuickTarget::Control(QuickControl::Volume)),
            calendar: island_core::scheduler::QuickCalendarView {
                state: CalendarState::NotSet,
                coming: Vec::new(),
            },
            presets: TIMER_PRESETS,
            mode: StartMode::Timer,
            modes_offered: false,
            volume: Some((42, false)),
            brightness: Some(75),
            wifi: RadioState::On,
            bluetooth: RadioState::Unknown,
            privacy: false,
        };
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let canvas = Canvas {
                scale,
                width: 400.0,
                height: 170.0,
                corner: 42.0,
                notch: false,
                liquid: false,
                vivid: false,
            };
            let painting = quick_controls_panel(&view, &canvas, Language::Turkish, false);
            assert_eq!(painting.outlines.len(), 1);
            assert_eq!(painting.owned_texts.len(), 2);
            for (_, bounds, size, bold, opacity, _) in &painting.owned_texts {
                assert!(bounds.x >= 0.0 && bounds.x + bounds.width <= canvas.width * scale);
                assert!(bounds.y >= 0.0 && bounds.y + bounds.height <= canvas.height * scale);
                assert!((*size - 9.0 * scale).abs() < 0.01);
                assert!(!bold);
                assert!((*opacity - 0.6).abs() < 0.01);
            }
        }
    }

    fn playing_music(wave_visible: bool) -> Scene {
        Scene {
            preferences: PresentationPreferences::default(),
            liquid_look: LiquidLook::default(),
            presentation: Presentation::Compact,
            wave_visible,
            clock: None,
            leading: "Example song title".into(),
            trailing: String::new(),
            title: String::new(),
            detail: String::new(),
            media: Some(MediaScene {
                artwork: None,
                artwork_accent: None,
                playing: true,
                shuffle: None,
                repeat: None,
                sides: Sides::Tracks,
                is_music: true,
                can_previous: true,
                can_next: true,
                timing: None,
            }),
            icon: None,
            level: None,
            indicator_alert: false,
            indicator_context: None,
            timer: None,
            home: None,
            hideable: false,
            fit: DEFAULT_FIT,
            preview: None,
            panel: None,
            transfer: None,
            agents: None,
            reveal: false,
            companion: None,
        }
    }

    fn agent_row(
        app: island_core::agents::AgentApp,
        state: island_core::agents::AgentState,
        since: i64,
        project: &str,
        name: &str,
    ) -> island_core::agents::AgentRow {
        island_core::agents::AgentRow {
            app,
            id: project.into(),
            state,
            since,
            project: project.into(),
            name: name.into(),
            link: island_core::agents::AgentLink::None,
        }
    }

    fn agent_frame(rows: Vec<island_core::agents::AgentRow>, more: usize) -> Frame {
        use island_core::agents::{AgentState, AgentsView};

        let mut island = island_core::Island::default();
        island.set_agents(
            Some(AgentsView {
                waiting: rows
                    .iter()
                    .filter(|row| row.state == AgentState::Waiting)
                    .count(),
                working: rows
                    .iter()
                    .filter(|row| row.state == AgentState::Working)
                    .count(),
                private: rows
                    .iter()
                    .all(|row| row.project.is_empty() && row.name.is_empty()),
                rows,
                more,
            }),
            0,
        );
        let mut frame = island.frame(0);
        frame.presentation = Presentation::Expanded;
        frame
    }

    fn agent_scene(frame: &Frame, now: Millis) -> Scene {
        let clock = ClockText {
            time: String::new(),
            date: String::new(),
        };
        Scene::new(frame, &clock, now, None, false)
    }

    #[test]
    fn app_and_state_are_never_cut_at_any_text_scale() {
        use super::super::text::Painter;
        use island_core::agents::{AgentApp::Claude, AgentState::Working};
        use windows::UI::Composition::Compositor;
        use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize};

        // The painter only creates offscreen resources for this test.
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.unwrap();
        let _queue = crate::render::create_dispatcher_queue().unwrap();
        let painter = Painter::new(&Compositor::new().unwrap()).unwrap();
        let mut cut = Vec::new();
        for text_scale in [1.0, 1.15, 1.35] {
            painter.set_text_scale(text_scale);
            for labels in [
                ["23 h 59 min", "365 d 23 h", "ready", "needs you"],
                [
                    "23 sa 59 dk",
                    "365 g 23 sa",
                    "yan\u{131}t haz\u{131}r",
                    "seni bekliyor",
                ],
            ] {
                let rows = vec![agent_row(Claude, Working, 0, "Garden", "Seeds"); labels.len()];
                let mut scene = agent_scene(&agent_frame(rows, 0), 0);
                for (row, label) in scene.agents.as_mut().unwrap().rows.iter_mut().zip(labels) {
                    row.label = label.into();
                }
                let painting = scene.painting_at_text_scale(
                    Pill::EXPANDED,
                    1.0,
                    42.0,
                    false,
                    Material::Black,
                    text_scale,
                );
                for run in &painting.texts {
                    if run.bold || run.even_digits {
                        let width = painter.measure(run.text, run.size, run.bold).unwrap();
                        if width > run.bounds.width {
                            cut.push((text_scale, run.text.to_owned(), width, run.bounds.width));
                        }
                    }
                }
            }
        }
        assert!(cut.is_empty(), "text wider than its column: {cut:?}");
    }

    #[test]
    fn a_long_name_stays_inside_its_column() {
        use island_core::agents::{AgentApp::Claude, AgentState::Working};
        let project = "A project whose name is longer than the space provided";
        let name = "A session whose name is also longer than the space provided";
        let frame = agent_frame(vec![agent_row(Claude, Working, 0, project, name)], 0);
        let scene = agent_scene(&frame, 86_399_999);
        for text_scale in [1.0, 1.35] {
            let painting = scene.painting_at_text_scale(
                Pill::EXPANDED,
                1.0,
                42.0,
                false,
                Material::Black,
                text_scale,
            );
            let text = |value| painting.texts.iter().find(|run| run.text == value).unwrap();
            let app = text("Claude");
            let project = text(project);
            let name = text(name);
            let state = painting.texts.last().unwrap();
            assert!(app.bold);
            assert_eq!(app.size, 12.5);
            assert!(app.bounds.x + app.bounds.width < project.bounds.x);
            assert!(project.bounds.x + project.bounds.width < name.bounds.x);
            assert!(name.bounds.x + name.bounds.width < state.bounds.x);
            assert_eq!(name.opacity, 0.7);
            assert!(state.bounds.x + state.bounds.width <= 340.0);
            assert!(matches!(state.align, Align::Trailing));
            assert!(state.even_digits);
            if text_scale == 1.0 {
                assert_eq!(app.bounds.width, 43.0);
                assert_eq!(state.bounds.width, 71.0);
            }
        }
    }

    #[test]
    fn a_row_without_a_name_gives_its_place_to_the_project() {
        use island_core::agents::{AgentApp::Claude, AgentState::Working};
        let rows = vec![
            agent_row(Claude, Working, 0, "Garden", "Seeds"),
            agent_row(Claude, Working, 0, "Orchard", ""),
        ];
        let scene = agent_scene(&agent_frame(rows, 0), 60_000);
        let painting = scene.painting(Pill::EXPANDED, 1.0, 42.0, false, Material::Black);
        let bounds = |value| {
            painting
                .texts
                .iter()
                .find(|run| run.text == value)
                .unwrap()
                .bounds
        };
        let wide = bounds("Orchard");
        assert_eq!(wide.x, bounds("Garden").x);
        assert_eq!(
            wide.x + wide.width,
            bounds("Seeds").x + bounds("Seeds").width
        );
        assert!(wide.width > bounds("Garden").width);
    }

    #[test]
    fn a_row_without_a_project_starts_with_the_name() {
        use island_core::agents::{AgentApp::Codex, AgentState::Waiting};
        let rows = vec![
            agent_row(Codex, Waiting, 0, "Garden", "Seeds"),
            agent_row(Codex, Waiting, 0, "", "Orchard"),
        ];
        let scene = agent_scene(&agent_frame(rows, 0), 60_000);
        let painting = scene.painting(Pill::EXPANDED, 1.0, 42.0, false, Material::Black);
        let bounds = |value| {
            painting
                .texts
                .iter()
                .find(|run| run.text == value)
                .unwrap()
                .bounds
        };
        assert_eq!(bounds("Orchard").x, bounds("Garden").x);
        let right = |b: Bounds| b.x + b.width;
        assert_eq!(right(bounds("Orchard")), right(bounds("Seeds")));
        assert_eq!(
            painting
                .shapes
                .iter()
                .filter(|s| s.border.is_some())
                .count(),
            2
        );
    }

    #[test]
    fn a_private_row_shows_only_app_and_state() {
        use island_core::agents::{AgentApp::Codex, AgentState::Working};
        let frame = agent_frame(vec![agent_row(Codex, Working, 0, "", "")], 0);
        let scene = agent_scene(&frame, 60_000);
        for material in [Material::Black, Material::Glass, Material::Liquid] {
            let painting = scene.painting(Pill::EXPANDED, 1.0, 42.0, false, material);
            let labels: Vec<_> = painting.texts.iter().map(|run| run.text).collect();
            assert_eq!(labels.len(), 2);
            assert_eq!(labels[0], "Codex");
            assert!(["1 min", "1 dk"].contains(&labels[1]));
            assert!(!painting.shapes.is_empty() || !painting.drops.is_empty());
        }
    }

    #[test]
    fn a_new_minute_repaints_the_list() {
        use island_core::agents::{AgentApp::Claude, AgentState::Working};
        let mut frame = agent_frame(vec![agent_row(Claude, Working, 0, "Garden", "Seeds")], 0);
        let before = agent_scene(&frame, 59_999);
        let after = agent_scene(&frame, 60_000);
        assert!(before == agent_scene(&frame, 59_998));
        assert!(before != after);
        assert_ne!(
            text_geometry(&before, Pill::EXPANDED),
            text_geometry(&after, Pill::EXPANDED)
        );
        assert!(before.differs_only_in_value(&after));
        frame.presentation = Presentation::Compact;
        assert!(agent_scene(&frame, 59_999) == agent_scene(&frame, 60_000));
    }

    fn text_geometry(scene: &Scene, pill: Pill) -> Vec<(String, u32, u32, u32, u32)> {
        scene
            .painting(pill, 1.0, pill.radius, false, Material::Black)
            .texts
            .iter()
            .map(|run| {
                (
                    run.text.to_owned(),
                    run.bounds.x.to_bits(),
                    run.bounds.y.to_bits(),
                    run.bounds.width.to_bits(),
                    run.bounds.height.to_bits(),
                )
            })
            .collect()
    }

    #[test]
    fn expanded_music_accent_colors_fill_and_scrub_knob_only() {
        let accent = Some([180, 90, 45]);
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Expanded;
        let media = scene.media.as_mut().unwrap();
        media.shuffle = Some(true);
        media.artwork_accent = accent;
        media.timing = Some(Timing {
            elapsed: "1:00".into(),
            remaining: "-2:00".into(),
            permille: 333,
            scrubbing: true,
        });

        let bars = |scene: &Scene, pill: Pill| {
            scene
                .painting(pill, 1.0, pill.radius, false, Material::Black)
                .bars
                .iter()
                .map(|bar| (bar.rgb, bar.opacity))
                .collect::<Vec<_>>()
        };
        let scrubbed = vec![(None, 0.2), (accent, 1.0), (accent, 1.0), (None, 1.0)];
        assert_eq!(bars(&scene, Pill::EXPANDED), scrubbed);

        scene.media.as_mut().unwrap().playing = false;
        assert_eq!(bars(&scene, Pill::EXPANDED), scrubbed);

        scene.media.as_mut().unwrap().is_music = false;
        assert_eq!(
            bars(&scene, Pill::EXPANDED),
            vec![(None, 0.2), (None, 1.0), (None, 1.0), (None, 1.0)]
        );

        let media = scene.media.as_mut().unwrap();
        media.is_music = true;
        let timing = media.timing.as_mut().unwrap();
        timing.scrubbing = false;
        timing.permille = 0;
        assert_eq!(
            bars(&scene, Pill::EXPANDED),
            vec![(None, 0.2), (accent, 1.0), (None, 1.0)]
        );

        scene.media.as_mut().unwrap().artwork_accent = None;
        assert_eq!(
            bars(&scene, Pill::EXPANDED),
            vec![(None, 0.2), (None, 1.0), (None, 1.0)]
        );

        let media = scene.media.as_mut().unwrap();
        media.artwork_accent = accent;
        media.timing = None;
        assert_eq!(bars(&scene, Pill::EXPANDED), vec![(None, 1.0)]);
        scene.presentation = Presentation::Compact;
        assert!(
            bars(&scene, Pill::COMPACT)
                .iter()
                .all(|bar| bar.0.is_none())
        );

        let canvas = Canvas {
            scale: 1.0,
            width: Pill::EXPANDED.width,
            height: Pill::EXPANDED.height + STRIP_HEIGHT,
            corner: Pill::EXPANDED.radius,
            notch: false,
            liquid: false,
            vivid: false,
        };
        let mut strip = Painting::default();
        music_strip(&mut strip, scene.media.as_ref().unwrap(), "Track", &canvas);
        assert_eq!(strip.bars.len(), 1);
        assert_eq!(strip.bars[0].rgb, None);
        assert_eq!(strip.bars[0].opacity, 0.12);

        scene.presentation = Presentation::Expanded;
        scene.media = None;
        scene.hideable = true;
        assert_eq!(bars(&scene, Pill::EXPANDED), vec![(None, 0.14)]);
    }

    #[test]
    fn artwork_accent_requires_primary_music_and_matching_identity() {
        let artwork: Arc<[u8]> = Arc::from([1, 2, 3]);
        let other: Arc<[u8]> = Arc::from([1, 2, 3]);
        let rgb = [120, 60, 30];
        let mut scene = playing_music(true);
        scene.media.as_mut().unwrap().artwork = Some(artwork.clone());
        scene.set_artwork_accent(&other, rgb);
        assert_eq!(scene.artwork_accent(), None);
        scene.media.as_mut().unwrap().is_music = false;
        scene.set_artwork_accent(&artwork, rgb);
        assert_eq!(scene.artwork_accent(), None);
        scene.media.as_mut().unwrap().is_music = true;
        scene.set_artwork_accent(&artwork.clone(), rgb);
        assert_eq!(scene.artwork_accent(), Some(rgb));
        scene.media.as_mut().unwrap().artwork_accent = None;
        scene.companion = Some(Companion::Strip {
            media: scene.media.take().unwrap(),
            text: "Track".into(),
        });
        scene.set_artwork_accent(&artwork, rgb);
        assert_eq!(scene.artwork_accent(), None);
        assert!(
            matches!(scene.companion, Some(Companion::Strip { media, .. }) if media.artwork_accent.is_none())
        );
    }

    #[test]
    fn accent_changes_scene_equality_but_timing_stays_in_place() {
        let mut before = playing_music(false);
        before.presentation = Presentation::Expanded;
        let media = before.media.as_mut().unwrap();
        media.artwork_accent = Some([180, 90, 45]);
        media.timing = Some(Timing {
            elapsed: "1:00".into(),
            remaining: "-2:00".into(),
            permille: 333,
            scrubbing: false,
        });

        let mut after = before.clone();
        after
            .media
            .as_mut()
            .unwrap()
            .timing
            .as_mut()
            .unwrap()
            .permille = 334;
        assert!(before != after);
        assert!(before.differs_only_in_value(&after));

        let mut after = before.clone();
        for accent in [None, Some([45, 90, 180])] {
            after.media.as_mut().unwrap().artwork_accent = accent;
            assert!(before != after);
            assert!(!before.differs_only_in_value(&after));
        }
    }

    #[test]
    fn feature_preferences_do_not_change_other_feature_paintings() {
        let mut scene = playing_music(true);
        scene.detail = "Artist".into();
        let media = text_geometry(&scene, Pill::COMPACT);
        for style in IndicatorStyle::ALL {
            scene.preferences.indicator_style = style;
            assert_eq!(text_geometry(&scene, Pill::COMPACT), media);
        }
        scene.presentation = Presentation::Level;
        scene.media = None;
        scene.level = Some(42);
        scene.preferences.indicator_style = IndicatorStyle::Edge;
        let pill = IndicatorStyle::Edge.level_layout().pill;
        let indicator = text_geometry(&scene, pill);
        for layout in MediaLayout::ALL {
            scene.preferences.media_layout = layout;
            assert_eq!(text_geometry(&scene, pill), indicator);
        }
        scene.presentation = Presentation::Expanded;
        scene.timer = Some(TimerView {
            running: true,
            has_controls: true,
            left: Some(500),
        });
        scene.title = "05:00".into();
        let timer = text_geometry(&scene, Pill::EXPANDED);
        scene.timer = None;
        scene.home = Some(HomeScene {
            today: "Today".into(),
            events: Vec::new(),
            calendar: CalendarState::NotSet,
            mode: StartMode::Timer,
            modes_offered: true,
            presets: TIMER_PRESETS,
        });
        let home = text_geometry(&scene, Pill::EXPANDED);
        for style in IndicatorStyle::ALL {
            for layout in MediaLayout::ALL {
                scene.preferences = PresentationPreferences {
                    indicator_style: style,
                    media_layout: layout,
                };
                assert_eq!(text_geometry(&scene, Pill::EXPANDED), home);
                scene.home = None;
                scene.timer = Some(TimerView {
                    running: true,
                    has_controls: true,
                    left: Some(500),
                });
                assert_eq!(text_geometry(&scene, Pill::EXPANDED), timer);
                scene.timer = None;
                scene.home = Some(HomeScene {
                    today: "Today".into(),
                    events: Vec::new(),
                    calendar: CalendarState::NotSet,
                    mode: StartMode::Timer,
                    modes_offered: true,
                    presets: TIMER_PRESETS,
                });
            }
        }
    }

    #[test]
    fn media_layouts_show_only_known_information_and_keep_controls() {
        for layout in MediaLayout::ALL {
            for playing in [false, true] {
                let mut scene = playing_music(true);
                scene.preferences.media_layout = layout;
                scene.title = "Track".into();
                scene.detail = "Artist".into();
                scene.media.as_mut().unwrap().playing = playing;
                let compact = scene.painting(
                    Pill::COMPACT,
                    1.0,
                    Pill::COMPACT.radius,
                    false,
                    Material::Black,
                );
                assert_eq!(
                    compact.texts.iter().any(|run| run.text == "Artist"),
                    layout != MediaLayout::Compact
                );
                assert!(compact.images.is_empty()); // Missing art uses the existing music glyph.
                assert_eq!(scene.shows_wave(), playing);
                scene.presentation = Presentation::Expanded;
                let expanded = scene.painting(
                    Pill::EXPANDED,
                    1.0,
                    Pill::EXPANDED.radius,
                    false,
                    Material::Black,
                );
                assert_eq!(
                    expanded.texts.iter().any(|run| run.text == "Artist"),
                    layout != MediaLayout::Compact
                );
                assert_eq!(
                    expanded
                        .texts
                        .iter()
                        .any(|run| run.text == if playing { "Playing" } else { "Paused" }),
                    layout == MediaLayout::Informative
                );
                assert!(
                    expanded
                        .texts
                        .iter()
                        .any(|run| run.text == if playing { ICON_PAUSE } else { ICON_PLAY })
                );
                scene.detail.clear();
                let expanded = scene.painting(
                    Pill::EXPANDED,
                    1.0,
                    Pill::EXPANDED.radius,
                    false,
                    Material::Black,
                );
                assert!(!expanded.texts.iter().any(|run| run.text == "Artist"));
            }
        }
    }

    #[test]
    fn empty_media_metadata_uses_a_safe_label_in_both_island_states() {
        let snapshot = MediaSnapshot {
            new_position: false,
            shuffle: None,
            repeat: None,
            title: String::new(),
            artist: String::new(),
            playing: true,
            position_ms: 0,
            duration_ms: 0,
            rate: 1.0,
            sampled_at: 0,
            can_seek: false,
            is_music: true,
            can_previous: false,
            can_next: false,
            artwork: None,
        };
        let clock = ClockText {
            time: String::new(),
            date: String::new(),
        };
        for presentation in [Presentation::Compact, Presentation::Expanded] {
            let frame = Frame {
                presentation,
                activity: Some(snapshot.clone().into_activity(0)),
                secondary: None,
                companion: None,
                home: None,
                panel: None,
                chime: false,
                wake_at: None,
            };
            let mut scene = Scene::new(&frame, &clock, 0, None, true);
            for layout in MediaLayout::ALL {
                scene.preferences.media_layout = layout;
                let pill = if presentation == Presentation::Compact {
                    Pill::COMPACT
                } else {
                    Pill::EXPANDED
                };
                let painting = scene.painting(pill, 1.0, pill.radius, false, Material::Black);
                assert!(painting.texts.iter().any(|run| run.text == "Media"));
                assert!(painting.images.is_empty());
            }
        }
    }

    #[test]
    fn unknown_indicator_percentage_does_not_draw_a_filled_ring() {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Level;
        scene.media = None;
        scene.level = None;
        scene.detail.clear();
        for style in IndicatorStyle::ALL {
            scene.preferences.indicator_style = style;
            let pill = style.level_layout().pill;
            let painting = scene.painting(pill, 1.0, pill.radius, false, Material::Black);
            assert!(painting.rings.is_empty());
            assert!(!painting.texts.iter().any(|run| run.text.contains('%')));
        }
    }

    #[test]
    fn detailed_music_and_timer_expose_existing_information() {
        let mut music = playing_music(false);
        music.detail = "Artist".into();
        music.preferences.media_layout = MediaLayout::Compact;
        let compact = music.painting(
            Pill::COMPACT,
            1.0,
            Pill::COMPACT.radius,
            false,
            Material::Black,
        );
        assert!(!compact.texts.iter().any(|text| text.text == "Artist"));
        music.preferences.media_layout = MediaLayout::Informative;
        let detailed = music.painting(
            Pill::COMPACT,
            1.0,
            Pill::COMPACT.radius,
            false,
            Material::Black,
        );
        assert!(detailed.texts.iter().any(|text| text.text == "Artist"));

        music.presentation = Presentation::Expanded;
        music.media = None;
        music.timer = Some(TimerView {
            running: true,
            has_controls: true,
            left: Some(500),
        });
        music.title = "05:00".into();
        music.icon = Some(Icon::Timer);
        let painting = music.painting(
            Pill::EXPANDED,
            1.0,
            Pill::EXPANDED.radius,
            false,
            Material::Black,
        );
        assert!(
            painting
                .colored
                .iter()
                .any(|(text, _)| text.text == "Timer")
        );
        assert!(
            painting
                .colored
                .iter()
                .any(|(text, _)| text.text == "Pause")
        );
    }

    #[test]
    fn compact_media_reserves_space_for_the_wave_or_its_companion_at_each_scale() {
        for density in MediaLayout::ALL {
            for title in [
                "Song",
                "A very long track title that must be clipped safely inside the island",
            ] {
                for scale in [1.0, 1.25, 1.5, 2.0] {
                    let mut scene = playing_music(true);
                    scene.preferences.media_layout = density;
                    scene.leading = title.into();
                    scene.detail = "A much longer artist name".into();
                    scene.fit =
                        scene.fit(|text, size, _| text.chars().count() as f32 * size * 0.55);
                    let pill = Pill {
                        width: scene.fit.width,
                        ..Pill::COMPACT
                    }
                    .scaled(scale);
                    let painting =
                        scene.painting(pill, scale, Pill::COMPACT.radius, false, Material::Black);
                    assert!(scene.shows_wave());
                    let title_run = painting.texts.iter().find(|run| run.text == title).unwrap();
                    assert!(title_run.bounds.x >= COMPACT_ART_TEXT_X * scale);
                    assert!(
                        title_run.bounds.x + title_run.bounds.width
                            <= pill.width - WAVE_RESERVED * scale + 0.01
                    );
                    scene.companion = Some(Companion::Timed(Bubble::Count {
                        value: "3".into(),
                        icon: None,
                        ring: Some(50),
                    }));
                    assert!(!scene.shows_wave());
                    scene.fit =
                        scene.fit(|text, size, _| text.chars().count() as f32 * size * 0.55);
                    let pill = Pill {
                        width: scene.fit.width,
                        ..Pill::COMPACT
                    }
                    .scaled(scale);
                    let painting =
                        scene.painting(pill, scale, Pill::COMPACT.radius, false, Material::Black);
                    let title_run = painting.texts.iter().find(|run| run.text == title).unwrap();
                    assert!(
                        title_run.bounds.x + title_run.bounds.width
                            <= pill.width - TASK_RESERVED * scale + 0.01
                    );
                }
            }
        }
    }

    #[test]
    fn detailed_artist_participates_in_compact_width_and_cache_key() {
        let mut scene = playing_music(false);
        scene.preferences.media_layout = MediaLayout::Informative;
        scene.leading = "A".into();
        let measure = |text: &str, size: f32, _: bool| text.len() as f32 * size * 0.5;
        let before = scene.fit(measure);
        let key = scene.fit_key();
        scene.detail = "An artist name much longer than the title".into();
        assert_ne!(scene.fit_key(), key);
        assert!(scene.fit(measure).width > before.width);
    }

    #[test]
    fn wave_only_runs_for_playing_compact_media_without_a_companion() {
        let mut scene = playing_music(true);
        assert!(scene.shows_wave());
        scene.presentation = Presentation::Expanded;
        assert!(!scene.shows_wave());
        scene.presentation = Presentation::Hidden;
        assert!(!scene.shows_wave());
        scene.presentation = Presentation::Compact;
        scene.media.as_mut().unwrap().playing = false;
        assert!(!scene.shows_wave());
        scene.media.as_mut().unwrap().playing = true;
        scene.companion = Some(Companion::Timed(Bubble::Count {
            value: "1".into(),
            icon: None,
            ring: None,
        }));
        assert!(!scene.shows_wave());
        scene.companion = None;
        scene.wave_visible = false;
        assert!(!scene.shows_wave());
    }

    #[test]
    fn detailed_system_level_keeps_the_value_and_adds_its_name() {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Level;
        scene.media = None;
        scene.leading = "Volume".into();
        scene.detail = "42%".into();
        scene.level = Some(42);
        for density in IndicatorStyle::ALL {
            scene.preferences.indicator_style = density;
            let pill = density.level_layout().pill;
            let painting = scene.painting(pill, 1.0, pill.radius, false, Material::Black);
            assert!(painting.texts.iter().any(|text| text.text == "42%"));
            assert_eq!(
                painting.texts.iter().any(|text| text.text == "Volume"),
                density != IndicatorStyle::Ring
            );
            assert_eq!(
                painting.rings.len(),
                usize::from(density == IndicatorStyle::Ring)
            );
            assert_eq!(
                painting.shapes.len(),
                if density == IndicatorStyle::Ring {
                    0
                } else {
                    3
                }
            );
        }
    }

    #[test]
    fn indicator_levels_render_in_bounds_for_all_densities_and_scales() {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Level;
        scene.media = None;
        scene.title = "Ses".into();
        scene.detail = "%75".into();
        scene.icon = Some(Icon::Volume);
        scene.indicator_context = Some(island_core::activity::IndicatorContext {
            subtitle: None,
            chips: vec!["Ses açık".into()],
        });
        for density in IndicatorStyle::ALL {
            scene.preferences.indicator_style = density;
            for value in [0, 1, 25, 50, 75, 99, 100, 255] {
                scene.level = Some(value);
                for scale in [1.0, 1.25, 1.5, 2.0] {
                    let layout = density.level_layout();
                    let pill = layout.pill.scaled(scale);
                    let painting =
                        scene.painting(pill, scale, layout.pill.radius, false, Material::Black);
                    if density == IndicatorStyle::Ring {
                        assert_eq!(painting.rings.len(), 1);
                        assert_eq!(
                            painting.rings[0].fraction,
                            f32::from(value.min(100)) / 100.0
                        );
                    } else {
                        for shape in &painting.shapes {
                            assert!(shape.bounds.x >= 0.0 && shape.bounds.y >= 0.0);
                            assert!(shape.bounds.x + shape.bounds.width <= pill.width + 0.01);
                            assert!(shape.bounds.y + shape.bounds.height <= pill.height + 0.01);
                        }
                        let chip = usize::from(density == IndicatorStyle::Context);
                        assert_eq!(
                            painting.shapes.len(),
                            if value == 0 { 2 + chip } else { 3 + chip }
                        );
                        if value > 0 {
                            let filled = painting.shapes[2].bounds.width;
                            let expected =
                                layout.progress.width * scale * f32::from(value.min(100)) / 100.0;
                            assert!((filled - expected).abs() < 0.01);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn detailed_indicator_clips_long_context_and_limits_chips() {
        let mut scene = playing_music(false);
        scene.presentation = Presentation::Level;
        scene.media = None;
        scene.preferences.indicator_style = IndicatorStyle::Context;
        scene.title = "Ses".into();
        scene.detail = "%42".into();
        scene.level = Some(42);
        let long_name = "A long output device name that cannot fit in the indicator panel";
        scene.indicator_context = Some(island_core::activity::IndicatorContext {
            subtitle: Some(long_name.into()),
            chips: vec![
                "first very long context label".into(),
                "second long label".into(),
                "not displayed".into(),
            ],
        });
        let layout = IndicatorStyle::Context.level_layout();
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let pill = layout.pill.scaled(scale);
            let painting = scene.painting(pill, scale, layout.pill.radius, false, Material::Black);
            let subtitle = painting
                .texts
                .iter()
                .find(|run| run.text == long_name)
                .unwrap();
            assert!(subtitle.bounds.x + subtitle.bounds.width <= layout.value.x * scale);
            assert!(!painting.texts.iter().any(|run| run.text == "not displayed"));
            let chips: Vec<_> = painting
                .texts
                .iter()
                .filter(|run| run.text.contains("label"))
                .collect();
            assert_eq!(chips.len(), 2);
            assert!(chips[0].bounds.x + chips[0].bounds.width < chips[1].bounds.x);
            assert!(chips[1].bounds.x + chips[1].bounds.width <= pill.width);
        }
    }

    #[test]
    fn quick_control_level_and_focus_updates_do_not_crossfade_the_panel() {
        let mut before = playing_music(false);
        before.presentation = Presentation::Expanded;
        before.panel = Some(PanelView::QuickControls(QuickControlsView {
            page: QuickPage::Volume,
            focused: Some(QuickTarget::Slider),
            calendar: island_core::scheduler::QuickCalendarView {
                state: CalendarState::NotSet,
                coming: Vec::new(),
            },
            presets: TIMER_PRESETS,
            mode: StartMode::Focus,
            modes_offered: true,
            volume: Some((30, false)),
            brightness: Some(50),
            wifi: RadioState::On,
            bluetooth: RadioState::Unknown,
            privacy: false,
        }));
        let mut after = before.clone();
        let Some(PanelView::QuickControls(view)) = &mut after.panel else {
            panic!("quick controls missing")
        };
        view.volume = Some((45, true));
        view.brightness = Some(65);
        view.focused = Some(QuickTarget::Mute);
        assert!(before.differs_only_in_value(&after));
        let Some(PanelView::QuickControls(view)) = &mut after.panel else {
            unreachable!()
        };
        view.page = QuickPage::Brightness;
        assert!(!before.differs_only_in_value(&after));
    }

    #[test]
    fn hiding_the_wave_gives_its_space_back_to_the_music_pill() {
        let shown = playing_music(true);
        let hidden = playing_music(false);
        let measure = |text: &str, _size: f32, _bold: bool| text.len() as f32 * 7.0;
        assert_eq!(
            shown.fit(measure).width - hidden.fit(measure).width,
            WAVE_RESERVED - COMPACT_TEXT_END
        );
        assert_ne!(shown.fit_key(), hidden.fit_key());
        assert!(shown.shows_wave());
        assert!(!hidden.shows_wave());
    }

    #[test]
    fn the_shelf_counts_in_the_language_of_the_app() {
        assert_eq!(shelf_title(1, Language::English), "Shelf · 1 file");
        assert_eq!(shelf_title(7, Language::English), "Shelf · 7 files");
        assert_eq!(shelf_title(7, Language::Turkish), "Raf · 7 dosya");
    }

    #[test]
    fn the_timer_speaks_the_language_of_the_app() {
        for (lang, running, words) in [
            (Language::English, true, ["Running", "Pause", "Stop"]),
            (Language::English, false, ["Paused", "Resume", "Stop"]),
            (
                Language::Turkish,
                true,
                ["\u{c7}al\u{131}\u{15f}\u{131}yor", "Duraklat", "Durdur"],
            ),
            (
                Language::Turkish,
                false,
                ["Duraklat\u{131}ld\u{131}", "S\u{fc}rd\u{fc}r", "Durdur"],
            ),
        ] {
            assert_eq!(timer_state_label(running, lang), words[0]);
            assert_eq!(
                timer_button_label(TimerButton::Toggle, running, lang),
                words[1]
            );
            assert_eq!(
                timer_button_label(TimerButton::Cancel, running, lang),
                words[2]
            );
        }
    }

    /// Run it alone, as it changes the language of the whole process.
    #[test]
    #[ignore = "writes pictures"]
    fn render_all_readme_island_screenshots() {
        for (lang, folder) in [(Language::English, ""), (Language::Turkish, "/tr")] {
            i18n::set(lang);
            render_readme_island_screenshots(lang, folder);
        }
        i18n::set(Language::English);
    }

    /// Run it alone, as it changes the language of the whole process.
    #[test]
    #[ignore = "writes pictures"]
    fn agent_images() {
        use std::path::PathBuf;

        use super::super::text::Painter;
        use island_core::activity::Activity;
        use island_core::agents::{AgentApp::*, AgentState::*};

        let Some(folder) = std::env::var_os("ISLORA_IMAGES") else {
            return;
        };
        let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(folder);
        std::fs::create_dir_all(&folder).unwrap();

        let now = 300_000;
        for (language, suffix) in [(Language::English, "en"), (Language::Turkish, "tr")] {
            i18n::set(language);
            let mut rows = vec![
                agent_row(
                    Claude,
                    Working,
                    60_000,
                    "willow",
                    t("Phone pickup", "Telefondan al"),
                ),
                agent_row(
                    Codex,
                    Working,
                    240_000,
                    "fern",
                    t("Fix tests", "Test d\u{fc}zeltmesi"),
                ),
                agent_row(
                    Claude,
                    Ready,
                    280_000,
                    "paper-kite",
                    t("References", "Kaynak\u{e7}a"),
                ),
            ];
            let mut asking = rows.clone();
            asking[0].state = Waiting;
            asking[1].project.clear();
            let asking = agent_frame(asking, 0);
            let mut asking_compact = asking.clone();
            asking_compact.presentation = Presentation::Compact;
            let open = agent_frame(rows.clone(), 0);
            let mut compact = open.clone();
            compact.presentation = Presentation::Compact;
            let bubble = compact.activity.as_ref().unwrap().bubble();
            let mut music = playing_music(false);
            music.leading = t("Morning Train", "Sabah Treni").into();
            music.detail = "Paper Lanterns".into();
            let mut private = rows.clone();
            for row in &mut private {
                row.project.clear();
                row.name.clear();
            }
            rows.insert(
                2,
                agent_row(
                    Codex,
                    Working,
                    -3_600_000,
                    "a-project-with-a-long-name",
                    t(
                        "A longer session title for the preview",
                        "G\u{f6}rsel i\u{e7}in uzun bir oturum ad\u{131}",
                    ),
                ),
            );
            let alert = Frame {
                presentation: Presentation::Alert,
                activity: Some(Activity {
                    title: format!("{} \u{b7} islora", t("Ready", "Yan\u{131}t haz\u{131}r")),
                    icon: Some(Icon::Agent),
                    ..Activity::new(Kind::Agents)
                }),
                ..compact.clone()
            };
            let shots = [
                ("compact", agent_scene(&compact, now), Pill::COMPACT, None),
                ("music", music, Pill::COMPACT, Some(&bubble)),
                ("open", agent_scene(&open, now), Pill::EXPANDED, None),
                ("asking", agent_scene(&asking, now), Pill::EXPANDED, None),
                (
                    "asking-compact",
                    agent_scene(&asking_compact, now),
                    Pill::COMPACT,
                    None,
                ),
                (
                    "more",
                    agent_scene(&agent_frame(rows, 2), now),
                    Pill::EXPANDED,
                    None,
                ),
                (
                    "private",
                    agent_scene(&agent_frame(private, 0), now),
                    Pill::EXPANDED,
                    None,
                ),
                ("ready", agent_scene(&alert, now), Pill::ALERT, None),
            ];
            for (name, mut scene, mut pill, bubble) in shots {
                if scene.presentation == Presentation::Compact {
                    scene.fit =
                        scene.fit(|text, size, _| text.chars().count() as f32 * size * 0.54);
                    pill.width = scene.fit.width;
                }
                let scale = 2.0;
                let corner = pill.radius;
                let pill = pill.scaled(scale);
                let bubble_pill = Pill::BUBBLE.scaled(scale);
                let gap = 10.0 * scale;
                let content_width = pill.width + bubble.map_or(0.0, |_| gap + bubble_pill.width);
                let width = (content_width + 72.0 * scale).max(460.0 * scale) as u32;
                let height = (pill.height + 32.0 * scale) as u32;
                let x = (width as f32 - content_width) / 2.0;
                let y = 14.0 * scale;
                let bubble_x = x + pill.width + gap;
                let large = (name == "more" && language == Language::Turkish).then_some((
                    Material::Black,
                    "large-black",
                    1.35,
                ));
                for (material, material_name, text_scale) in [
                    (Material::Black, "black", 1.0),
                    (Material::Glass, "glass", 1.0),
                    (Material::Liquid, "liquid", 1.0),
                ]
                .into_iter()
                .chain(large)
                {
                    let glass = material != Material::Black;
                    let mut background = Painting::default();
                    if glass {
                        for (bounds, radius, fill) in [
                            (
                                Bounds {
                                    x: 0.0,
                                    y: 0.0,
                                    width: width as f32,
                                    height: height as f32,
                                },
                                0.0,
                                [0.10, 0.14, 0.24, 1.0],
                            ),
                            (
                                Bounds {
                                    x: width as f32 * 0.18,
                                    y: -20.0 * scale,
                                    width: 190.0 * scale,
                                    height: 120.0 * scale,
                                },
                                60.0 * scale,
                                [0.22, 0.45, 0.78, 0.48],
                            ),
                            (
                                Bounds {
                                    x: width as f32 * 0.50,
                                    y: -10.0 * scale,
                                    width: 210.0 * scale,
                                    height: 110.0 * scale,
                                },
                                55.0 * scale,
                                [0.68, 0.30, 0.52, 0.42],
                            ),
                        ] {
                            background.shapes.push(ShapeRun {
                                bounds,
                                radius,
                                fill,
                                border: None,
                            });
                        }
                    }
                    let shell = |pill: Pill, x| ShapeRun {
                        bounds: Bounds {
                            x,
                            y,
                            width: pill.width,
                            height: pill.height,
                        },
                        radius: pill.radius,
                        fill: if glass {
                            [0.10, 0.11, 0.15, 0.68]
                        } else {
                            [0.035, 0.035, 0.042, 1.0]
                        },
                        border: if glass {
                            Some(([1.0, 1.0, 1.0, 0.22], 1.2 * scale))
                        } else {
                            Some(([1.0, 1.0, 1.0, 0.08], scale))
                        },
                    };
                    background.shapes.push(shell(pill, x));
                    let mut content = scene
                        .painting_at_text_scale(pill, scale, corner, false, material, text_scale);
                    // PNG rendering uses a painter with Windows text scaled to 1.0.
                    for run in &mut content.texts {
                        if matches!(run.font, Font::Text) {
                            run.size *= text_scale;
                        }
                    }
                    let bubble_paint = bubble.map(|bubble| {
                        background.shapes.push(shell(bubble_pill, bubble_x));
                        bubble_painting(bubble, bubble_pill.width, scale, material)
                    });
                    let mut layers = vec![(&background, 0.0, 0.0), (&content, x, y)];
                    if let Some(painting) = &bubble_paint {
                        layers.push((painting, bubble_x, y));
                    }
                    let path = folder.join(format!("agents-{name}-{material_name}-{suffix}.png"));
                    Painter::render_layers_to_png(
                        width,
                        height,
                        [0.095, 0.105, 0.135, 1.0],
                        &layers,
                        &path.to_string_lossy(),
                    )
                    .unwrap();
                }
            }
        }
        i18n::set(Language::English);
    }

    fn render_readme_island_screenshots(lang: Language, folder: &str) {
        use std::sync::Arc;

        use super::super::text::Painter;
        use island_core::activity::{Activity, Bubble, Icon, Kind, TimerView};
        use island_core::drop::{DropView, Zone};
        use island_core::layout::{ProgressStyle, StartMode, WaveShape};
        use island_core::media::{MediaSnapshot, RepeatMode};
        use island_core::qr::QrMatrix;
        use island_core::quick_controls::{Page as QuickPage, RadioState, Target as QuickTarget};
        use island_core::scheduler::{
            CalendarState, Frame, PanelView, Presentation, QuickCalendarView, QuickControlsView,
        };
        use island_core::transfer::{Shown as TransferShown, TransferView};

        let out_dir = format!(
            "{}/../../assets/screenshots{folder}",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::create_dir_all(&out_dir).unwrap();
        let scale = 2.0_f32;
        let desktop_bg = [0.095, 0.105, 0.135, 1.0];
        let clock = ClockText {
            time: "14:25".into(),
            date: "Tuesday, 22 December".into(),
        };

        let render_pill_shot = |filename: &str,
                                scene: &Scene,
                                pill_dip: Pill,
                                notch: bool,
                                glass: bool,
                                wave: bool,
                                bubble: Option<&Bubble>| {
            let pill = pill_dip.scaled(scale);
            let bubble_size = Pill::BUBBLE.scaled(scale);
            let gap = 10.0 * scale;
            let pad_x = 36.0 * scale;
            let pad_top = if notch { 0.0 } else { 14.0 * scale };
            let pad_bottom = 18.0 * scale;
            let content_w = if bubble.is_some() {
                pill.width + gap + bubble_size.width
            } else {
                pill.width
            };
            let canvas_w = (content_w + pad_x * 2.0).max(460.0 * scale).round() as u32;
            let canvas_h = (pill.height + pad_top + pad_bottom).round() as u32;
            let pill_x = (canvas_w as f32 - content_w) / 2.0;
            let pill_y = pad_top;

            let mut bg_paint = Painting::default();
            if glass {
                // Soft colorful backdrop blobs so glass translucency reads clearly.
                bg_paint.shapes.push(ShapeRun {
                    bounds: Bounds {
                        x: 0.0,
                        y: 0.0,
                        width: canvas_w as f32,
                        height: canvas_h as f32,
                    },
                    radius: 0.0,
                    fill: [0.10, 0.14, 0.24, 1.0],
                    border: None,
                });
                bg_paint.shapes.push(ShapeRun {
                    bounds: Bounds {
                        x: canvas_w as f32 * 0.18,
                        y: -20.0 * scale,
                        width: 190.0 * scale,
                        height: 120.0 * scale,
                    },
                    radius: 60.0 * scale,
                    fill: [0.22, 0.45, 0.78, 0.48],
                    border: None,
                });
                bg_paint.shapes.push(ShapeRun {
                    bounds: Bounds {
                        x: canvas_w as f32 * 0.50,
                        y: -10.0 * scale,
                        width: 210.0 * scale,
                        height: 110.0 * scale,
                    },
                    radius: 55.0 * scale,
                    fill: [0.68, 0.30, 0.52, 0.42],
                    border: None,
                });
            }

            let pill_fill = if glass {
                [0.10, 0.11, 0.15, 0.68]
            } else {
                [0.035, 0.035, 0.042, 1.0]
            };
            let pill_border = if glass {
                Some(([1.0, 1.0, 1.0, 0.22], 1.2 * scale))
            } else {
                Some(([1.0, 1.0, 1.0, 0.08], 1.0 * scale))
            };
            let corner = pill.radius / scale;
            bg_paint.shapes.push(ShapeRun {
                bounds: Bounds {
                    x: pill_x,
                    y: if notch { -pill.radius } else { pill_y },
                    width: pill.width,
                    height: if notch {
                        pill.height + pill.radius
                    } else {
                        pill.height
                    },
                },
                radius: pill.radius,
                fill: pill_fill,
                border: pill_border,
            });

            if wave {
                let geom = WaveShape::FluidWave.geometry();
                let w_total = geom.total_width() * scale;
                let wx = pill_x + pill.width
                    - (WAVE_RESERVED * scale - w_total) / 2.0
                    - w_total
                    - 4.0 * scale;
                let wy = pill_y + (pill.height - geom.height * scale) / 2.0;
                let heights = [0.42_f32, 0.92, 0.65, 1.0, 0.50];
                for (i, h_frac) in heights.into_iter().enumerate() {
                    let bw = geom.element_width * scale;
                    let bh = (geom.height * scale * h_frac).max(bw);
                    let bx = wx + i as f32 * (geom.element_width + geom.gap) * scale;
                    let by = wy + (geom.height * scale - bh) / 2.0;
                    bg_paint.shapes.push(ShapeRun {
                        bounds: Bounds {
                            x: bx,
                            y: by,
                            width: bw,
                            height: bh,
                        },
                        radius: bw / 2.0,
                        fill: [1.0, 0.624, 0.039, 0.95],
                        border: None,
                    });
                }
            }

            let material = if glass {
                Material::Glass
            } else {
                Material::Black
            };
            let content_paint = scene.painting(pill, scale, corner, notch, material);
            let mut bubble_paint = Painting::default();
            let (bx, by) = if let Some(b) = bubble {
                let bx = pill_x + pill.width + gap;
                let by = pill_y + (pill.height - bubble_size.height) / 2.0;
                bg_paint.shapes.push(ShapeRun {
                    bounds: Bounds {
                        x: bx,
                        y: by,
                        width: bubble_size.width,
                        height: bubble_size.height,
                    },
                    radius: bubble_size.radius,
                    fill: pill_fill,
                    border: pill_border,
                });
                bubble_paint = bubble_painting(b, bubble_size.width, scale, material);
                (bx, by)
            } else {
                (0.0, 0.0)
            };

            // These have no words of the app in them.
            let wordless = ["island.png", "notch.png", "glass.png", "music.png"];
            if !folder.is_empty() && wordless.contains(&filename) {
                return;
            }
            let path = format!("{out_dir}/{filename}");
            if bubble.is_some() {
                Painter::render_layers_to_png(
                    canvas_w,
                    canvas_h,
                    desktop_bg,
                    &[
                        (&bg_paint, 0.0, 0.0),
                        (&content_paint, pill_x, pill_y),
                        (&bubble_paint, bx, by),
                    ],
                    &path,
                )
                .unwrap();
            } else {
                Painter::render_layers_to_png(
                    canvas_w,
                    canvas_h,
                    desktop_bg,
                    &[(&bg_paint, 0.0, 0.0), (&content_paint, pill_x, pill_y)],
                    &path,
                )
                .unwrap();
            }
        };

        let cover: Arc<[u8]> = std::fs::read(format!(
            "{}/../../assets/sample-cover.png",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
        .into();
        // What the album artwork colour setting makes of that cover, about.
        let accent = [255, 159, 10];
        let sample_media = MediaSnapshot {
            new_position: true,
            title: "Late Train Home".into(),
            artist: "Paper Lanterns".into(),
            playing: true,
            artwork: Some(cover.clone()),
            position_ms: 102_000,
            duration_ms: 243_000,
            rate: 1.0,
            sampled_at: 1_000,
            shuffle: Some(true),
            repeat: Some(RepeatMode::All),
            is_music: true,
            can_previous: true,
            can_next: true,
            can_seek: true,
        };
        let music_activity = Activity {
            leading: "Late Train Home".into(),
            title: "Late Train Home".into(),
            detail: "Paper Lanterns".into(),
            icon: Some(Icon::Music),
            media: Some(sample_media),
            ..Activity::new(Kind::Media)
        };
        let camera_bubble = Bubble::Symbol(Icon::Camera);

        // 1. island.png (compact music + wave + camera bubble)
        let compact_frame = Frame {
            presentation: Presentation::Compact,
            activity: Some(music_activity.clone()),
            secondary: None,
            companion: None,
            home: None,
            panel: None,
            chime: false,
            wake_at: None,
        };
        let mut compact_scene = Scene::new(&compact_frame, &clock, 1_000, None, true);
        compact_scene.set_artwork_accent(&cover, accent);
        compact_scene.fit = compact_scene.fit(|text, size, _| text.len() as f32 * size * 0.54);
        let compact_pill = Pill {
            width: compact_scene.fit.width,
            ..Pill::COMPACT
        };
        render_pill_shot(
            "island.png",
            &compact_scene,
            compact_pill,
            false,
            false,
            true,
            Some(&camera_bubble),
        );

        // 2. notch.png (notch style + compact music + wave)
        render_pill_shot(
            "notch.png",
            &compact_scene,
            compact_pill,
            true,
            false,
            true,
            None,
        );

        // 3. glass.png (glass material compact music + wave over colorful backdrop)
        render_pill_shot(
            "glass.png",
            &compact_scene,
            compact_pill,
            false,
            true,
            true,
            None,
        );

        // 4. music.png (expanded music player)
        let expanded_music_frame = Frame {
            presentation: Presentation::Expanded,
            activity: Some(music_activity.clone()),
            secondary: None,
            companion: None,
            home: None,
            panel: None,
            chime: false,
            wake_at: None,
        };
        let mut expanded_music_scene = Scene::new(&expanded_music_frame, &clock, 1_000, None, true);
        expanded_music_scene.set_artwork_accent(&cover, accent);
        render_pill_shot(
            "music.png",
            &expanded_music_scene,
            Pill::EXPANDED,
            false,
            false,
            false,
            None,
        );

        // 5. timer.png (expanded running timer)
        let timer_activity = Activity {
            title: "14:32".into(),
            detail: "Focus · 25 min".into(),
            icon: Some(Icon::Timer),
            timer: Some(TimerView {
                running: true,
                has_controls: true,
                left: Some(581),
            }),
            ..Activity::new(Kind::TimerRunning)
        };
        let timer_frame = Frame {
            presentation: Presentation::Expanded,
            activity: Some(timer_activity),
            secondary: None,
            companion: None,
            home: None,
            panel: None,
            chime: false,
            wake_at: None,
        };
        let timer_scene = Scene::new(&timer_frame, &clock, 1_000, None, false);
        render_pill_shot(
            "timer.png",
            &timer_scene,
            Pill::EXPANDED,
            false,
            false,
            false,
            None,
        );

        // 6. drop.png (file drop overlay)
        let drop_frame = Frame {
            presentation: Presentation::Expanded,
            activity: None,
            secondary: None,
            companion: None,
            home: None,
            panel: Some(PanelView::Drop(DropView {
                header: tf(lang, "2 files", "2 dosya").into(),
                hovered: Some(Zone::Phone),
                convert_refusal: None,
            })),
            chime: false,
            wake_at: None,
        };
        let drop_scene = Scene::new(&drop_frame, &clock, 1_000, None, false);
        render_pill_shot(
            "drop.png",
            &drop_scene,
            Pill::EXPANDED,
            false,
            false,
            false,
            None,
        );

        // 7. phone.png (phone transfer QR code + music bubble)
        let qr = Arc::new(QrMatrix::encode("http://192.168.1.42:54321/islora-demo-token").unwrap());
        let transfer_activity = Activity {
            title: tf(lang, "Send to phone", "Telefona g\u{f6}nder").into(),
            detail: tf(lang, "Wi-Fi \u{b7} Home", "Wi-Fi \u{b7} Ev").into(),
            icon: Some(Icon::Phone),
            transfer: Some(TransferView {
                receive: None,
                code: qr,
                summary: tf(lang, "2 files \u{b7} 4.8 MB", "2 dosya \u{b7} 4,8 MB").into(),
                network: tf(lang, "Wi-Fi \u{b7} Home", "Wi-Fi \u{b7} Ev").into(),
                warning: None,
                shown: TransferShown::Waiting {
                    left: "4:05".into(),
                },
                finished: None,
                style: ProgressStyle::Edge,
                direct: None,
                offline: false,
                nudge: false,
            }),
            ..Activity::new(Kind::Transfer)
        };
        let phone_frame = Frame {
            presentation: Presentation::Expanded,
            activity: Some(transfer_activity),
            secondary: None,
            companion: None,
            home: None,
            panel: None,
            chime: false,
            wake_at: None,
        };
        let phone_scene = Scene::new(&phone_frame, &clock, 1_000, None, false);
        let music_bubble = Bubble::Symbol(Icon::Music);
        render_pill_shot(
            "phone.png",
            &phone_scene,
            Pill::EXPANDED,
            false,
            false,
            false,
            Some(&music_bubble),
        );

        // 8. quick_controls.png (NEW! Quick Controls panel)
        let qc_frame = Frame {
            presentation: Presentation::Expanded,
            activity: None,
            secondary: None,
            companion: None,
            home: None,
            panel: Some(PanelView::QuickControls(QuickControlsView {
                page: QuickPage::Main,
                focused: Some(QuickTarget::Control(
                    island_core::quick_controls::Control::Volume,
                )),
                calendar: QuickCalendarView {
                    state: CalendarState::Ready,
                    coming: Vec::new(),
                },
                presets: [5, 10, 15, 25],
                mode: StartMode::Focus,
                modes_offered: true,
                volume: Some((72, false)),
                brightness: Some(80),
                wifi: RadioState::On,
                bluetooth: RadioState::On,
                privacy: false,
            })),
            chime: false,
            wake_at: None,
        };
        let qc_scene = Scene::new(&qc_frame, &clock, 1_000, None, false);
        render_pill_shot(
            "quick_controls.png",
            &qc_scene,
            Pill::EXPANDED,
            false,
            false,
            false,
            None,
        );
    }

    /// Past about four and a half hours a length in milliseconds no longer fits an
    /// `f32` exactly, and may be rounded up.
    #[test]
    fn a_very_long_video_at_its_end_has_nothing_left() {
        for duration_ms in [36_000_003, 16_777_219] {
            let media = MediaSnapshot {
                duration_ms,
                position_ms: duration_ms,
                playing: false,
                ..long_video()
            };
            let mut island = island_core::Island::new();
            island.upsert_media(media, 0);
            island.click(0);
            let frame = island.frame(0);
            let clock = ClockText {
                time: String::new(),
                date: String::new(),
            };
            let scene = Scene::new(&frame, &clock, 0, Some(1.0), false);
            let timing = scene.media.unwrap().timing.unwrap();
            assert_eq!(timing.remaining, "-0:00");
        }
    }

    fn long_video() -> MediaSnapshot {
        MediaSnapshot {
            new_position: true,
            shuffle: None,
            repeat: None,
            title: "Long".into(),
            artist: String::new(),
            playing: false,
            position_ms: 0,
            duration_ms: 0,
            rate: 1.0,
            sampled_at: 0,
            can_seek: true,
            artwork: None,
            is_music: false,
            can_previous: false,
            can_next: false,
        }
    }

    #[test]
    fn quick_controls_write_percentages_as_the_language_does() {
        let canvas = Canvas {
            scale: 1.0,
            width: Pill::EXPANDED.width,
            height: Pill::EXPANDED.height,
            corner: Pill::EXPANDED.radius,
            notch: false,
            liquid: false,
            vivid: false,
        };
        for (language, volume, brightness) in [
            (Language::English, "42%", "75%"),
            (Language::Turkish, "%42", "%75"),
        ] {
            let mut view = quick_view(QuickPage::Main);
            view.volume = Some((42, false));
            view.brightness = Some(75);
            let main = quick_controls_panel(&view, &canvas, language, false);
            for wanted in [volume, brightness] {
                assert!(main.owned_texts.iter().any(|text| text.0 == wanted));
            }
            view.page = QuickPage::Volume;
            let slider = quick_controls_panel(&view, &canvas, language, false);
            assert_eq!(slider.owned_labels[0].0, volume);
        }
    }
}
