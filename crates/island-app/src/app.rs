use std::cell::RefCell;
use std::ffi::OsStr;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::i18n::{t, tf};
use crate::settings_view::{
    Action, NOTICES, Page, SettingsState, is_calendar_address, stepped_preset, stepped_timeout,
    toggled_notice,
};
use island_core::agents::{
    self, AgentApp, AgentBoard, AgentLink, AgentRecord, AgentRow, AgentState, AgentsView,
};
use island_core::clock_timer::{self, ClockTimer};
use island_core::config;
use island_core::convert::Target;
use island_core::copies::{Copies, CopyKind, CopyNotice};
use island_core::direct;
use island_core::drop::{
    DropView, ShelfHit, Zone, on_transfer_direct, on_transfer_stop, on_transfer_warning, shelf_hit,
};
use island_core::edge::{EDGE_LOOK_MS, EDGE_PARKED_MS, EdgeStep, EdgeStrip};
use island_core::files::{DroppedFile, count_label, file_name, format_size, summary};
use island_core::firewall::Reach;
use island_core::focus::{CHANGE_WAIT_MS, FocusReport, FocusStatus, FocusTracker, START_WAIT_MS};
use island_core::ics::{self, Event};
use island_core::indicator::{SCREENSHOT_MS, cpu_percent, memory_percent};
use island_core::layout::LiquidLook;
use island_core::layout::{
    QUICK_SHORTCUT, TIMER_PRESETS, WavePattern, WaveShape, WaveStyle, agent_row_at, agent_row_rect,
    on_event_hide, on_home_shortcut, on_media_info, on_progress_bar, on_settings_shortcut,
    preset_at, progress_fraction,
};
use island_core::media::{RepeatMode, Sides};
use island_core::notifications::{Notice, NotificationQueue};
use island_core::qr::QrMatrix;
use island_core::quick_controls::{
    self, Control as QuickControl, Page as QuickPage, Target as QuickTarget,
};
use island_core::receive::{self, Status as ReceiveStatus};
use island_core::settings::Language;
use island_core::transfer::{NUDGE_MS, Stage, Transfer, WAIT_MS};
use island_core::update::{UpdateStatus, Version};
use island_core::{
    Activity, CalendarState, FocusView, Frame, FullscreenWatch, Icon, Indicator, Island,
    IslandStyle, Kind, LoadTracker, Material, MediaButton, MediaSnapshot, Millis, PanelView, Pill,
    Presentation, ProgressStyle, StartMode, Suppression, SystemTracker, TaskLayout, TimerButton,
    Upcoming,
};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, FILETIME, GetLastError, HANDLE, HWND, LPARAM, LRESULT,
    POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{ClientToScreen, HDC, ScreenToClient};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::SystemInformation::{
    GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::{CreateMutexW, GetSystemTimes};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, ReleaseCapture, SetCapture, TME_CANCEL, TME_LEAVE,
    TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY, VK_DOWN, VK_ESCAPE, VK_LBUTTON, VK_LEFT,
    VK_MBUTTON, VK_RBUTTON, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::ABN_FULLSCREENAPP;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::artwork_accent::ArtworkAccentState;
use crate::config_notice::{self, StartView};
use crate::platform::config_migrate::MigrationReport;
use crate::platform::config_store;
use crate::platform::settings_window::{
    self, MSG_OPEN_SETTINGS, MSG_SETTINGS_CLOSED, SettingsWindow,
};
use crate::platform::tray::{self, Command, MSG_TRAY, Tray};
use crate::platform::uia::{self, A11yNode, A11yRole, MSG_UIA_INVOKE, UiaHost};
use crate::platform::update_install::{self, InstallError};
use crate::platform::window::{self, Placement};
use crate::platform::{
    accessibility, agent_link, autostart, drop_target, hotkey, install_record, native_osd,
    native_toast, settings, shell,
};
use crate::render::{self, ClockText, Renderer, TASK_RESERVED, WaveConfig, WaveMotion};
use crate::sources::agent_watch::{AgentWatch, MSG_AGENTS};
use crate::sources::agents::{AgentUpdate, SourceHealth, claude_folder, codex_folder};
use crate::sources::audio::{AudioWatch, DEVICE_MICROPHONE, MSG_AUDIO_DEVICE};
use crate::sources::bluetooth::BluetoothWatch;
use crate::sources::calendar::{CalendarSource, MSG_CALENDAR, unix_now};
use crate::sources::clock_timers::{ClockTimerWatch, MSG_CLOCK_TIMERS};
use crate::sources::direct_link::{self, DirectEvent, DirectLink, MSG_DIRECT};
use crate::sources::drives::Drives;
use crate::sources::firewall::{self, MSG_FIREWALL};
use crate::sources::focus::{self, FocusWatch, MSG_FOCUS, MSG_FOCUS_REFUSED};
use crate::sources::fullscreen::{self, MSG_APPBAR, MSG_FRONT_CHANGED, MSG_WINDOW_DRAG, Presence};
use crate::sources::imaging::{Imaging, MSG_IMAGING, Made};
use crate::sources::keys::KeyEvent;
use crate::sources::listing::{Item, ListError, Listing, MOST_FILES, MSG_LISTED};
use crate::sources::media::{MSG_MEDIA, MediaEvent, MediaSource};
use crate::sources::notifications::{
    self, Health as NotificationHealth, MSG_NOTIFICATIONS, NotificationSource,
    Update as NotificationUpdate,
};
use crate::sources::power::{self, PowerEvent, PowerWatch};
use crate::sources::privacy::{CameraWatch, MSG_CAMERA};
use crate::sources::quick_brightness::{MSG_QUICK_BRIGHTNESS, QuickBrightness};
use crate::sources::quick_radios::{MSG_QUICK_RADIOS, QuickRadios, RadioTarget, RadioUpdate};
use crate::sources::receiving::{Receiving, Snapshot as ReceiveSnapshot};
use crate::sources::sharing::{self, Kept, LocalNetwork, MSG_SHARING, Sharing, SharingEvent};
use crate::sources::update;
use crate::sources::{
    EarEvent, IndicatorSink, MSG_EAR_CHANGED, MSG_INDICATOR, MSG_NETWORK_CHANGED, clipboard, keys,
    network, screenshots,
};
use island_core::airpods::output_is_airpods;
use island_core::ear::{EarAction, EarControl};

// Lives in `Win32::UI::Controls`, a large feature to enable for one constant.
const WM_MOUSELEAVE: u32 = 0x02A3;

const TIMER_WAKE: usize = 1;
const TIMER_SETTLE: usize = 2;
const TIMER_HIDE: usize = 3;
const TIMER_EDGE: usize = 4;
const TIMER_DEMO: usize = 5;
const TIMER_MEDIA: usize = 6;
const TIMER_INDICATOR_DEMO: usize = 8;
const TIMER_FOCUS_CHECK: usize = 9;
const TIMER_CLOCK: usize = 10;
const TIMER_LANGUAGE: usize = 11;
const TIMER_FULLSCREEN: usize = 12;
const TIMER_DRAG_LEAVE: usize = 13;
const TIMER_SCREEN_CLIP: usize = 14;
const TIMER_RAISE: usize = 15;
const TIMER_LOAD: usize = 16;
const TIMER_UPDATE_CHECK: usize = 17;
/// Looks again for a result that arrived while the app was busy.
const TIMER_UPDATE_RESULT: usize = 18;
const TIMER_DROP_PRESS: usize = 19;
const TIMER_LISTED_RESULT: usize = 20;
const TIMER_SHARING_RESULT: usize = 21;
const TIMER_DIRECT_RESULT: usize = 22;
const TIMER_NETWORK_RESULT: usize = 23;
const TIMER_FIREWALL_AGAIN: usize = 24;
const TIMER_PHONE_RECEIVE: usize = 25;
const TIMER_AGENTS_RESULT: usize = 26;
/// How often a firewall in the way is looked at again. Windows has no event for
/// it, and this runs only while the open code warns of it.
const FIREWALL_AGAIN_MS: u32 = 3_000;
const PHONE_RESULT_RETRY_MS: u32 = 50;
const DROP_PRESS_MIN_MS: Millis = 120;
const DROP_PRESS_MAX_MS: Millis = 400;
/// The first look for a new version waits for startup to settle.
const UPDATE_FIRST_CHECK_MS: u32 = 30_000;
/// How often it is asked whether the daily check is due.
const UPDATE_CHECK_MS: u32 = 60 * 60_000;
const UPDATE_RETRY_MS: u32 = 500;

/// When the pill looks settled. The compositor's own completion event only
/// fires about 1.2 s after an animation starts, long after it visibly stopped.
const SETTLE_MS: u32 = 520;
/// How long the pill takes to shrink away before the window hides.
const HIDE_MS: u32 = 380;
/// Windows' shell reorders windows for a new window in front or a full screen
/// change by its own messages, which may come after ours. Raising the island's
/// windows once more a little later keeps them on top either way.
const RAISE_AGAIN_MS: u32 = 250;
const DEMO_STEP_MS: u32 = 3_500;
const DEMO_STEPS: u32 = 11;
const INDICATOR_DEMO_STEP_MS: u32 = 1_500;
/// Running time only needs repainting while it is on screen, once a second.
const MEDIA_TICK_MS: u32 = 1_000;
/// Throttled CPU/RAM check interval, armed only while at least one is enabled.
const LOAD_SAMPLE_MS: u32 = 5_000;
const USER_TIMER_MINIMUM_MS: Millis = 10;
/// A waking laptop reconnects by itself, which needs no announcing.
const NETWORK_QUIET_AFTER_WAKE_MS: Millis = 20_000;
// Clipboard content values from clipboard::copied().
const CLIPBOARD_IMAGE: &str = "G\u{f6}rsel";
const CLIPBOARD_TEXT: &str = "Metin";
pub(crate) const CLIPBOARD_FILE: &str = "Dosya";

/// The Snipping Tool may save the clip as a file too, whose notice has the
/// picture, so the clipboard waits this long to see if one comes.
const SCREEN_CLIP_SETTLE_MS: u32 = 1_200;
/// Windows switches language a moment after the shortcut's last key comes up.
const LANGUAGE_SETTLE_MS: u32 = 300;
/// A window opened from the bare desktop counts as full screen for a moment, as
/// Windows takes back what it said about the desktop only after it appears.
const FULLSCREEN_SETTLE_MS: u32 = 200;
/// The waits between looks after a window came forward or went full screen. A
/// slow transition, or a game that grows after it opens, may report nothing more.
const FULLSCREEN_CHECKS_MS: [u32; 3] = [FULLSCREEN_SETTLE_MS, 500, 1_000];

const NOTIFICATION_MS: Millis = 3_000;
/// A converted picture can be shown in its folder, which takes a moment to decide.
const CONVERTED_MS: Millis = 6_000;
/// Moving from the top edge onto the panel leaves one window for the other,
/// which must not close the panel in between.
const DRAG_LEAVE_MS: u32 = 150;
/// Pictures of files on the shelf, in DIPs, a little over what is drawn.
const THUMBNAIL_DIPS: f32 = 72.0;

static DROP_HANDLERS: drop_target::Handlers = drop_target::Handlers {
    enter: |files, point| with_app(|app| app.on_drag_enter(files, point)).unwrap_or(false),
    over: |point| with_app(|app| app.on_drag_over(point)).unwrap_or(false),
    leave: || {
        with_app(App::on_drag_leave);
    },
    drop: |point| with_app(|app| app.on_drop(point)).unwrap_or(false),
};

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
const AGENT_UIA_FIRST: i32 = 100;
const MSG_QUICK_FOCUS_LOST: u32 = WM_APP + 28;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` on the app unless it is already borrowed. Win32 delivers some
/// messages synchronously from inside calls the app itself makes.
enum PendingFileDialog {
    Export {
        owner: HWND,
        default_name: String,
        json: String,
    },
    Import {
        owner: HWND,
    },
}

thread_local! {
    static PENDING_FILE_DIALOG: RefCell<Option<PendingFileDialog>> = const { RefCell::new(None) };
}

fn queue_file_dialog(dialog: PendingFileDialog) {
    PENDING_FILE_DIALOG.with(|slot| *slot.borrow_mut() = Some(dialog));
}

fn flush_pending_file_dialog() {
    let pending = PENDING_FILE_DIALOG.with(|slot| slot.borrow_mut().take());
    let Some(dialog) = pending else {
        return;
    };
    match dialog {
        PendingFileDialog::Export {
            owner,
            default_name,
            json,
        } => {
            if let Some(path) = crate::platform::file_dialog::pick_save_json(owner, &default_name) {
                let outcome = std::fs::write(&path, json.as_bytes());
                with_app(|app| app.finish_backup_export(outcome));
            }
        }
        PendingFileDialog::Import { owner } => {
            if let Some(path) = crate::platform::file_dialog::pick_open_json(owner) {
                let outcome = read_bounded_backup(&path);
                with_app(|app| app.prepare_backup_import(outcome));
            }
        }
    }
}

fn read_bounded_backup(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let limit = (island_core::backup::MAX_BACKUP_BYTES + 1) as u64;
    let mut buf = Vec::new();
    file.take(limit).read_to_end(&mut buf)?;
    Ok(buf)
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let result = APP.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f));
    if result.is_some() {
        settings::flush_pending_errors();
        flush_pending_file_dialog();
    }
    result
}

/// What the expanded pill shows, which decides what a click on it means.
#[derive(Clone, Copy, PartialEq)]
enum OpenView {
    Media,
    Timer,
    Focus,
    Event,
    Agents,
    Home,
    Transfer,
    Drop,
    Shelf,
    Convert,
    QuickControls,
    Other,
}

impl OpenView {
    /// Views of an activity have a way to Quick Controls in their corner.
    fn has_home_shortcut(self) -> bool {
        matches!(
            self,
            OpenView::Media
                | OpenView::Timer
                | OpenView::Focus
                | OpenView::Event
                | OpenView::Agents
                | OpenView::Other
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DropButton {
    Media(MediaButton),
    MediaShortcut,
    Timer(TimerButton),
    TimerShortcut,
    Quick(QuickTarget),
}

#[derive(Clone, Copy)]
enum DropButtons<'a> {
    Media(&'a MediaSnapshot),
    Timer,
    Quick,
}

impl<'a> DropButtons<'a> {
    fn in_frame(frame: &'a Frame) -> Option<Self> {
        if frame.presentation != Presentation::Expanded || frame.home.is_some() {
            return None;
        }
        if let Some(panel) = &frame.panel {
            return matches!(panel, PanelView::QuickControls(view) if view.page == QuickPage::Main)
                .then_some(Self::Quick);
        }
        let activity = frame.activity.as_ref()?;
        if activity.transfer.is_some() {
            return None;
        }
        if let Some(timer) = activity.timer {
            return timer.has_controls.then_some(Self::Timer);
        }
        activity.media.as_ref().map(Self::Media)
    }

    fn offers(self, button: DropButton) -> bool {
        match (self, button) {
            (Self::Media(media), DropButton::Media(button)) => match button {
                MediaButton::Shuffle => media.shuffle.is_some(),
                MediaButton::Repeat => media.repeat.is_some(),
                MediaButton::Previous => match media.sides() {
                    Sides::Jumps => true,
                    Sides::Tracks => media.can_previous,
                    Sides::Unavailable => false,
                },
                MediaButton::Next => match media.sides() {
                    Sides::Jumps => true,
                    Sides::Tracks => media.can_next,
                    Sides::Unavailable => false,
                },
                MediaButton::PlayPause => true,
            },
            (Self::Media(_), DropButton::MediaShortcut)
            | (Self::Timer, DropButton::Timer(_) | DropButton::TimerShortcut)
            | (Self::Quick, DropButton::Quick(_)) => true,
            _ => false,
        }
    }
}

fn drop_button_at(
    view: Option<DropButtons<'_>>,
    material: Material,
    reduced_motion: bool,
    (x, y): (f32, f32),
) -> Option<DropButton> {
    if material != Material::Liquid || reduced_motion {
        return None;
    }
    let view = view?;
    let shortcut = on_home_shortcut(x, y);
    match view {
        DropButtons::Media(_) if shortcut => Some(DropButton::MediaShortcut),
        DropButtons::Timer if shortcut => Some(DropButton::TimerShortcut),
        DropButtons::Media(_) => MediaButton::at(x, y).map(DropButton::Media),
        DropButtons::Timer => TimerButton::at(x, y).map(DropButton::Timer),
        DropButtons::Quick => QuickTarget::at(x, y).map(DropButton::Quick),
    }
    .filter(|button| view.offers(*button))
}

#[derive(Clone, Copy)]
struct DropPress {
    button: DropButton,
    started: Millis,
    released: bool,
}

impl DropPress {
    fn deadline(self) -> Millis {
        self.started
            + if self.released {
                DROP_PRESS_MIN_MS
            } else {
                DROP_PRESS_MAX_MS
            }
    }

    fn until(self, view: Option<DropButtons<'_>>, now: Millis) -> Option<Millis> {
        let end = self.deadline();
        (now < end && view.is_some_and(|view| view.offers(self.button))).then_some(end)
    }
}

#[derive(Clone, Copy)]
struct PreviewRestore {
    material: Material,
    liquid_look: LiquidLook,
    style: IslandStyle,
    preferences: island_core::presentation::PresentationPreferences,
    wave_style: WaveStyle,
    wave_shape: WaveShape,
    wave_pattern: WavePattern,
    task_layout: TaskLayout,
    progress_style: ProgressStyle,
}

struct PhoneReceive {
    server: Receiving,
    network: LocalNetwork,
    folder: PathBuf,
    snapshot: ReceiveSnapshot,
}

enum AgentNoticeTarget {
    Session(AgentApp, AgentLink),
    List,
    Dismiss,
}

struct AgentUiaRow {
    runtime_id: i32,
    app: AgentApp,
    id: String,
}

impl AgentUiaRow {
    fn matches(&self, row: &AgentRow) -> bool {
        self.app == row.app && self.id == row.id
    }
}

struct AgentUiaRows {
    rows: Vec<AgentUiaRow>,
    next_id: i32,
}

impl Default for AgentUiaRows {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            next_id: AGENT_UIA_FIRST,
        }
    }
}

impl AgentUiaRows {
    fn sync(&mut self, view: Option<&AgentsView>) {
        let Some(view) = view else {
            self.rows.clear();
            return;
        };
        self.rows
            .retain(|entry| view.rows.iter().any(|row| entry.matches(row)));
        for row in &view.rows {
            if self.id_of(row).is_none()
                && let Some(next_id) = self.next_id.checked_add(1)
            {
                self.rows.push(AgentUiaRow {
                    runtime_id: self.next_id,
                    app: row.app,
                    id: row.id.clone(),
                });
                self.next_id = next_id;
            }
        }
    }

    fn id_of(&self, row: &AgentRow) -> Option<i32> {
        self.rows
            .iter()
            .find(|entry| entry.matches(row))
            .map(|entry| entry.runtime_id)
    }

    fn row_index(&self, view: &AgentsView, runtime_id: i32) -> Option<usize> {
        let entry = self
            .rows
            .iter()
            .find(|entry| entry.runtime_id == runtime_id)?;
        view.rows.iter().position(|row| entry.matches(row))
    }
}

#[derive(PartialEq, Eq)]
struct LocalizedAgentView {
    view: AgentsView,
    language: Language,
}

struct AgentWatching {
    switches: (bool, bool),
    watch: AgentWatch,
    updates: Receiver<AgentUpdate>,
}

struct App {
    /// The startup migration report, taken once; the settings status (2C-4 S3) reads it.
    migration_report: Option<MigrationReport>,
    island_window: HWND,
    island_uia: UiaHost,
    edge_window: HWND,
    edge_strip: EdgeStrip,
    placement: Placement,
    selected_monitor: Option<String>,
    island: Island,
    renderer: Renderer,
    tray: Option<Tray>,
    presence: Option<Presence>,
    native_osd: Option<native_osd::NativeOsd>,
    suppress_native_osd: bool,
    /// Whether volume and brightness show over full screen apps.
    fullscreen_levels: bool,
    native_toast: Option<native_toast::NativeToast>,
    suppress_native_toast: bool,
    language: island_core::settings::Language,
    fullscreen: FullscreenWatch,
    /// How many of the looks in `FULLSCREEN_CHECKS_MS` are done.
    fullscreen_checks: usize,
    cover_watch: Option<fullscreen::CoverWatch>,
    /// Whether the island is out of the way for a full screen app right now.
    out_for_fullscreen: bool,
    /// Only there while open, so that it costs nothing the rest of the time.
    settings: Option<SettingsWindow>,
    settings_theme: island_core::settings::SettingsTheme,
    last_settings_page: Page,
    last_settings_bounds: Option<island_core::settings::WindowBounds>,
    preview_restore: Option<PreviewRestore>,
    search_query: String,
    backup_note: Option<String>,
    pending_import: Option<(island_core::backup::PortableBackup, String)>,
    /// What the user chose, which Energy Saver can overrule for a while.
    material: Material,
    liquid_look: LiquidLook,
    preferences: island_core::presentation::PresentationPreferences,
    sound_wave: bool,
    album_artwork_color: bool,
    /// Whether music pauses when an AirPods earbud comes out.
    airpods_ear_pause: bool,
    reduced_motion: bool,
    visible_idle: bool,
    quick_timeout: u64,
    wave_still: bool,
    wave_style: WaveStyle,
    wave_shape: WaveShape,
    wave_pattern: WavePattern,
    media: MediaSource,
    calendar: CalendarSource,
    events: Vec<Event>,
    focus_watch: FocusWatch,
    focus_state: FocusTracker,
    /// Length of the session on screen, kept for while it is paused.
    focus_total: Millis,
    clock_timer_watch: ClockTimerWatch,
    clock_timers: Vec<ClockTimer>,
    camera_watch: CameraWatch,
    quick_radios: QuickRadios,
    quick_brightness: QuickBrightness,
    quick_previous_window: Option<HWND>,
    drives: Drives,
    /// Names of the notices the user turned off.
    notices_off: Vec<String>,
    windows_notifications: bool,
    focus_hides_notifications: bool,
    muted_apps: Vec<String>,
    notification_queue: NotificationQueue,
    notification_source: Option<NotificationSource>,
    agent_board: AgentBoard,
    agent_records: Vec<AgentRecord>,
    agent_watch: Option<AgentWatching>,
    agent_health: (SourceHealth, SourceHealth),
    agent_view: Option<LocalizedAgentView>,
    shown_agents: Option<AgentsView>,
    agent_uia_rows: AgentUiaRows,
    discard_agent_notice: bool,
    open_agents_pending: bool,
    session_locked: bool,
    active_notification: Option<Notice>,
    notification_note: Option<&'static str>,
    confirm_action: Option<Action>,
    escape_warned_calendar: bool,
    shown_notification: bool,
    /// Until when news about the network is left unsaid.
    network_quiet_until: Millis,
    copies: Copies,
    /// Tests and screenshots ignore what really happens on the computer, such
    /// as a phone connecting over Bluetooth, which would cover what they show
    /// and could put a device's name in a picture.
    quiet: bool,
    /// One preset step in milliseconds. Tests shorten it from minutes to seconds.
    preset_unit: Millis,
    tracker: SystemTracker,
    load_tracker: LoadTracker,
    cpu_sample: Option<(u64, u64, u64)>,
    indicators: Receiver<Indicator>,
    /// What AirPods tell about their earbuds and where the sound goes.
    ear_events: Receiver<EarEvent>,
    /// Whether the reports of worn earbuds are wanted, which the sources read.
    ear_switch: Arc<AtomicBool>,
    ear: EarControl,
    /// What the followed player did last, for the ear control to turn on later.
    ear_playing: bool,
    ear_session: Option<u64>,
    /// The title of the track that played last, to see it change.
    ear_title: Option<String>,
    /// The container ids of the connected AirPods and of the default audio
    /// output, which say whether the sound goes to the AirPods.
    airpods_containers: Vec<u128>,
    output_container: Option<u128>,
    audio: Option<AudioWatch>,
    _power: Option<PowerWatch>,
    _bluetooth: Option<BluetoothWatch>,
    started: Instant,
    shown: Presentation,
    island_target_bottom: i32,
    /// Upper bound in client pixels until the compositor spring settles.
    island_transition_bottom: Option<i32>,
    /// Whether the compact pill currently displays the clock.
    shown_clock: bool,
    window_visible: bool,
    raise_pending: bool,
    pointer_inside: bool,
    open_view: OpenView,
    drop_press: Option<DropPress>,
    shown_bubble: bool,
    /// What shares the pill on screen, which a click on its part opens.
    companion: Option<Kind>,
    /// Length of the track on screen, if the player accepts jumps within it.
    seekable_ms: Option<u64>,
    /// The file behind the alert on screen, which a click on it opens.
    alert_file: Option<String>,
    /// Whether that click shows the file in its folder instead.
    alert_reveals: bool,
    /// Whether a click on the alert on screen leads to the update button.
    alert_opens_update: bool,
    shown_agent_notice: Option<AgentNoticeTarget>,
    update: update::Flow,
    /// Pictures just converted, which "show" selects in their folder.
    converted: Vec<String>,
    /// What is being dragged over the island, read when it arrived.
    dragged: Vec<DroppedFile>,
    drop_view: Option<DropView>,
    /// The island itself is dragging files out, which it must not take back.
    dragging_out: bool,
    /// A file on the shelf under a pressed button, with where the press began.
    pressed_file: Option<(usize, i32, i32)>,
    /// Pictures waiting for a choice of format.
    to_convert: Vec<String>,
    sharing: Option<Sharing>,
    phone_receive: Option<PhoneReceive>,
    /// The flag defers a command-line request for direct sharing.
    listing: Option<(Listing, bool)>,
    /// The island's own network, for a phone that is not on the computer's,
    /// with its name and passphrase.
    direct: Option<(DirectLink, String, String)>,
    /// A send waits for Wi-Fi, as nothing else connects the computer.
    waiting_for_wifi: bool,
    /// Which server the firewall's answer is for, as an older one may be late.
    firewall_ticket: usize,
    /// The firewall profile of the network being served, and what stood in the
    /// phone's way there when last looked.
    firewall_watch: Option<(u32, Reach)>,
    shared_items: Option<Arc<Vec<Item>>>,
    /// Completed items to carry over when the server is down.
    shared_kept: Option<Kept>,
    /// The network changed while bytes went, to be looked at once they stop.
    phone_network_moved: bool,
    imaging: Imaging,
    media_session: Option<u64>,
    media_snapshot: Option<MediaSnapshot>,
    artwork_accent: ArtworkAccentState,
    progress_style: ProgressStyle,
    task_layout: TaskLayout,
    /// What the open music view shows, for buttons that depend on the player.
    shown_media: Option<MediaSnapshot>,
    /// Which of the two optional buttons the player on screen offers.
    offers_shuffle: bool,
    offers_repeat: bool,
    /// Where the position bar is being dragged to, from 0 to 1.
    scrub: Option<f32>,
    quick_scrub: Option<QuickPage>,
    demo_step: Option<u32>,
    indicator_demo_step: Option<usize>,
}

/// How long a copy started by an update waits, all told, for the one it
/// replaces to let go of the single-instance mutex.
const AFTER_UPDATE_WAIT: Duration = Duration::from_secs(60);

/// Creates the single-instance mutex, trying again until `deadline` while
/// another process has it. Returns the handle, and whether it is still taken.
fn claim_single_instance(name: PCWSTR, deadline: Instant) -> Result<(HANDLE, bool)> {
    loop {
        let handle = unsafe { CreateMutexW(None, true, name)? };
        let taken = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if !taken || Instant::now() >= deadline {
            return Ok((handle, taken));
        }
        // Our own handle would keep the mutex alive.
        unsafe { CloseHandle(handle)? };
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub fn run() -> Result<()> {
    let start = Instant::now();
    // A look at a new build, beside the copy the user keeps running.
    let second_copy = std::env::args().any(|a| a == "--second-copy");
    // After an update the old copy is on its way out, and still holds the mutex.
    let after_update = argument_after("--after-update");
    if let Some(pid) = after_update.as_ref().and_then(|pid| pid.parse().ok()) {
        update_install::wait_for_exit(pid);
    }
    // A second copy runs beside the holder, so it has nothing to wait for.
    let deadline = if after_update.is_some() && !second_copy {
        start + AFTER_UPDATE_WAIT
    } else {
        start
    };
    let (_single_instance, taken) = claim_single_instance(w!("Local\\Islora"), deadline)?;
    if taken && !second_copy {
        // Opening the app again is how most people will look for its settings.
        // Tests start it with arguments, and expect nothing but a quick exit.
        if std::env::args().len() == 1 {
            ask_running_copy_for_settings();
        }
        return Ok(());
    }
    // A second copy must not migrate the running copy's configuration.
    crate::platform::config_store::bootstrap(!second_copy);

    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)? };
    TASKBAR_CREATED.store(
        unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        Ordering::Relaxed,
    );

    let _dispatcher = render::create_dispatcher_queue()?;
    let island_window = window::create_island(Some(island_proc))?;
    // Tests read the screen, and need to see what they are checking.
    if !std::env::args().any(|a| a == "--capturable") {
        window::exclude_from_capture(island_window);
    }
    let edge_window = window::create_edge(Some(edge_proc))?;
    for target in [island_window, edge_window] {
        optional("drop", drop_target::register(target, &DROP_HANDLERS));
    }
    let selected_monitor = stored_monitor();
    let placement = window::place(
        island_window,
        edge_window,
        stored_style(),
        selected_monitor.as_deref(),
    )?;
    let sound_wave = stored_sound_wave();
    let album_artwork_color = stored_album_artwork_color();
    let airpods_ear_pause = stored_airpods_ear_pause();
    let reduced_motion = stored_reduced_motion();
    let visible_idle = stored_visible_idle();
    let quick_timeout = stored_quick_timeout();
    render::set_reduced_motion(reduced_motion);
    let wave_still = argument_after("--wave").as_deref() == Some("still");
    let wave_style = stored_wave_style();
    let wave_shape = stored_wave_shape();
    let wave_pattern = stored_wave_pattern();
    let wave_motion = selected_wave_motion(sound_wave, false, wave_still || reduced_motion);
    let mut renderer = Renderer::new(
        island_window,
        placement.scale,
        placement.width,
        placement.style,
        WaveConfig {
            motion: wave_motion,
            style: wave_style,
            shape: wave_shape,
            pattern: wave_pattern,
        },
    )?;
    let preferences = stored_preferences();
    renderer.set_preferences(preferences);

    if !hotkey::register(island_window) {
        eprintln!("no global shortcut available, only the top edge will open the island");
    }
    let tray = optional("system tray", Tray::add(island_window));
    let presence = optional("fullscreen presence", Presence::start(island_window));
    let notices_off = stored_notices_off();
    let windows_notifications =
        stored_windows_notifications() && !std::env::args().any(|a| a == "--no-real-notices");
    // The shell uses one host for both levels, while brightness event delivery
    // is not guaranteed for every display. Leave Windows' fallback available.
    let suppress_native_osd = stored_suppress_native_osd();
    let native_osd = None;
    let suppress_native_toast = stored_suppress_native_toast();
    let native_toast = None;
    let language = stored_language();
    crate::i18n::set(language);

    let mut island = Island::new();
    if std::env::args().any(|a| a == "--local-timers") {
        island.offer_only_timers();
    }
    // Apply the snapshot's settings before the calendar thread starts.
    apply_settings(&mut island);
    start_with_windows_by_default();
    let reported = fullscreen::fullscreen_now();
    let mut fullscreen_watch = FullscreenWatch::default();
    fullscreen_watch.report(reported, fullscreen::covers_island(island_window));
    island.set_suppressed(Suppression::Fullscreen, fullscreen_watch.active(), 0);
    if !fullscreen_watch.active() {
        window::show(edge_window);
    }

    let (sink, indicators, ear_events) = IndicatorSink::channel(island_window);
    let ear_switch = sink.ear_switch();
    let mut audio = optional("volume", AudioWatch::start(island_window, sink.clone()));
    let camera_watch = CameraWatch::start(island_window, sink.clone());
    network::start(sink.clone());
    screenshots::start(sink.clone());
    let bluetooth = optional("bluetooth", BluetoothWatch::start(sink));
    optional("lock keys", keys::start(island_window));
    optional("clipboard", clipboard::start(island_window));

    let mut tracker = SystemTracker::new();
    if let Some(name) = audio.as_mut().and_then(AudioWatch::follow_default_device) {
        tracker.audio_output_changed(name);
    }
    let output_container = audio
        .as_ref()
        .and_then(AudioWatch::default_output_container);
    tracker.monitors_changed(monitor_count());
    if let Some(code) = keys::language() {
        tracker.keyboard_language_changed(code);
    }

    let started = Instant::now();
    let startup_config = config_store::snapshot();
    let migration_report = startup_config
        .as_ref()
        .and_then(|s| s.take_migration_report());
    let startup_notice = startup_config
        .as_ref()
        .and_then(|s| config_notice::startup_notice(migration_report.as_ref(), s.mode()));
    let mut app = App {
        migration_report,
        island_window,
        island_uia: UiaHost::new(island_window, "Islora", "IsloraIslandRoot"),
        edge_window,
        edge_strip: EdgeStrip::default(),
        placement,
        selected_monitor,
        island,
        renderer,
        tray,
        presence,
        native_osd,
        suppress_native_osd,
        fullscreen_levels: stored_fullscreen_levels(),
        native_toast,
        suppress_native_toast,
        language,
        fullscreen: fullscreen_watch,
        fullscreen_checks: 0,
        cover_watch: fullscreen_watch
            .known_app()
            .and_then(fullscreen::CoverWatch::start),
        out_for_fullscreen: fullscreen_watch.active(),
        settings: None,
        settings_theme: stored_settings_theme(),
        last_settings_page: Page::default(),
        last_settings_bounds: None,
        preview_restore: None,
        search_query: String::new(),
        backup_note: None,
        pending_import: None,
        material: stored_material(),
        liquid_look: stored_liquid_look(),
        preferences,
        sound_wave,
        album_artwork_color,
        airpods_ear_pause,
        reduced_motion,
        visible_idle,
        quick_timeout,
        wave_still,
        wave_style,
        wave_shape,
        wave_pattern,
        media: MediaSource::start(island_window, started, argument_after("--only-session")),
        calendar: CalendarSource::start(
            island_window,
            argument_after("--calendar-file"),
            calendar_address(),
        ),
        events: Vec::new(),
        focus_watch: FocusWatch::start(island_window),
        focus_state: FocusTracker::default(),
        focus_total: 1,
        clock_timer_watch: ClockTimerWatch::start(island_window),
        clock_timers: Vec::new(),
        camera_watch,
        quick_radios: QuickRadios::new(island_window),
        quick_brightness: QuickBrightness::start(island_window),
        quick_previous_window: None,
        drives: Drives::new(),
        notices_off,
        windows_notifications,
        focus_hides_notifications: stored_focus_hides_notifications(),
        muted_apps: stored_muted_apps(),
        notification_queue: NotificationQueue::default(),
        notification_source: windows_notifications
            .then(|| NotificationSource::start(island_window))
            .and_then(|result| {
                result
                    .map_err(|error| eprintln!("notification thread failed: {error}"))
                    .ok()
            }),
        agent_board: AgentBoard::default(),
        agent_records: Vec::new(),
        agent_watch: None,
        agent_health: (SourceHealth::Off, SourceHealth::Off),
        agent_view: None,
        shown_agents: None,
        agent_uia_rows: AgentUiaRows::default(),
        discard_agent_notice: false,
        open_agents_pending: false,
        session_locked: false,
        active_notification: None,
        notification_note: None,
        confirm_action: None,
        escape_warned_calendar: false,
        shown_notification: false,
        network_quiet_until: 0,
        copies: Copies::default(),
        quiet: std::env::args().any(|a| a == "--no-real-notices"),
        preset_unit: if std::env::args().any(|a| a == "--short-timers") {
            1_000
        } else {
            60_000
        },
        tracker,
        load_tracker: LoadTracker::default(),
        cpu_sample: None,
        indicators,
        ear_events,
        ear_switch,
        ear: EarControl::new(),
        ear_playing: false,
        ear_session: None,
        ear_title: None,
        airpods_containers: Vec::new(),
        output_container,
        audio,
        _power: None,
        _bluetooth: bluetooth,
        started,
        shown: Presentation::Hidden,
        island_target_bottom: 0,
        island_transition_bottom: None,
        shown_clock: false,
        window_visible: false,
        raise_pending: false,
        pointer_inside: false,
        open_view: OpenView::Other,
        drop_press: None,
        companion: None,
        shown_bubble: false,
        seekable_ms: None,
        alert_file: None,
        alert_opens_update: false,
        shown_agent_notice: None,
        update: update::Flow::default(),
        shown_media: None,
        alert_reveals: false,
        converted: Vec::new(),
        dragged: Vec::new(),
        drop_view: None,
        dragging_out: false,
        pressed_file: None,
        to_convert: Vec::new(),
        sharing: None,
        phone_receive: None,
        listing: None,
        direct: None,
        waiting_for_wifi: false,
        firewall_ticket: 0,
        firewall_watch: None,
        shared_items: None,
        shared_kept: None,
        phone_network_moved: false,
        imaging: Imaging::new(island_window),
        media_session: None,
        media_snapshot: None,
        artwork_accent: ArtworkAccentState::default(),
        progress_style: stored_progress_style(),
        task_layout: stored_task_layout(),
        offers_shuffle: false,
        offers_repeat: false,
        scrub: None,
        quick_scrub: None,
        demo_step: None,
        indicator_demo_step: None,
    };
    app.apply_material();
    app.island.set_visible_idle(app.visible_idle);
    app.sync_load_timer();
    app.update_native_osd();
    app.sync_levels();
    app.update_native_toast();
    app.sync_agent_watch();
    app.sync_focus_notification_setting();
    app.notification_queue.set_muted(app.muted_apps.clone());
    app.notification_queue
        .set_high_priority(stored_high_priority_apps());
    app.notification_queue
        .set_private_apps(stored_private_apps());
    if let Some(notice) = startup_notice {
        let now = app.now();
        app.island
            .upsert_at(config_notice::startup_activity(notice, now), now);
        app.refresh();
    }
    if std::env::args().any(|a| a == "--demo-quick-controls") {
        app.island.open_quick_controls(app.now(), None);
        app.refresh();
    }
    if std::env::args().any(|a| a == "--demo-notification") {
        let now = app.now();
        let notice = Notice {
            id: u32::MAX,
            app_id: "Islora.Demo".into(),
            app: "Islora Demo".into(),
            title: tf(language, "New message", "Yeni mesaj").into(),
            body: tf(language, "Notification preview", "Bildirim \u{f6}nizlemesi").into(),
            logo: None,
        };
        let mut activity = notice.activity(now);
        activity.expires_at = Some(now + 30_000);
        app.active_notification = Some(notice);
        app.island.upsert_at(activity, now);
        app.refresh();
    }
    if std::env::args().any(|a| a == "--demo") {
        app.toggle_demo();
    }
    // Tests send a path as if it were dropped.
    if let Some(path) = argument_after("--send-file") {
        let metadata = std::fs::metadata(&path).ok();
        let is_folder = metadata.as_ref().is_some_and(|metadata| metadata.is_dir());
        let size = metadata.map_or(0, |metadata| if is_folder { 0 } else { metadata.len() });
        app.send_to_phone(vec![DroppedFile {
            path,
            size,
            is_folder,
        }]);
        if std::env::args().any(|a| a == "--send-direct") {
            if let Some((_, direct)) = &mut app.listing {
                *direct = true;
            } else if app.sharing.is_some() && !app.island.transfer_is_direct() {
                app.start_direct();
            }
        }
        app.refresh();
    }
    // Tests convert a picture as if it were dropped and a format chosen.
    if let Some(path) = argument_after("--convert-file") {
        let target = match argument_after("--convert-to").as_deref() {
            Some("png") => Target::Png,
            Some("smaller") => Target::Smaller,
            _ => Target::Jpg,
        };
        app.to_convert = vec![path];
        app.start_convert(target);
    }
    // One still view of the drop panel and what follows it, for screenshots.
    if let Some(step) = argument_after("--demo-drop").and_then(|step| step.parse().ok()) {
        app.show_drop_demo(step);
    }
    if std::env::args().any(|a| a == "--demo-indicators") {
        app.indicator_demo_step = Some(0);
        app.advance_indicator_demo();
        app.set_timer(TIMER_INDICATOR_DEMO, INDICATOR_DEMO_STEP_MS);
    }
    app.restart_ear();
    if update::source().is_some() {
        app.set_timer(TIMER_UPDATE_CHECK, UPDATE_FIRST_CHECK_MS);
    }
    APP.with(|cell| *cell.borrow_mut() = Some(app));
    // The copy an update replaced is gone by now.
    if let Ok(exe) = std::env::current_exe() {
        update_install::remove_old(&exe);
        if !is_test_copy() {
            install_record::refresh(&exe, env!("CARGO_PKG_VERSION"));
        }
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    match config_notice::start_view(settings::first_run(), &args) {
        StartView::Settings => {
            with_app(App::open_settings);
        }
        StartView::Updated => {
            // A warning about the settings file matters more than the good news.
            with_app(|app| app.show_updated(startup_notice.is_none()));
        }
        StartView::Nothing => {}
    }

    // Windows answers this with the current state, which is what tells a real
    // change from then on. The app must be there to hear it, or the first time
    // the charger is plugged in would pass for that report and show nothing.
    let power = optional("power", PowerWatch::start(island_window));
    with_app(|app| app._power = power);

    unsafe {
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            // Tab, Enter and Esc in the address box act on its window, as in a dialog.
            if settings_window::is_dialog_key(&message) {
                let _ = PostMessageW(
                    GetParent(message.hwnd).ok(),
                    WM_KEYDOWN,
                    message.wParam,
                    message.lParam,
                );
                continue;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    update_install::close_for_exit();

    hotkey::unregister(island_window);
    APP.with(|cell| cell.borrow_mut().take());
    Ok(())
}

/// The migration report the app keeps after a Reload. Only a repairing reload replaces it
/// (with the fresh report its snapshot carries); a plain refresh or a refused reload keeps it.
fn report_after_reload(
    current: Option<MigrationReport>,
    outcome: &config_store::ReloadOutcome,
) -> Option<MigrationReport> {
    match outcome {
        config_store::ReloadOutcome::Repaired(snapshot) => {
            snapshot.take_migration_report().or(current)
        }
        config_store::ReloadOutcome::Refreshed(_)
        | config_store::ReloadOutcome::StillRefused(_, _) => current,
    }
}

/// Keeps the active external notification aligned with the island scheduler.
/// While the island is suppressed, incoming notifications wait in the queue.
/// Returns true when a new notification was upserted into the island.
fn sync_external_notification(
    island: &mut Island,
    queue: &mut NotificationQueue,
    active: &mut Option<Notice>,
    now: Millis,
) -> bool {
    let suppressed = island.is_suppressed();
    queue.advance(now, suppressed);
    if active.is_some() && !island.contains(Kind::ExternalNotification) {
        *active = None;
    }
    if active.is_some() || suppressed || island.contains(Kind::ExternalNotification) {
        return false;
    }
    let Some(queued) = queue.pop_at(now, false) else {
        return false;
    };
    let activity = queued.activity(now);
    *active = Some(queued.notice);
    island.upsert_at(activity, now);
    true
}

fn clear_external_notification(island: &mut Island, active: &mut Option<Notice>) {
    *active = None;
    island.remove(Kind::ExternalNotification);
}

fn agent_switches(
    wanted: (bool, bool),
    quiet: bool,
    claude: Option<&OsStr>,
    codex: Option<&OsStr>,
) -> (bool, bool) {
    if quiet
        && !(claude.is_some_and(|dir| !dir.is_empty()) && codex.is_some_and(|dir| !dir.is_empty()))
    {
        (false, false)
    } else {
        wanted
    }
}

fn stored_agent_sessions() -> (bool, bool) {
    let activities = config_store::text().map_or_else(Default::default, |text| {
        island_core::settings::Settings::read(&text).activities
    });
    (activities.claude_sessions(), activities.codex_sessions())
}

fn agent_watch_needs_restart(
    wanted: (bool, bool),
    current: (bool, bool),
    settings_shown: bool,
) -> bool {
    // The worker can lose a directory watch even while its records are still readable,
    // so it is asked to look again.
    wanted != current || (settings_shown && wanted != (false, false))
}

fn save_agent_switch(
    on: bool,
    save: impl FnOnce(&str) -> std::io::Result<()>,
    apply: impl FnOnce(),
) -> std::result::Result<(), settings::SaveFailure> {
    let value = if on { "off" } else { "on" };
    // The window and the watch both follow the saved preference.
    settings::save_with_rollback(|| save(value), || true)?;
    apply();
    Ok(())
}

fn watches_agent(switches: (bool, bool), app: AgentApp) -> bool {
    match app {
        AgentApp::Claude => switches.0,
        AgentApp::Codex => switches.1,
    }
}

fn agent_notice(
    board: &mut AgentBoard,
    now: Millis,
    foreground: Option<AgentApp>,
    private: bool,
    suppressed: bool,
    language: Language,
) -> Option<(Activity, Option<AgentApp>)> {
    let notices = board.due_notices(now, foreground, private);
    if suppressed {
        return None;
    }
    let (title, detail, link, app) = match &notices[..] {
        [] => return None,
        [notice] => {
            let state = if notice.state == AgentState::Waiting {
                tf(language, "Needs you", "Seni bekliyor")
            } else {
                tf(language, "Ready", "Yan\u{131}t haz\u{131}r")
            };
            let title = if notice.subject.is_empty() {
                state.to_owned()
            } else {
                format!("{state} \u{b7} {}", notice.subject)
            };
            (
                title,
                notice.app.name().to_owned(),
                notice.link.clone(),
                Some(notice.app),
            )
        }
        _ => (
            format!(
                "{} {}",
                notices.len(),
                if notices.iter().any(|n| n.state == AgentState::Waiting) {
                    tf(language, "sessions need you", "oturum seni bekliyor")
                } else {
                    tf(language, "sessions ready", "oturum haz\u{131}r")
                }
            ),
            String::new(),
            AgentLink::None,
            None,
        ),
    };
    Some((
        Activity {
            title,
            detail,
            icon: Some(Icon::Agent),
            expires_at: Some(now + NOTIFICATION_MS),
            agent_link: Some(link),
            ..Activity::new(Kind::Notification)
        },
        app,
    ))
}

fn shown_agent_notice(frame: &Frame) -> Option<AgentNoticeTarget> {
    let activity = frame.activity.as_ref().filter(|activity| {
        frame.presentation == Presentation::Alert && activity.kind == Kind::Notification
    })?;
    let link = activity.agent_link.as_ref()?;
    Some(match link {
        AgentLink::ClaudeSession(_) => AgentNoticeTarget::Session(AgentApp::Claude, link.clone()),
        AgentLink::CodexThread(_) => AgentNoticeTarget::Session(AgentApp::Codex, link.clone()),
        // A grouped notice has no app detail; a terminal session still names its app.
        AgentLink::None if activity.detail.is_empty() => AgentNoticeTarget::List,
        AgentLink::None => AgentNoticeTarget::Dismiss,
    })
}

fn reconcile_agent_notice(
    island: &mut Island,
    mut frame: Frame,
    discard: &mut bool,
    now: Millis,
) -> Frame {
    if *discard {
        if let Some(notice) = frame
            .activity
            .as_ref()
            .filter(|a| a.kind == Kind::Notification)
        {
            *discard = false;
            if notice.agent_link.is_some() {
                island.remove(Kind::Notification);
                let chime = frame.chime;
                frame = island.frame(now);
                frame.chime |= chime;
            }
        } else if !island.contains(Kind::Notification) {
            *discard = false;
        }
    }
    frame
}

fn holds_back_notice(
    enabled: bool,
    focus: FocusStatus,
    windows_dnd: impl FnOnce() -> bool,
) -> bool {
    enabled && (matches!(focus, FocusStatus::Running { .. } | FocusStatus::Open) || windows_dnd())
}

fn sync_agent_view(
    island: &mut Island,
    current: &mut Option<LocalizedAgentView>,
    view: Option<AgentsView>,
    language: Language,
    now: Millis,
) {
    let localized = view.map(|view| LocalizedAgentView { view, language });
    if *current != localized {
        island.set_agents(localized.as_ref().map(|entry| entry.view.clone()), now);
        *current = localized;
    }
}

fn expanded_agents(frame: &Frame) -> Option<&AgentsView> {
    frame
        .activity
        .as_ref()
        .filter(|activity| {
            frame.presentation == Presentation::Expanded && activity.kind == Kind::Agents
        })
        .and_then(|activity| activity.agents.as_ref())
}

fn open_pending_agent_list(
    island: &mut Island,
    view: Option<&AgentsView>,
    pending: &mut bool,
    frame: Frame,
    now: Millis,
) -> Frame {
    if !*pending {
        return frame;
    }
    let Some(view) = view.filter(|_| !island.is_suppressed()) else {
        *pending = false;
        return frame;
    };
    if frame
        .activity
        .as_ref()
        .is_some_and(|a| a.kind.is_transient())
    {
        return frame;
    }
    *pending = false;
    let chime = frame.chime;
    let mut frame = open_agent_list(island, view, frame, now);
    frame.chime |= chime;
    frame
}

fn open_agent_list(island: &mut Island, view: &AgentsView, mut frame: Frame, now: Millis) -> Frame {
    let is_agents = |activity: &Activity| activity.kind == Kind::Agents;
    let promote = !frame.activity.as_ref().is_some_and(is_agents)
        && !frame.secondary.as_ref().is_some_and(is_agents);
    if promote {
        // Bring the list within reach of a click, then put its normal priority back.
        island.upsert_at(
            Activity {
                urgent_at: Some(now),
                ..Activity::new(Kind::Agents)
            },
            now,
        );
        frame = island.frame(now);
    }
    if frame.activity.as_ref().is_some_and(is_agents) {
        island.click(now);
    } else if frame.secondary.as_ref().is_some_and(is_agents) {
        island.click_secondary(now);
    }
    if promote {
        island.set_agents(Some(view.clone()), now);
    }
    island.frame(now)
}

fn agent_row_link(board: &mut AgentBoard, row: &AgentRow) -> Option<(AgentApp, AgentLink)> {
    if row.link == AgentLink::None {
        return None;
    }
    if row.state == AgentState::Ready {
        board.dismiss(row.app, &row.id);
    }
    Some((row.app, row.link.clone()))
}

impl App {
    fn now(&self) -> Millis {
        self.started.elapsed().as_millis() as Millis
    }

    fn sync_agent_watch(&mut self) -> bool {
        self.sync_agent_watch_with_retry(false)
    }

    fn sync_agent_watch_with_retry(&mut self, settings_shown: bool) -> bool {
        let wanted = stored_agent_sessions();
        let (claude, codex) = if self.quiet && wanted != (false, false) {
            (
                std::env::var_os("CLAUDE_CONFIG_DIR"),
                std::env::var_os("CODEX_HOME"),
            )
        } else {
            (None, None)
        };
        let switches = agent_switches(wanted, self.quiet, claude.as_deref(), codex.as_deref());
        let current = self
            .agent_watch
            .as_ref()
            .map_or((false, false), |watch| watch.switches);
        if !agent_watch_needs_restart(switches, current, settings_shown) {
            return false;
        }
        if switches != current {
            self.clear_agent_notice();
        }
        if !switches.0 {
            self.agent_health.0 = SourceHealth::Off;
        }
        if !switches.1 {
            self.agent_health.1 = SourceHealth::Off;
        }
        if switches == (false, false) {
            self.agent_watch = None;
            self.agent_board = AgentBoard::default();
            self.agent_records = Vec::new();
            self.agent_view = None;
            self.open_agents_pending = false;
            self.island.set_agents(None, self.now());
            return true;
        }
        self.agent_records
            .retain(|record| watches_agent(switches, record.app));
        self.update_agent_board(self.now());
        let claude = switches.0.then(claude_folder).flatten();
        let codex = switches.1.then(codex_folder).flatten();
        // A running worker is kept, so that what it has read is not forgotten.
        if let Some(watching) = &mut self.agent_watch
            && watching.watch.look_again(claude.clone(), codex.clone())
        {
            watching.switches = switches;
            return true;
        }
        self.agent_watch = None;
        let (watch, updates) = AgentWatch::start(self.island_window, claude, codex);
        self.agent_watch = Some(AgentWatching {
            switches,
            watch,
            updates,
        });
        true
    }

    fn sync_agent_suppression(&mut self, active: bool, now: Millis) {
        if self.agent_watch.is_none() {
            return;
        }
        if active {
            self.clear_agent_notice();
            self.open_agents_pending = false;
        } else if self.island.is_suppressed() {
            // A wake message may have waited while Windows was locked or asleep.
            self.agent_board.due_notices(now, None, true);
        }
    }

    fn clear_agent_notice(&mut self) {
        self.shown_agent_notice = None;
        // A calendar alert can replace the agent notice inside Island::frame.
        // If another alert covers it, wait until the notification can be checked.
        self.discard_agent_notice = self.island.contains(Kind::Notification);
    }

    fn on_agents(&mut self) {
        let Some(watch) = &self.agent_watch else {
            return;
        };
        let Some(mut update) = watch.updates.try_iter().last() else {
            return;
        };
        // A list sent before a switch was turned off can still be waiting.
        let switches = watch.switches;
        update
            .records
            .retain(|record| watches_agent(switches, record.app));
        if !switches.0 {
            update.claude = SourceHealth::Off;
        }
        if !switches.1 {
            update.codex = SourceHealth::Off;
        }
        let health = (update.claude, update.codex);
        if self.agent_health != health {
            self.agent_health = health;
            if let Some(window) = &mut self.settings
                && window.state().page == Page::Activities
            {
                let mut state = window.state().clone();
                state.agent_health = health;
                window.update(state);
            }
        }
        self.agent_records = update.records;
        self.update_agent_board(self.now());
        self.refresh();
    }

    fn update_agent_board(&mut self, now: Millis) {
        let unix_now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            });
        self.agent_board
            .update(self.agent_records.clone(), now, unix_now);
    }

    fn refresh_agents(&mut self, now: Millis) -> Option<Millis> {
        self.agent_watch.as_ref()?;
        let private = self.notification_queue.privacy_mode() || self.session_locked;
        if self.agent_board.wake_at(now) == Some(now) {
            let suppressed = self.island.is_suppressed() || self.holds_back_notices();
            let foreground = if suppressed {
                None
            } else {
                agent_link::foreground()
            };
            if let Some((activity, _)) = agent_notice(
                &mut self.agent_board,
                now,
                foreground,
                private,
                suppressed,
                self.language,
            ) {
                self.discard_agent_notice = false;
                self.announce_notice(&activity.title, &activity.detail, false);
                self.island.upsert_at(activity, now);
            }
        }
        sync_agent_view(
            &mut self.island,
            &mut self.agent_view,
            self.agent_board.view(now, private),
            self.language,
            now,
        );
        self.agent_board.wake_at(now)
    }

    /// Brings the screen in line with the state machine, then sleeps until
    /// its next deadline. This is the only path that changes what is shown.
    fn refresh(&mut self) {
        let now = self.now();
        if let Some(Stage::Waiting { until }) = self.island.transfer_stage()
            && until <= now
            && let Some(server) = &self.sharing
        {
            // The server owns the deadline while it can accept downloads.
            if let Some(sent) = server.active_progress() {
                self.island.transfer_total(server.total());
                self.island.transfer_progress(sent);
            } else {
                self.island
                    .transfer_paused(now, server.keep().finished_count());
            }
        }
        let agent_wake = self.refresh_agents(now);
        let mut frame = self.island.frame(now);
        if self.island.take_transfer_timeout() {
            self.phone_code_timed_out();
            let chime = frame.chime;
            frame = self.island.frame(now);
            frame.chime |= chime;
        }
        frame =
            reconcile_agent_notice(&mut self.island, frame, &mut self.discard_agent_notice, now);
        frame = open_pending_agent_list(
            &mut self.island,
            self.agent_view.as_ref().map(|entry| &entry.view),
            &mut self.open_agents_pending,
            frame,
            now,
        );
        if sync_external_notification(
            &mut self.island,
            &mut self.notification_queue,
            &mut self.active_notification,
            now,
        ) {
            let chime = frame.chime;
            frame = self.island.frame(now);
            frame.chime |= chime;
        }
        if self.island.quick_controls().is_none()
            && let Some(previous) = self.quick_previous_window.take()
        {
            window::controls_blur(self.island_window, previous);
        }
        // Keep the own network up until the final bytes have left.
        if self.island.transfer_stage().is_none() {
            self.clear_phone_transfer();
        }
        if let Err(error) = self.present(&frame, now) {
            eprintln!("present failed: {error}");
        }
        self.sync_island_uia(&frame, now);
        self.arm_wake(frame.wake_at.into_iter().chain(agent_wake).min(), now);
        self.arm_media_tick(&frame);
        self.arm_clock_tick(&frame);
        if frame.chime {
            if let Some(activity) = frame.activity.as_ref()
                && !activity.title.is_empty()
            {
                self.island_uia
                    .announce("islora.completion", &activity.title, true);
            }
            unsafe {
                let _ = MessageBeep(MB_ICONASTERISK);
            }
        }
    }

    /// The clock and the home view show the time, which stays on screen for as
    /// long as the pointer rests there. Nothing else would update it.
    fn arm_clock_tick(&self, frame: &Frame) {
        if frame.activity.is_none() && frame.presentation != Presentation::Hidden {
            let time = unsafe { GetLocalTime() };
            let into_minute = time.wSecond as u32 * 1_000 + time.wMilliseconds as u32;
            self.set_timer(TIMER_CLOCK, 60_000 - into_minute);
        } else {
            self.cancel_timer(TIMER_CLOCK);
        }
    }

    fn arm_media_tick(&mut self, frame: &Frame) {
        self.shown_clock = frame.presentation == Presentation::Compact
            && frame.activity.is_none()
            && frame.home.is_none()
            && frame.panel.is_none();
        let media = frame
            .activity
            .as_ref()
            .and_then(|activity| activity.media.as_ref());
        self.open_view = match &frame.activity {
            _ if frame.home.is_some() => OpenView::Home,
            _ if matches!(frame.panel, Some(PanelView::Drop(_))) => OpenView::Drop,
            _ if matches!(frame.panel, Some(PanelView::Shelf(_))) => OpenView::Shelf,
            _ if matches!(frame.panel, Some(PanelView::Convert(_))) => OpenView::Convert,
            _ if matches!(frame.panel, Some(PanelView::QuickControls(_))) => {
                OpenView::QuickControls
            }
            Some(activity) if activity.kind == Kind::Transfer => OpenView::Transfer,
            Some(activity) if activity.media.is_some() => OpenView::Media,
            Some(activity) if activity.kind == Kind::Focus => OpenView::Focus,
            Some(activity) if activity.kind == Kind::Agents => OpenView::Agents,
            Some(activity) if activity.kind == Kind::Upcoming => OpenView::Event,
            Some(activity) if activity.timer.is_some_and(|timer| timer.has_controls) => {
                OpenView::Timer
            }
            _ => OpenView::Other,
        };
        self.shown_agents = expanded_agents(frame).cloned();
        self.shown_agent_notice = shown_agent_notice(frame);
        self.seekable_ms = media
            .filter(|media| media.can_seek && media.duration_ms > 0)
            .map(|media| media.duration_ms);
        self.alert_file = frame
            .activity
            .as_ref()
            .and_then(|activity| activity.file.clone());
        self.alert_opens_update = frame
            .activity
            .as_ref()
            .is_some_and(|activity| activity.opens_update);
        self.shown_notification = frame
            .activity
            .as_ref()
            .is_some_and(|activity| activity.kind == Kind::ExternalNotification);
        self.alert_reveals = frame
            .activity
            .as_ref()
            .is_some_and(|activity| activity.reveal);
        self.shown_media = media.cloned();
        self.companion = frame.companion.as_ref().map(|activity| activity.kind);
        self.offers_shuffle = media.is_some_and(|media| media.shuffle.is_some());
        self.offers_repeat = media.is_some_and(|media| media.repeat.is_some());
        let expanded = frame.presentation == Presentation::Expanded;
        if expanded && media.is_some_and(|media| media.playing) {
            self.set_timer(TIMER_MEDIA, MEDIA_TICK_MS);
        } else {
            self.cancel_timer(TIMER_MEDIA);
        }
    }

    fn present(&mut self, frame: &Frame, now: Millis) -> Result<()> {
        if let Some(press) = self.drop_press
            && (self.reduced_motion
                || self.renderer.material_in_effect() != Material::Liquid
                || press.until(DropButtons::in_frame(frame), now).is_none())
        {
            self.drop_press = None;
            self.cancel_timer(TIMER_DROP_PRESS);
        }
        self.renderer
            .set_pressed_drop(self.drop_press.map(|press| press.button));
        let presentation = frame.presentation;
        let appearing = presentation != Presentation::Hidden && !self.window_visible;
        if presentation == Presentation::Hidden && !self.window_visible {
            return Ok(());
        }

        if self.out_for_fullscreen && presentation != Presentation::Hidden {
            window::let_island_be_clicked_through(self.island_window, true);
        }
        let next_bottom = self.frame_island_bottom(frame);
        let growth = (next_bottom - self.island_target_bottom).max(0);
        // Allow 2% of travel for the growing spring's overshoot.
        let overshoot = if self.reduced_motion {
            0
        } else {
            (growth + 49) / 50
        };
        let next_visible_bottom = next_bottom + overshoot;
        if growth > 0 {
            tray::close_overlapped_island_menu(self.placement.edge.top + next_visible_bottom);
        }

        if appearing {
            if self.out_for_fullscreen {
                self.apply_material();
            }
            self.renderer.snap_to_hidden()?;
            if tray::menu_is_open() {
                self.raise_pending = true;
                unsafe {
                    let _ = SetWindowPos(
                        self.island_window,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE,
                    );
                }
            } else {
                window::show(self.island_window);
            }
            self.window_visible = true;
        }
        let instant_accent =
            !self.album_artwork_color || self.reduced_motion || accessibility::is_high_contrast();
        self.renderer.set_liquid_look(self.liquid_look);
        let resized = self.renderer.present(
            frame,
            &clock_text(),
            now,
            self.scrub,
            self.artwork_accent.current(),
            instant_accent,
        )?;
        let with_bubble = frame.secondary.is_some();
        if resized || presentation != self.shown || with_bubble != self.shown_bubble {
            let previous_bottom = self
                .island_transition_bottom
                .unwrap_or(self.island_target_bottom);
            self.island_transition_bottom =
                (!self.reduced_motion).then_some(previous_bottom.max(next_visible_bottom));
            self.shown_bubble = with_bubble;
            window::open_region(self.island_window);
            self.cancel_timer(TIMER_HIDE);
            let (timer, delay) = match presentation {
                Presentation::Hidden => (TIMER_HIDE, HIDE_MS),
                _ => (TIMER_SETTLE, SETTLE_MS),
            };
            self.set_timer(timer, delay);
        }
        self.island_target_bottom = next_bottom;
        self.shown = presentation;
        Ok(())
    }

    fn arm_wake(&self, wake_at: Option<Millis>, now: Millis) {
        match wake_at {
            Some(at) => {
                let delay = at.saturating_sub(now).max(USER_TIMER_MINIMUM_MS);
                self.set_timer(TIMER_WAKE, delay.min(u32::MAX as Millis) as u32);
            }
            None => self.cancel_timer(TIMER_WAKE),
        }
    }

    fn set_timer(&self, id: usize, delay_ms: u32) {
        unsafe { SetTimer(Some(self.island_window), id, delay_ms, None) };
    }

    fn cancel_timer(&self, id: usize) {
        unsafe {
            let _ = KillTimer(Some(self.island_window), id);
        }
    }

    fn on_timer(&mut self, id: usize) {
        match id {
            TIMER_WAKE => {
                self.cancel_timer(TIMER_WAKE);
                self.refresh();
            }
            TIMER_SETTLE => {
                self.cancel_timer(TIMER_SETTLE);
                if self.shown != Presentation::Hidden {
                    self.settle_region();
                    self.island_transition_bottom = None;
                }
            }
            TIMER_HIDE => {
                self.cancel_timer(TIMER_HIDE);
                self.finish_hiding();
            }
            TIMER_EDGE => {
                self.cancel_timer(TIMER_EDGE);
                self.look_at_edge();
            }
            TIMER_DEMO => self.advance_demo(),
            TIMER_MEDIA | TIMER_CLOCK => self.refresh(),
            TIMER_INDICATOR_DEMO => self.advance_indicator_demo(),
            TIMER_FOCUS_CHECK => {
                self.cancel_timer(TIMER_FOCUS_CHECK);
                self.focus_watch.recheck();
            }
            TIMER_LANGUAGE => {
                self.cancel_timer(TIMER_LANGUAGE);
                self.check_language();
            }
            TIMER_SCREEN_CLIP => {
                self.cancel_timer(TIMER_SCREEN_CLIP);
                let now = self.now();
                self.copies.clip_told(now, now + SCREENSHOT_MS);
                self.show_indicator(Indicator::ScreenClip);
            }
            TIMER_RAISE => {
                self.cancel_timer(TIMER_RAISE);
                self.keep_on_top();
            }
            TIMER_DRAG_LEAVE => {
                self.cancel_timer(TIMER_DRAG_LEAVE);
                self.end_drag();
            }
            TIMER_FULLSCREEN => {
                self.cancel_timer(TIMER_FULLSCREEN);
                self.look_again_for_fullscreen();
                self.apply_fullscreen();
                self.sync_levels();
                self.schedule_fullscreen_check(self.fullscreen_checks + 1);
            }
            TIMER_DROP_PRESS => {
                self.cancel_timer(TIMER_DROP_PRESS);
                if let Some(press) = self.drop_press {
                    let now = self.now();
                    if now >= press.deadline() {
                        self.refresh();
                    } else {
                        // A message for the previous press can still be queued.
                        self.arm_drop_press(press, now);
                    }
                }
            }
            TIMER_LOAD => self.sample_system_load(),
            TIMER_UPDATE_CHECK => self.on_update_timer(),
            TIMER_UPDATE_RESULT => {
                self.cancel_timer(TIMER_UPDATE_RESULT);
                self.on_update();
            }
            TIMER_LISTED_RESULT => {
                self.cancel_timer(TIMER_LISTED_RESULT);
                self.on_listed();
            }
            TIMER_AGENTS_RESULT => {
                self.cancel_timer(TIMER_AGENTS_RESULT);
                self.on_agents();
            }
            TIMER_FIREWALL_AGAIN => {
                self.cancel_timer(TIMER_FIREWALL_AGAIN);
                self.look_at_firewall_again();
            }
            TIMER_PHONE_RECEIVE => self.update_phone_receive(),
            TIMER_DIRECT_RESULT => {
                self.cancel_timer(TIMER_DIRECT_RESULT);
                self.on_direct();
            }
            TIMER_NETWORK_RESULT => {
                self.cancel_timer(TIMER_NETWORK_RESULT);
                self.on_network_changed();
            }
            TIMER_SHARING_RESULT => {
                self.cancel_timer(TIMER_SHARING_RESULT);
                self.on_sharing();
            }
            _ => {}
        }
    }

    fn settle_region(&self) {
        let pill = self.renderer.pill_for(self.shown);
        if !self.renderer.has_bubble() {
            window::set_pill_region(self.island_window, pill, &self.placement);
            return;
        }
        let bubble = Pill::BUBBLE.scaled(self.placement.scale);
        let bubble_left = self.renderer.bubble_left(pill);
        let pill_left =
            bubble_left - island_core::layout::BUBBLE_GAP * self.placement.scale - pill.width;
        window::set_group_region(
            self.island_window,
            pill,
            pill_left,
            bubble,
            bubble_left,
            &self.placement,
        );
    }

    fn frame_island_bottom(&self, frame: &Frame) -> i32 {
        // Match the renderer's pill selection before it starts the animation.
        let pill = match frame.presentation {
            Presentation::Level => self.preferences.indicator_style.level_layout().pill,
            Presentation::Alert
                if frame
                    .activity
                    .as_ref()
                    .is_some_and(|activity| activity.indicator_percent.is_some()) =>
            {
                self.preferences.indicator_style.level_layout().pill
            }
            Presentation::Expanded
                if frame.activity.is_some()
                    && frame
                        .companion
                        .as_ref()
                        .is_some_and(|activity| activity.media.is_some()) =>
            {
                Pill::EXPANDED_WITH_STRIP
            }
            presentation => Pill::for_presentation(presentation),
        };
        let scale = self.placement.scale;
        let style = self.placement.style;
        let pill = pill.scaled(scale);
        let mut bottom = style.margin() * scale + pill.height;
        if frame.secondary.is_some() {
            let bubble = Pill::BUBBLE.scaled(scale);
            bottom = bottom.max(style.bubble_top(scale, pill, bubble) + bubble.height);
        }
        bottom.ceil() as i32
    }

    fn visible_island_bounds(&self) -> Option<tray::IslandMenuBounds> {
        let mut origin = POINT::default();
        if !unsafe { ClientToScreen(self.island_window, &mut origin) }.as_bool() {
            return None;
        }

        let scale = self.placement.scale;
        let style = self.placement.style;
        let pill = self.renderer.pill_for(self.shown);
        let mut left = self.renderer.pill_left(pill);
        let mut top = style.margin() * scale;
        let mut right = left + pill.width;
        if style == IslandStyle::Notch {
            let shoulder = island_core::layout::NOTCH_SHOULDER * scale;
            left -= shoulder;
            right += shoulder;
        }
        if self.renderer.has_bubble() {
            let bubble = Pill::BUBBLE.scaled(scale);
            let bubble_left = self.renderer.bubble_left(pill);
            let bubble_top = style.bubble_top(scale, pill, bubble);
            left = left.min(bubble_left);
            top = top.min(bubble_top);
            right = right.max(bubble_left + bubble.width);
        }
        Some(tray::IslandMenuBounds {
            target: RECT {
                left: origin.x + left.floor() as i32,
                top: origin.y + top.floor() as i32,
                right: origin.x + right.ceil() as i32,
                bottom: origin.y + self.island_target_bottom,
            },
            // WinRT drives the spring on the compositor thread. Keep both
            // endpoints covered until the window region clips the settled pill.
            animated_bottom: self
                .island_transition_bottom
                .map(|bottom| origin.y + bottom),
        })
    }

    fn finish_hiding(&mut self) {
        self.clear_pointer_hover();
        window::hide(self.island_window);
        self.window_visible = false;
        self.island_target_bottom = 0;
        self.island_transition_bottom = None;
        if let Err(error) = self.renderer.release_content() {
            eprintln!("release failed: {error}");
        }
    }

    /// Where the pointer is, if it is on the strip.
    fn pointer_on_edge(&self) -> Option<(i32, i32)> {
        let mut cursor = POINT::default();
        unsafe { GetCursorPos(&mut cursor) }.ok()?;
        let edge = self.placement.edge;
        (cursor.x >= edge.left
            && cursor.x < edge.right
            && cursor.y >= edge.top
            && cursor.y < edge.bottom)
            .then_some((cursor.x, cursor.y))
    }

    /// The pointer came onto the strip, which now lets clicks through.
    fn on_edge_pointer(&mut self) {
        let Some(at) = self.pointer_on_edge() else {
            return;
        };
        if self.edge_strip.heard(at) {
            window::let_clicks_through(self.edge_window, true);
            // Forgets clicks from before.
            button_pressed();
            self.set_timer(TIMER_EDGE, EDGE_LOOK_MS);
        }
    }

    /// The strip is gone; it starts afresh when it is back.
    fn forget_edge_pointer(&mut self) {
        self.cancel_timer(TIMER_EDGE);
        self.edge_strip = EdgeStrip::default();
        window::let_clicks_through(self.edge_window, false);
    }

    fn look_at_edge(&mut self) {
        match self
            .edge_strip
            .look(self.pointer_on_edge(), button_pressed())
        {
            EdgeStep::Wait => self.set_timer(TIMER_EDGE, EDGE_LOOK_MS),
            EdgeStep::Park => self.set_timer(TIMER_EDGE, EDGE_PARKED_MS),
            EdgeStep::Open => {
                self.set_timer(TIMER_EDGE, EDGE_LOOK_MS);
                self.island.peek(self.now());
                self.refresh();
            }
            EdgeStep::Stop => window::let_clicks_through(self.edge_window, false),
        }
    }

    fn arm_drop_press(&mut self, press: DropPress, now: Millis) {
        let delay = press.deadline().saturating_sub(now) as u32;
        if unsafe { SetTimer(Some(self.island_window), TIMER_DROP_PRESS, delay, None) } != 0 {
            self.drop_press = Some(press);
        } else {
            eprintln!(
                "arming drop press failed: {}",
                windows::core::Error::from_thread()
            );
            if self.drop_press.take().is_some() {
                self.cancel_timer(TIMER_DROP_PRESS);
                self.refresh();
            }
        }
    }

    fn release_drop_press(&mut self) {
        if let Some(press) = &mut self.drop_press
            && !press.released
        {
            press.released = true;
            let press = *press;
            let now = self.now();
            if now >= press.deadline() {
                self.refresh();
            } else {
                self.arm_drop_press(press, now);
            }
        }
    }

    fn on_button_down(&mut self, x: i32, y: i32) {
        let now = self.now();
        let pill = self.renderer.pill_for(self.shown);
        if self.renderer.on_bubble(x, y, pill) {
            self.island.click_secondary(now);
            self.refresh();
            return;
        }
        if self.on_companion(x, y, pill) {
            self.island.click_companion();
            self.refresh();
            return;
        }
        if self.shown_notification {
            if let Some(notice) = self.active_notification.clone() {
                shell::open_notice(notice.id, notice.app_id, notice.title);
                clear_external_notification(&mut self.island, &mut self.active_notification);
                self.refresh();
            }
            return;
        }
        if std::mem::take(&mut self.alert_opens_update) {
            self.island.remove(Kind::Notification);
            self.open_settings_on(Page::Updates);
            self.refresh();
            return;
        }
        if let Some(target) = self.shown_agent_notice.take() {
            self.clear_agent_notice();
            match target {
                AgentNoticeTarget::Session(app, link) => agent_link::open(app, &link),
                AgentNoticeTarget::List => {
                    self.open_agents_pending = true;
                    self.island.close_views();
                }
                AgentNoticeTarget::Dismiss => {}
            }
            self.refresh();
            return;
        }
        if let Some(file) = self.alert_file.take() {
            if self.alert_reveals {
                shell::reveal(std::mem::take(&mut self.converted));
            } else {
                screenshots::open(file);
            }
        }
        if self.shown == Presentation::Expanded {
            let (pill_x, pill_y) = self.to_expanded_pill(x, y);
            let drops = match self.open_view {
                OpenView::Media => self.shown_media.as_ref().map(DropButtons::Media),
                // Painting drops the press again where a session has no buttons.
                OpenView::Timer | OpenView::Focus => Some(DropButtons::Timer),
                OpenView::QuickControls => self
                    .island
                    .quick_controls()
                    .filter(|controls| controls.page == QuickPage::Main)
                    .map(|_| DropButtons::Quick),
                _ => None,
            };
            if let Some(button) = drop_button_at(
                drops,
                self.renderer.material_in_effect(),
                self.reduced_motion,
                (pill_x, pill_y),
            ) {
                let press = DropPress {
                    button,
                    started: now,
                    released: false,
                };
                self.arm_drop_press(press, now);
            }
            if self.open_view.has_home_shortcut() && on_home_shortcut(pill_x, pill_y) {
                self.open_quick_controls(now);
                return;
            }
            match self.open_view {
                OpenView::Media => {
                    if self.seekable_ms.is_some() && on_progress_bar(pill_x, pill_y) {
                        self.scrub = Some(progress_fraction(pill_x));
                        // Keeps the drag going when the pointer strays off the pill.
                        unsafe { SetCapture(self.island_window) };
                        self.refresh();
                        return;
                    }
                    let button = MediaButton::at(pill_x, pill_y).filter(|button| match button {
                        MediaButton::Shuffle => self.offers_shuffle,
                        MediaButton::Repeat => self.offers_repeat,
                        _ => true,
                    });
                    if let Some(button) = button {
                        self.press_media(button, now);
                        return;
                    }
                    // The demo's track is made up, and has no player.
                    if on_media_info(pill_x, pill_y) && self.demo_step.is_none() {
                        self.media.show_player();
                        self.island.click(now);
                        self.refresh();
                        return;
                    }
                }
                OpenView::Timer => {
                    match TimerButton::at(pill_x, pill_y) {
                        Some(TimerButton::Toggle) => self.island.toggle_timer(now),
                        Some(TimerButton::Cancel) => self.island.cancel_timer(),
                        None => self.island.click(now),
                    }
                    self.refresh();
                    return;
                }
                OpenView::Focus => {
                    match TimerButton::at(pill_x, pill_y) {
                        Some(TimerButton::Toggle) => self.toggle_focus(),
                        Some(TimerButton::Cancel) => self.end_focus(),
                        None => self.island.click(now),
                    }
                    // Windows reports the new state later, but the drop is under the finger now.
                    self.refresh();
                    return;
                }
                OpenView::Agents => {
                    if let Some(view) = &self.shown_agents
                        && let Some(index) =
                            agent_row_at(pill_x, pill_y, view.rows.len(), view.more > 0)
                    {
                        self.open_agent_row(index);
                        return;
                    }
                }
                OpenView::Event => {
                    if on_event_hide(pill_x, pill_y) {
                        self.island.hide_event();
                        self.refresh();
                        return;
                    }
                }
                OpenView::Home => {
                    if QUICK_SHORTCUT.contains(pill_x, pill_y) {
                        self.open_quick_controls(now);
                        return;
                    }
                    if on_settings_shortcut(pill_x, pill_y) {
                        self.open_settings();
                        return;
                    }
                    if let Some(index) = preset_at(pill_x, pill_y) {
                        self.start_preset(index, now);
                        return;
                    }
                    if let Some(mode) = StartMode::at(pill_x, pill_y) {
                        self.choose_start_mode(mode);
                        return;
                    }
                }
                OpenView::Transfer => {
                    let stage = self.island.transfer_stage();
                    let waiting = matches!(stage, Some(Stage::Waiting { .. }));
                    if stage.is_some_and(|stage| !matches!(stage, Stage::Done { .. }))
                        && on_transfer_stop(pill_x, pill_y)
                    {
                        self.island.cancel_transfer();
                        self.clear_phone_transfer();
                        self.refresh();
                        return;
                    }
                    if let Some(receiving) = &self.phone_receive {
                        if receiving.snapshot.status == ReceiveStatus::Pending
                            && on_transfer_direct(pill_x, pill_y)
                        {
                            receiving.server.approve();
                            self.update_phone_receive();
                        } else if receiving.snapshot.count > 0 && on_transfer_direct(pill_x, pill_y)
                        {
                            shell::open_folder(&receiving.folder);
                        } else if self.island.transfer_warns()
                            && matches!(self.firewall_watch, Some((_, Reach::Blocked)))
                            && on_transfer_warning(pill_x, pill_y)
                        {
                            shell::open_firewall_apps();
                        }
                        return;
                    }
                    if self.island.transfer_warns()
                        && matches!(self.firewall_watch, Some((_, Reach::Blocked)))
                        && on_transfer_warning(pill_x, pill_y)
                    {
                        // The view stays open, so the code is there once allowed.
                        shell::open_firewall_apps();
                        return;
                    }
                    if waiting
                        && !self.waiting_for_wifi
                        && !self.island.transfer_is_direct()
                        && on_transfer_direct(pill_x, pill_y)
                    {
                        self.start_direct();
                        return;
                    }
                }
                OpenView::Drop => return,
                OpenView::Shelf => {
                    let shelf = self.island.shelf();
                    match shelf_hit(pill_x, pill_y, shelf.first(), shelf.len()) {
                        Some(ShelfHit::File(index)) => {
                            self.pressed_file = Some((index, x, y));
                            unsafe { SetCapture(self.island_window) };
                            return;
                        }
                        Some(ShelfHit::Remove(index)) => self.island.remove_from_shelf(index),
                        Some(ShelfHit::Clear) => self.island.clear_shelf(),
                        Some(ShelfHit::Back) => self.island.scroll_shelf(-1),
                        Some(ShelfHit::Forward) => self.island.scroll_shelf(1),
                        None => {
                            self.island.click(now);
                            self.refresh();
                            return;
                        }
                    }
                    self.refresh();
                    return;
                }
                OpenView::Convert => {
                    if let Some(target) = Target::at(pill_x, pill_y) {
                        self.start_convert(target);
                        return;
                    }
                }
                OpenView::QuickControls => {
                    let drag_page = self.island.quick_controls().and_then(|c| {
                        if !quick_controls::SLIDER_BOUNDS.contains(pill_x, pill_y) {
                            return None;
                        }
                        let draggable = match c.page {
                            QuickPage::Volume => self.island.quick_volume().is_some(),
                            QuickPage::Brightness => self.quick_brightness.begin_scrub(),
                            _ => false,
                        };
                        draggable.then_some(c.page)
                    });
                    let brightness_scrub = drag_page == Some(QuickPage::Brightness);
                    if let Some(page) = drag_page {
                        self.quick_scrub = Some(page);
                        // SAFETY: `self.island_window` is the active island HWND; capture ends on button-up or capture-lost.
                        unsafe { SetCapture(self.island_window) };
                    }
                    self.on_quick_controls_press(pill_x, pill_y, now, brightness_scrub);
                    return;
                }
                OpenView::Other => {}
            }
        }
        if let Err(error) = self.renderer.press() {
            eprintln!("press failed: {error}");
        }
        if self.shown_clock {
            self.open_quick_controls(now);
            return;
        }
        self.island.click(now);
        self.refresh();
    }

    fn open_agent_row(&mut self, index: usize) {
        if let Some(row) = self
            .shown_agents
            .as_ref()
            .and_then(|view| view.rows.get(index))
            && let Some((app, link)) = agent_row_link(&mut self.agent_board, row)
        {
            agent_link::open(app, &link);
            self.island.close_views();
            self.refresh();
        }
    }

    fn open_quick_controls(&mut self, now: Millis) {
        self.island.open_quick_controls(
            now,
            (self.quick_timeout != 0).then_some(self.quick_timeout * 1_000),
        );
        if self.quick_previous_window.is_none() {
            self.quick_previous_window = window::controls_focus(self.island_window);
        }
        self.island.set_quick_radios(
            quick_controls::RadioState::Unknown,
            quick_controls::RadioState::Unknown,
        );
        self.quick_radios.refresh();
        self.read_quick_brightness();
        let volume = self
            .audio
            .as_ref()
            .and_then(|audio| match audio.output_level() {
                Ok(level) => level,
                Err(error) => {
                    eprintln!("reading output volume failed: {error}");
                    None
                }
            });
        self.island.set_quick_volume(volume);
        self.refresh();
    }

    fn on_quick_radios(&mut self) {
        let mut updated = false;
        for update in self.quick_radios.drain() {
            match update {
                RadioUpdate::States(wifi, bluetooth) => {
                    self.island.set_quick_radios(wifi, bluetooth);
                    updated = true;
                }
                RadioUpdate::FallbackSettings(RadioTarget::Wifi) => {
                    shell::open("ms-settings:network-wifi");
                }
                RadioUpdate::FallbackSettings(RadioTarget::Bluetooth) => {
                    shell::open("ms-settings:bluetooth");
                }
            }
        }
        if updated && self.island.quick_controls().is_some() {
            self.refresh();
        }
    }

    fn on_quick_brightness(&mut self) {
        if self.sync_quick_brightness() && self.island.quick_controls().is_some() {
            self.refresh();
        }
    }

    fn read_quick_brightness(&mut self) {
        self.quick_brightness.read();
        self.sync_quick_brightness();
    }

    fn sync_quick_brightness(&mut self) -> bool {
        let open = self.island.quick_controls().is_some();
        let brightness = self.quick_brightness.panel_value(open);
        let changed = self.island.quick_brightness() != brightness;
        self.island.set_quick_brightness(brightness);
        changed
    }

    fn on_quick_controls_click(&mut self, x: f32, y: f32, now: Millis) {
        self.on_quick_controls_press(x, y, now, false);
    }

    fn on_quick_controls_press(&mut self, x: f32, y: f32, now: Millis, brightness_scrub: bool) {
        let Some(controls) = self.island.quick_controls() else {
            return;
        };
        let page = controls.page;
        if let Some(controls) = self.island.quick_controls_mut() {
            controls.touch(now);
        }
        if quick_controls::PRIVACY_BOUNDS.contains(x, y) {
            let privacy = !self.notification_queue.privacy_mode();
            self.notification_queue.set_privacy_mode(privacy);
            self.island.set_quick_privacy(privacy);
            if privacy {
                self.clear_agent_notice();
            }
            if privacy && self.active_notification.is_some() {
                clear_external_notification(&mut self.island, &mut self.active_notification);
            }
            self.refresh();
            return;
        }
        if quick_controls::SETTINGS_BOUNDS.contains(x, y) {
            self.island.close_views();
            self.refresh();
            self.open_settings();
            return;
        }
        if page != QuickPage::Main && quick_controls::BACK_BOUNDS.contains(x, y) {
            if let Some(controls) = self.island.quick_controls_mut() {
                controls.set_page(QuickPage::Main, now);
            }
            self.refresh();
            return;
        }
        match page {
            QuickPage::Main => match QuickTarget::at(x, y) {
                Some(QuickTarget::Control(QuickControl::Wifi)) => {
                    self.quick_radios.toggle(RadioTarget::Wifi);
                }
                Some(QuickTarget::Control(QuickControl::Bluetooth)) => {
                    self.quick_radios.toggle(RadioTarget::Bluetooth);
                }
                Some(QuickTarget::Control(control)) => {
                    if control == QuickControl::Timer && self.island.open_active_countdown(now) {
                        self.refresh();
                        return;
                    }
                    let page = match control {
                        QuickControl::Volume => QuickPage::Volume,
                        QuickControl::Brightness => QuickPage::Brightness,
                        QuickControl::Timer => QuickPage::Timer,
                        QuickControl::Calendar => QuickPage::Calendar,
                        QuickControl::Wifi | QuickControl::Bluetooth => QuickPage::Main,
                    };
                    if page == QuickPage::Volume {
                        if let Some(volume) =
                            self.audio
                                .as_ref()
                                .and_then(|audio| match audio.output_level() {
                                    Ok(level) => level,
                                    Err(error) => {
                                        eprintln!("reading output volume failed: {error}");
                                        None
                                    }
                                })
                        {
                            self.island.set_quick_volume(Some(volume));
                        }
                    } else if page == QuickPage::Brightness {
                        self.read_quick_brightness();
                    }
                    if let Some(controls) = self.island.quick_controls_mut() {
                        controls.set_page(page, now);
                    }
                }
                _ => {}
            },
            QuickPage::Timer => {
                if let Some(index) = quick_controls::timer_preset_at(x, y) {
                    self.island.close_views();
                    self.start_preset(index, now);
                    return;
                }
                if let Some(mode) = quick_controls::timer_mode_at(x, y) {
                    self.choose_start_mode(mode);
                }
            }
            QuickPage::Calendar => {
                if self.island.quick_calendar().state == CalendarState::NotSet
                    && quick_controls::CALENDAR_SETUP_BOUNDS.contains(x, y)
                {
                    self.island.close_views();
                    self.refresh();
                    self.open_settings();
                    self.on_settings_action(Action::Open(Page::Activities));
                    return;
                }
            }
            QuickPage::Volume => {
                let result = if let Some(percent) = quick_controls::slider_percent(x, y) {
                    self.audio
                        .as_ref()
                        .map(|audio| audio.set_output_level(percent))
                } else if quick_controls::MUTE_BOUNDS.contains(x, y) {
                    self.audio.as_ref().map(AudioWatch::toggle_output_mute)
                } else {
                    None
                };
                match result {
                    Some(Ok(Some(level))) => self.island.set_quick_volume(Some(level)),
                    Some(Ok(None)) => {
                        self.island.set_quick_volume(None);
                        shell::open("ms-settings:sound");
                    }
                    Some(Err(error)) => {
                        eprintln!("output control failed: {error}");
                        shell::open("ms-settings:sound");
                    }
                    None if quick_controls::SLIDER_BOUNDS.contains(x, y) => {
                        shell::open("ms-settings:sound")
                    }
                    None => {}
                }
            }
            QuickPage::Brightness => {
                if let Some(percent) = quick_controls::slider_percent(x, y) {
                    if brightness_scrub {
                        self.quick_brightness.set_scrub(percent);
                    } else if !self.quick_brightness.set(percent) {
                        shell::open("ms-settings:display");
                    }
                    self.sync_quick_brightness();
                }
            }
        }
        self.refresh();
    }

    fn on_quick_controls_key(&mut self, key: VIRTUAL_KEY, shift: bool) {
        let now = self.now();
        let Some(controls) = self.island.quick_controls() else {
            return;
        };
        let page = controls.page;
        let focused = controls.focused;
        if key == VK_ESCAPE {
            self.island.close_views();
            self.refresh();
            return;
        }
        if focused == Some(QuickTarget::Slider)
            && matches!(key, VK_LEFT | VK_DOWN | VK_RIGHT | VK_UP)
        {
            if page == QuickPage::Brightness {
                let increase = matches!(key, VK_RIGHT | VK_UP);
                let sent = self.quick_brightness.step(increase);
                if sent && let Some(controls) = self.island.quick_controls_mut() {
                    controls.touch(now);
                }
                if self.sync_quick_brightness() || sent {
                    self.refresh();
                }
                return;
            }
            let current = match page {
                QuickPage::Volume => self.island.quick_volume().map(|(level, _)| level),
                _ => None,
            };
            if let Some(current) = current {
                let next = if matches!(key, VK_RIGHT | VK_UP) {
                    current.saturating_add(5).min(100)
                } else {
                    current.saturating_sub(5)
                };
                let x = (quick_controls::SLIDER_BOUNDS.x
                    + quick_controls::SLIDER_BOUNDS.width * f32::from(next) / 100.0)
                    .min(
                        quick_controls::SLIDER_BOUNDS.x + quick_controls::SLIDER_BOUNDS.width
                            - 0.01,
                    );
                self.on_quick_controls_click(x, quick_controls::SLIDER_BOUNDS.y + 10.0, now);
            }
            return;
        }
        if matches!(key, VK_TAB | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) {
            let targets = match page {
                QuickPage::Main => QuickTarget::ALL.to_vec(),
                QuickPage::Timer => {
                    let mut targets = vec![QuickTarget::Back];
                    if let Some(PanelView::QuickControls(view)) = self.island.frame(now).panel
                        && view.modes_offered
                    {
                        targets.extend(StartMode::ALL.into_iter().map(QuickTarget::TimerMode));
                    }
                    targets.extend((0..4).map(QuickTarget::TimerPreset));
                    targets.push(QuickTarget::Privacy);
                    targets.push(QuickTarget::Settings);
                    targets
                }
                QuickPage::Calendar => {
                    let mut targets = vec![QuickTarget::Back];
                    if self.island.quick_calendar().state == CalendarState::NotSet {
                        targets.push(QuickTarget::CalendarSetup);
                    }
                    targets.push(QuickTarget::Privacy);
                    targets.push(QuickTarget::Settings);
                    targets
                }
                QuickPage::Volume => {
                    let mut targets = vec![QuickTarget::Back, QuickTarget::Slider];
                    if self.island.quick_volume().is_some() {
                        targets.push(QuickTarget::Mute);
                    }
                    targets.push(QuickTarget::Privacy);
                    targets.push(QuickTarget::Settings);
                    targets
                }
                QuickPage::Brightness => vec![
                    QuickTarget::Back,
                    QuickTarget::Slider,
                    QuickTarget::Privacy,
                    QuickTarget::Settings,
                ],
            };
            let forward = !matches!(key, VK_LEFT | VK_UP) && !(key == VK_TAB && shift);
            if let Some(controls) = self.island.quick_controls_mut() {
                controls.move_focus_in(&targets, forward, now);
            }
            self.refresh();
            self.island_uia.notify_focus_changed();
            return;
        }
        if !matches!(key, VK_RETURN | VK_SPACE) {
            return;
        }
        let point = match focused {
            Some(QuickTarget::Control(control)) => {
                let bounds = control.bounds();
                Some((
                    bounds.x + bounds.width / 2.0,
                    bounds.y + bounds.height / 2.0,
                ))
            }
            Some(QuickTarget::Privacy) => Some((
                quick_controls::PRIVACY_BOUNDS.x + 10.0,
                quick_controls::PRIVACY_BOUNDS.y + 10.0,
            )),
            Some(QuickTarget::Settings) => Some((
                quick_controls::SETTINGS_BOUNDS.x + 10.0,
                quick_controls::SETTINGS_BOUNDS.y + 10.0,
            )),
            Some(QuickTarget::Back) => Some((
                quick_controls::BACK_BOUNDS.x + 10.0,
                quick_controls::BACK_BOUNDS.y + 10.0,
            )),
            Some(QuickTarget::Mute) => Some((
                quick_controls::MUTE_BOUNDS.x + 10.0,
                quick_controls::MUTE_BOUNDS.y + 10.0,
            )),
            Some(QuickTarget::CalendarSetup) => Some((
                quick_controls::CALENDAR_SETUP_BOUNDS.x + 10.0,
                quick_controls::CALENDAR_SETUP_BOUNDS.y + 10.0,
            )),
            Some(QuickTarget::TimerMode(mode)) => {
                let bounds = quick_controls::timer_mode_bounds(mode);
                Some((
                    bounds.x + bounds.width / 2.0,
                    bounds.y + bounds.height / 2.0,
                ))
            }
            Some(QuickTarget::TimerPreset(index)) => {
                quick_controls::timer_preset_bounds(index as usize).map(|bounds| {
                    (
                        bounds.x + bounds.width / 2.0,
                        bounds.y + bounds.height / 2.0,
                    )
                })
            }
            Some(QuickTarget::Slider) if page == QuickPage::Brightness => {
                self.on_quick_brightness();
                if !self.quick_brightness.accepts_absolute_values() {
                    shell::open("ms-settings:display");
                }
                None
            }
            Some(QuickTarget::Slider)
                if page == QuickPage::Volume && self.island.quick_volume().is_none() =>
            {
                Some((
                    quick_controls::SLIDER_BOUNDS.x + 10.0,
                    quick_controls::SLIDER_BOUNDS.y + 10.0,
                ))
            }
            _ => None,
        };
        if let Some((x, y)) = point {
            self.on_quick_controls_click(x, y, now);
        }
    }

    /// Beside play, a button skips a track, or jumps within a video that has
    /// none to skip, or does nothing if the player takes neither.
    fn press_media(&mut self, button: MediaButton, now: Millis) {
        // Whatever it does, the user is in charge of the music now.
        self.ear.user_acted();
        let Some(media) = &self.shown_media else {
            self.media.press(button);
            return;
        };
        let forward = button == MediaButton::Next;
        match (button, media.sides()) {
            (MediaButton::Previous | MediaButton::Next, Sides::Jumps) => {
                let target = media.jump_target(forward, now);
                self.media.seek(target);
                self.island.seek_media(target, now);
                self.refresh();
            }
            (MediaButton::Previous | MediaButton::Next, Sides::Unavailable) => {}
            (MediaButton::Previous, _) if !media.can_previous => {}
            (MediaButton::Next, _) if !media.can_next => {}
            _ => {
                self.media.press(button);
                if self.drop_press.is_some() {
                    // The player reports its new state later, but the drop is under the finger now.
                    self.refresh();
                }
            }
        }
    }

    fn start_preset(&mut self, index: usize, now: Millis) {
        let minutes = self.island.presets()[index];
        match self.island.start_mode() {
            StartMode::Focus => {
                focus::start_session(self.island_window, minutes);
                // The Clock app can take seconds to start, and this must feel instant.
                self.focus_state
                    .expect_start((minutes * 60_000) as i64, unix_now());
                self.set_timer(TIMER_FOCUS_CHECK, START_WAIT_MS as u32);
                self.island.close_views();
                self.load_focus();
            }
            StartMode::Timer => {
                self.island.start_timer(minutes * self.preset_unit, now);
                self.refresh();
            }
        }
    }

    /// No Clock app to run sessions, so the island counts by itself from now on.
    fn on_focus_refused(&mut self, minutes: Millis) {
        let now = self.now();
        self.cancel_timer(TIMER_FOCUS_CHECK);
        self.focus_state = FocusTracker::default();
        self.island.offer_only_timers();
        self.island.set_focus(FocusView::Off, now);
        self.island.start_timer(minutes * self.preset_unit, now);
        self.refresh();
    }

    /// Shows at once what a command will do. Windows has a moment to agree,
    /// after which it is asked, in case the Clock app ignored the command.
    fn expect_focus(&mut self, status: FocusStatus) {
        self.focus_state.expect_change(status, unix_now());
        self.set_timer(TIMER_FOCUS_CHECK, CHANGE_WAIT_MS as u32);
        self.load_focus();
    }

    fn toggle_focus(&mut self) {
        let wall_now = unix_now();
        match self.focus_state.status() {
            FocusStatus::Paused {
                remaining_ms,
                on_break,
            } => {
                focus::resume_session();
                let ends = wall_now + remaining_ms as i64;
                let started = ends - self.focus_total as i64;
                self.expect_focus(FocusStatus::Running {
                    started,
                    ends,
                    on_break,
                });
            }
            FocusStatus::Running { ends, on_break, .. } => {
                focus::pause_session();
                let remaining_ms = (ends - wall_now).max(0) as u64;
                self.expect_focus(FocusStatus::Paused {
                    remaining_ms,
                    on_break,
                });
            }
            _ => focus::pause_session(),
        }
    }

    fn end_focus(&mut self) {
        focus::end_session();
        self.island.close_views();
        self.expect_focus(FocusStatus::Idle);
    }

    fn on_calendar(&mut self) {
        let Some(update) = self.calendar.latest() else {
            return;
        };
        let state = update.apply(&mut self.events);
        self.island.set_calendar_state(state);
        self.load_schedule();
    }

    fn on_clock_timers(&mut self) {
        if let Some(timers) = self.clock_timer_watch.latest() {
            self.clock_timers = timers;
            self.load_clock_timer();
        }
    }

    /// Stored in wall clock time for the same reason as the events below.
    fn load_clock_timer(&mut self) {
        let (now, wall_now) = (self.now(), unix_now());
        let timer = clock_timer::current(&self.clock_timers, wall_now)
            .and_then(|timer| Some((timer.countdown(now, wall_now)?, timer.name.clone())));
        self.island.set_clock_timer(timer, now);
        self.refresh();
    }

    /// Events are stored in wall clock time and mapped to the island's clock
    /// here, which also keeps them right after the laptop has been asleep.
    fn load_schedule(&mut self) {
        let (now, wall_now) = (self.now(), unix_now());
        let upcoming = self
            .events
            .iter()
            .filter(|event| event.start > wall_now)
            .filter_map(|event| {
                let (time, when) = ics::local_labels(event.start, wall_now)?;
                Some(Upcoming {
                    start: now + (event.start - wall_now) as Millis,
                    wall_start: event.start,
                    title: event.title.clone(),
                    location: event.location.clone(),
                    time,
                    when,
                })
            })
            .collect();
        self.island.set_schedule(upcoming, now);
        self.refresh();
    }

    fn on_focus(&mut self) {
        let Some(status) = self.focus_watch.latest() else {
            return;
        };
        match self.focus_state.report(status, unix_now()) {
            FocusReport::TooEarly => return,
            FocusReport::Taken => self.load_focus(),
            // The Clock app took the link and did nothing with it. The time the
            // user asked for still runs, here on the island.
            FocusReport::NeverStarted { remaining_ms } => {
                self.load_focus();
                self.island.start_timer(remaining_ms, self.now());
                self.refresh();
            }
        }
        self.cancel_timer(TIMER_FOCUS_CHECK);
    }

    fn load_focus(&mut self) {
        let (now, wall_now) = (self.now(), unix_now());
        let view = match self.focus_state.status() {
            FocusStatus::Idle => FocusView::Off,
            FocusStatus::Open => FocusView::Open,
            FocusStatus::Running { ends, .. } if ends <= wall_now => FocusView::Off,
            FocusStatus::Running {
                started,
                ends,
                on_break,
            } => {
                self.focus_total = (ends - started) as Millis;
                FocusView::Running {
                    ends_at: now + (ends - wall_now) as Millis,
                    total: self.focus_total,
                    on_break,
                }
            }
            FocusStatus::Paused {
                remaining_ms,
                on_break,
            } => FocusView::Paused {
                remaining: remaining_ms,
                total: self.focus_total.max(remaining_ms),
                on_break,
            },
        };
        if self.focus_hides_notifications {
            let focused = matches!(view, FocusView::Running { .. } | FocusView::Open);
            self.notification_queue.set_focus(focused);
            if focused {
                clear_external_notification(&mut self.island, &mut self.active_notification);
            }
        }
        self.island.set_focus(view, now);
        self.refresh();
    }

    fn sync_focus_notification_setting(&mut self) {
        self.notification_queue.set_focus(
            self.focus_hides_notifications
                && matches!(
                    self.focus_state.status(),
                    FocusStatus::Running { .. } | FocusStatus::Open
                ),
        );
        if self
            .notification_queue
            .set_hide_during_dnd(self.focus_hides_notifications)
        {
            self.clear_agent_notice();
            clear_external_notification(&mut self.island, &mut self.active_notification);
        }
    }

    fn on_notifications(&mut self) {
        let Some(source) = &self.notification_source else {
            return;
        };
        let now = self.now();
        let suppressed = self.island.is_suppressed();
        let updates: Vec<_> = source.updates().collect();
        let mut reader_health_changed = false;
        let mut settings_health_changed = false;
        let mut ask_for_access = false;
        for update in updates {
            match update {
                NotificationUpdate::Seed(ids) => self.notification_queue.seed(ids),
                NotificationUpdate::Added(notice) => {
                    if self.agent_watch.is_some()
                        && let Some(app) = agent_link::app_of_notice(&notice.app_id)
                    {
                        self.agent_board.windows_notice(app, now);
                    }
                    self.notification_queue.add_at(notice, now, suppressed)
                }
                NotificationUpdate::Removed(id) => {
                    self.notification_queue.remove(id);
                    if self
                        .active_notification
                        .as_ref()
                        .is_some_and(|notice| notice.id == id)
                    {
                        clear_external_notification(
                            &mut self.island,
                            &mut self.active_notification,
                        );
                    }
                }
                NotificationUpdate::Health(health) => {
                    reader_health_changed = true;
                    ask_for_access |= health == NotificationHealth::AccessUnspecified;
                    let note = match health {
                        NotificationHealth::Ok => None,
                        NotificationHealth::AccessUnspecified => Some(crate::i18n::t(
                            "Waiting for you to allow this in Windows. If nothing appears, turn it off and on.",
                            "Windows'ta izin vermen bekleniyor. Bir \u{15f}ey \u{e7}\u{131}kmazsa kapat\u{131}p a\u{e7}.",
                        )),
                        NotificationHealth::AccessDenied => Some(crate::i18n::t(
                            "Windows notification access was denied. Grant access in Windows Settings.",
                            "Windows bildirim eri\u{15f}imi reddedildi. Windows Ayarlar\u{131}'ndan izin verin.",
                        )),
                        NotificationHealth::ReadFailed => Some(crate::i18n::t(
                            "Windows notifications could not be read. Islora will retry.",
                            "Windows bildirimleri okunamad\u{131}. Islora tekrar deneyecek.",
                        )),
                        NotificationHealth::WorkerFailed => Some(crate::i18n::t(
                            "Notifications stopped. Turn this off and on again.",
                            "Bildirimler durdu. Bunu kapat\u{131}p yeniden a\u{e7}.",
                        )),
                    };
                    if self.notification_note != note {
                        self.notification_note = note;
                        settings_health_changed = true;
                    }
                }
                NotificationUpdate::Dnd(dnd) => {
                    if self.notification_queue.set_dnd(dnd) {
                        self.clear_agent_notice();
                        clear_external_notification(
                            &mut self.island,
                            &mut self.active_notification,
                        );
                    }
                }
            }
        }
        if reader_health_changed {
            self.update_native_toast();
        }
        self.refresh();
        if settings_health_changed {
            self.sync_settings_window();
        }
        if ask_for_access
            && windows_notifications_by_default(config_store::text().as_deref(), is_test_copy())
        {
            self.ask_for_notifications();
        }
    }

    /// Asks Windows once. That the setting is then written down keeps every
    /// later start from asking again.
    fn ask_for_notifications(&mut self) {
        let Some(source) = &self.notification_source else {
            return;
        };
        if let Err(error) = settings::try_remember("windows_notifications", "on") {
            eprintln!("notification access not requested: {error}");
            return;
        }
        if let Err(error) = source.request_access() {
            eprintln!("notification access request failed: {error}");
        }
    }

    fn mute_app(&mut self, app_id: &str) {
        if !self.muted_apps.iter().any(|muted| muted == app_id) {
            let previous = self.muted_apps.clone();
            let previous_queue = self.notification_queue.clone();
            self.muted_apps.push(app_id.to_owned());
            self.notification_queue.set_muted(self.muted_apps.clone());
            if !settings::persist_or_rollback("muted_apps", &self.muted_apps.join(","), || {
                self.muted_apps = previous;
                self.notification_queue = previous_queue;
                true
            }) {
                if config_store::take_reload_request() {
                    self.reload();
                }
                self.refresh();
                self.sync_settings_window();
                return;
            }
            if config_store::take_reload_request() {
                self.reload();
            }
        }
        if self
            .active_notification
            .as_ref()
            .is_some_and(|notice| notice.app_id == app_id)
        {
            clear_external_notification(&mut self.island, &mut self.active_notification);
        }
        self.refresh();
        self.sync_settings_window();
    }

    fn on_time_changed(&mut self) {
        self.load_focus();
        self.load_clock_timer();
        self.load_schedule();
    }

    fn on_resume(&mut self) {
        self.network_quiet_until = self.now() + NETWORK_QUIET_AFTER_WAKE_MS;
        if self.focus_state.status() != FocusStatus::Idle {
            self.focus_watch.recheck();
        }
        self.on_time_changed();
        self.calendar.refresh_if_stale();
    }

    fn is_turned_off(&self, notice: &str) -> bool {
        self.notices_off.iter().any(|name| name == notice)
    }

    fn on_camera(&mut self) {
        let Some(app) = self.camera_watch.latest() else {
            return;
        };
        if self.quiet {
            return;
        }
        self.island
            .set_camera(app.filter(|_| !self.is_turned_off("camera")));
        self.refresh();
    }

    fn check_language(&mut self) {
        if self.quiet {
            return;
        }
        if let Some(indicator) =
            keys::language().and_then(|code| self.tracker.keyboard_language_changed(code))
        {
            self.show_indicator(indicator);
        }
    }

    fn on_clipboard(&mut self) {
        if self.quiet {
            return;
        }
        let Some(indicator) = clipboard::copied() else {
            return;
        };
        let kind = match &indicator {
            Indicator::Copied {
                what: CLIPBOARD_IMAGE,
            } => CopyKind::Picture,
            Indicator::Copied {
                what: CLIPBOARD_FILE,
            } => CopyKind::File,
            _ => CopyKind::Text,
        };
        match self.copies.copied(kind, self.now()) {
            CopyNotice::Show => {
                // A clip still waiting for its file is old news by now.
                self.cancel_timer(TIMER_SCREEN_CLIP);
                self.show_indicator(indicator);
            }
            CopyNotice::AwaitClip => self.set_timer(TIMER_SCREEN_CLIP, SCREEN_CLIP_SETTLE_MS),
            CopyNotice::Silent => {}
        }
    }

    fn on_device_change(&mut self, wparam: WPARAM, lparam: LPARAM) {
        if self.quiet {
            return;
        }
        for indicator in self.drives.changed(wparam, lparam) {
            self.show_indicator(indicator);
        }
    }

    /// A laptop on modern standby only sleeps with its display off, and may
    /// never announce a resume, so the display coming back counts as one.
    fn on_display(&mut self, on: bool) {
        self.set_suppressed(Suppression::DisplayOff, !on);
        if on {
            self.on_resume();
        }
    }

    fn reload(&mut self) {
        self.preview_restore = None;
        let outcome = config_store::reload();
        self.migration_report = report_after_reload(self.migration_report.take(), &outcome);
        apply_settings(&mut self.island);
        self.preferences = stored_preferences();
        self.renderer.set_preferences(self.preferences);
        let monitor = stored_monitor();
        if monitor != self.selected_monitor {
            self.selected_monitor = monitor;
            self.on_display_changed();
        }
        self.progress_style = stored_progress_style();
        self.task_layout = stored_task_layout();
        self.notices_off = stored_notices_off();
        self.focus_hides_notifications = stored_focus_hides_notifications();
        self.sync_focus_notification_setting();
        self.muted_apps = stored_muted_apps();
        self.notification_queue.set_muted(self.muted_apps.clone());
        self.notification_queue
            .set_high_priority(stored_high_priority_apps());
        self.notification_queue
            .set_private_apps(stored_private_apps());
        let wanted_notifications = stored_windows_notifications() && !self.quiet;
        if wanted_notifications != self.windows_notifications {
            self.windows_notifications = wanted_notifications;
            self.notification_source = wanted_notifications
                .then(|| NotificationSource::start(self.island_window))
                .and_then(|result| {
                    result
                        .map_err(|error| eprintln!("notification thread failed: {error}"))
                        .ok()
                });
            if !wanted_notifications {
                self.notification_queue.clear();
                self.notification_note = None;
                clear_external_notification(&mut self.island, &mut self.active_notification);
            }
        }
        self.suppress_native_osd = stored_suppress_native_osd();
        self.update_native_osd();
        self.fullscreen_levels = stored_fullscreen_levels();
        self.sync_levels();
        self.suppress_native_toast = stored_suppress_native_toast();
        self.update_native_toast();
        let language = stored_language();
        if language != self.language {
            self.language = language;
            crate::i18n::set(language);
            if let Some(window) = &self.settings {
                window.sync_language();
            }
        }
        self.sync_load_timer();
        self.sync_agent_watch();
        self.calendar.set_address(calendar_address());
        self.sound_wave = stored_sound_wave();
        self.album_artwork_color = stored_album_artwork_color();
        self.sync_artwork_accent();
        let ear_pause = stored_airpods_ear_pause();
        if ear_pause != self.airpods_ear_pause {
            self.airpods_ear_pause = ear_pause;
            self.restart_ear();
        }
        self.reduced_motion = stored_reduced_motion();
        self.visible_idle = stored_visible_idle();
        self.island.set_visible_idle(self.visible_idle);
        self.quick_timeout = stored_quick_timeout();
        render::set_reduced_motion(self.reduced_motion);
        self.wave_style = stored_wave_style();
        if let Err(error) = self.renderer.set_wave_style(self.wave_style) {
            eprintln!("wave style failed: {error}");
        }
        self.wave_shape = stored_wave_shape();
        if let Err(error) = self.renderer.set_wave_shape(self.wave_shape) {
            eprintln!("wave shape failed: {error}");
        }
        self.wave_pattern = stored_wave_pattern();
        if let Err(error) = self.renderer.set_wave_pattern(self.wave_pattern) {
            eprintln!("wave pattern failed: {error}");
        }
        self.apply_wave();
        self.settings_theme = stored_settings_theme();
        self.material = stored_material();
        self.liquid_look = stored_liquid_look();
        self.apply_material();
        self.set_style(stored_style());
        // Redraws too; the dates of the events follow the language.
        self.load_schedule();
    }

    /// Puts the chosen material on, unless Windows has a reason against it now.
    /// Over a full screen app it is black: glass would work on every frame of it.
    fn apply_material(&mut self) {
        let transparency = transparency_allowed() && !self.out_for_fullscreen;
        let material = self
            .material
            .in_effect(transparency, self.tracker.strict_saver_on());
        if let Err(error) = self.renderer.set_material(material) {
            eprintln!("material failed: {error}");
        }
    }

    fn open_settings(&mut self) {
        self.show_settings(None);
    }

    /// Brings up the settings on `page`, whether or not they are open.
    fn open_settings_on(&mut self, page: Page) {
        if self.settings.is_some() {
            self.on_settings_action(Action::Open(page));
        }
        self.show_settings(Some(page));
    }

    fn show_settings(&mut self, wanted: Option<Page>) {
        if let Some(window) = &self.settings {
            window.bring_to_front();
            return;
        }
        let address = config_store::text()
            .and_then(|text| config::read_value(&text, "calendar_ics_url"))
            .unwrap_or_default();
        let hidden_away = std::env::args().any(|a| a == "--settings-offscreen");
        if !hidden_away && self.last_settings_bounds.is_none() {
            let (saved_page, saved_bounds) = load_settings_window_state();
            if let Some(saved_page) = saved_page {
                self.last_settings_page = saved_page;
            }
            self.last_settings_bounds = saved_bounds;
        }
        let page = wanted.unwrap_or_else(|| {
            argument_after("--settings-page")
                .and_then(|page| page.parse::<usize>().ok())
                .and_then(|page| Page::ALL.get(page).copied())
                .unwrap_or(self.last_settings_page)
        });
        if self.sync_agent_watch_with_retry(true) {
            self.refresh();
        }
        let state = self.settings_state(page);
        match SettingsWindow::open(
            self.island_window,
            Some(settings_proc),
            state,
            &address,
            self.last_settings_bounds,
            hidden_away,
        ) {
            Ok(window) => self.settings = Some(window),
            Err(error) => eprintln!("settings window failed: {error}"),
        }
    }

    fn settings_state(&self, page: Page) -> SettingsState {
        SettingsState {
            page,
            settings_theme: self.settings_theme,
            // The preview can try another surface without moving the settings rows.
            material: self
                .preview_restore
                .map_or(self.material, |saved| saved.material),
            preview_material: self.preview_restore.map(|_| self.material),
            liquid_look: self.liquid_look,
            preferences: self.preferences,
            style: self.placement.style,
            layout: self.task_layout,
            progress: self.progress_style,
            monitor_label: self.monitor_label(),
            sound_wave: self.sound_wave,
            album_artwork_color: self.album_artwork_color,
            artwork_accent: self.artwork_accent.current().map(|(_, rgb)| rgb),
            airpods_ear_pause: self.airpods_ear_pause,
            agent_sessions: stored_agent_sessions(),
            agent_health: self.agent_health,
            reduced_motion: self.reduced_motion,
            visible_idle: self.visible_idle,
            suppress_native_osd: self.suppress_native_osd,
            native_osd_status: Some(self.native_osd_status_text()),
            fullscreen_levels: self.fullscreen_levels,
            quick_timeout: self.quick_timeout,
            battery_saver: self.tracker.strict_saver_on(),
            wave_style: self.wave_style,
            wave_shape: self.wave_shape,
            wave_pattern: self.wave_pattern,
            notices_off: self.notices_off.clone(),
            windows_notifications: self.windows_notifications,
            suppress_native_toast: self.suppress_native_toast,
            focus_hides_notifications: self.focus_hides_notifications,
            muted_app_count: self.muted_apps.len(),
            presets: self.island.presets(),
            mode: self.island.start_mode(),
            autostart: autostart::is_on(),
            language: self.language,
            demo_running: self.demo_step.is_some(),
            calendar_note: None,
            notification_note: self.notification_note,
            confirm_action: self.confirm_action,
            overrides: self.override_badges(),
            search_query: self.search_query.clone(),
            health: self.health_state(),
            backup_note: self.backup_note.clone(),
            import_preview: self
                .pending_import
                .as_ref()
                .map(|(_, summary)| summary.clone()),
            config_status: config_store::snapshot()
                .and_then(|s| {
                    config_notice::status(
                        self.migration_report.as_ref(),
                        s.mode(),
                        s.writes_allowed(),
                    )
                })
                .map(|status| status.lines(self.language)),
            update_check: stored_update_check(),
            update: self.update.status,
        }
    }

    fn paint_settings(&mut self) -> bool {
        match &mut self.settings {
            Some(window) => {
                window.paint(self.renderer.painter());
                true
            }
            None => false,
        }
    }

    fn on_settings_click(&mut self, x: i32, y: i32) {
        let Some(window) = &mut self.settings else {
            return;
        };
        if let Some(action) = window.action_at(x, y) {
            window.focus_on(action);
            self.on_settings_action(action);
        }
    }

    fn on_settings_key(&mut self, key: VIRTUAL_KEY, shift: bool) {
        if let Some(action) = self
            .settings
            .as_mut()
            .and_then(|window| window.on_key(key, shift))
        {
            self.on_settings_action(action);
        }
    }

    fn health_state(&self) -> island_core::settings::HealthState {
        use island_core::settings::HealthState;
        let Some(snapshot) = config_store::snapshot() else {
            return HealthState::NotReady;
        };
        let status = config_notice::status(
            self.migration_report.as_ref(),
            snapshot.mode(),
            snapshot.writes_allowed(),
        );
        config_notice::health(status, snapshot.writes_allowed())
    }

    fn on_settings_search_changed(&mut self) {
        let Some(query) = self.settings.as_ref().map(SettingsWindow::search_text) else {
            return;
        };
        if query == self.search_query {
            return;
        }
        self.clear_settings_preview();
        let search_was_shown = !self.search_query.trim().is_empty();
        self.search_query = query;
        if let Some(page) = self.settings.as_ref().map(|w| w.state().page) {
            if page == Page::Activities
                && search_was_shown
                && self.search_query.trim().is_empty()
                && self.sync_agent_watch_with_retry(true)
            {
                self.refresh();
            }
            let state = self.settings_state(page);
            if let Some(window) = &mut self.settings {
                window.update(state);
            }
        }
    }

    fn finish_backup_export(&mut self, outcome: std::io::Result<()>) {
        let note = match outcome {
            Ok(()) => tf(
                self.language,
                "Backup exported successfully (calendar address excluded).",
                "Yedek ba\u{15f}ar\u{131}yla d\u{131}\u{15f}a aktar\u{131}ld\u{131} (takvim adresi dahil edilmedi).",
            ),
            Err(_) => tf(
                self.language,
                "The backup file couldn't be written.",
                "Yedek dosyas\u{131} yaz\u{131}lamad\u{131}.",
            ),
        };
        self.backup_note = Some(note.to_owned());
        if let Some(page) = self.settings.as_ref().map(|w| w.state().page) {
            let state = self.settings_state(page);
            if let Some(window) = &mut self.settings {
                window.update(state);
            }
        }
    }

    fn prepare_backup_import(&mut self, outcome: std::io::Result<Vec<u8>>) {
        self.pending_import = None;
        match outcome {
            Err(_) => {
                self.backup_note = Some(
                    tf(
                        self.language,
                        "The backup file couldn't be read.",
                        "Yedek dosyas\u{131} okunamad\u{131}.",
                    )
                    .to_owned(),
                );
            }
            Ok(bytes) => match island_core::backup::parse_and_verify(&bytes) {
                Ok(backup) => {
                    let current = config_store::text().unwrap_or_default();
                    let preview = island_core::backup::preview_merge(&current, &backup);
                    let lang = self.language;
                    let summary = format!(
                        "{}: {} {}, {} {}, {} {} ({})",
                        tf(lang, "Preview", "\u{d6}nizleme"),
                        preview.added_count(),
                        tf(lang, "to add", "eklenecek"),
                        preview.changed_count(),
                        tf(lang, "to change", "de\u{11f}i\u{15f}ecek"),
                        preview.unchanged_count(),
                        tf(lang, "unchanged", "ayn\u{131}"),
                        tf(
                            lang,
                            "calendar address stays the same",
                            "takvim adresi korunur"
                        ),
                    );
                    self.backup_note = None;
                    self.pending_import = Some((backup, summary));
                }
                Err(err) => {
                    use island_core::backup::BackupError;
                    let msg = match err {
                        BackupError::Oversized(_) => tf(
                            self.language,
                            "The backup file is too large (64 KB maximum).",
                            "Yedek dosyas\u{131} \u{e7}ok b\u{fc}y\u{fc}k (en fazla 64 KB).",
                        ),
                        BackupError::InvalidJson(_) | BackupError::MissingField(_) => tf(
                            self.language,
                            "Invalid JSON backup file.",
                            "Ge\u{e7}ersiz JSON yedek dosyas\u{131}.",
                        ),
                        BackupError::UnsupportedFutureVersion(_) => tf(
                            self.language,
                            "This backup version isn't supported.",
                            "Bu yedek s\u{fc}r\u{fc}m\u{fc} desteklenmiyor.",
                        ),
                        BackupError::IntegrityMismatch => tf(
                            self.language,
                            "The backup failed its integrity check (SHA-256).",
                            "Yedek b\u{fc}t\u{fc}nl\u{fc}k do\u{11f}rulamas\u{131} (SHA-256) ba\u{15f}ar\u{131}s\u{131}z.",
                        ),
                        BackupError::UnsupportedKey(_) => tf(
                            self.language,
                            "The backup contains a setting that isn't supported.",
                            "Yedek desteklenmeyen bir ayar i\u{e7}eriyor.",
                        ),
                        BackupError::InvalidValue(_) => tf(
                            self.language,
                            "The backup contains an invalid value.",
                            "Yedek ge\u{e7}ersiz bir de\u{11f}er i\u{e7}eriyor.",
                        ),
                    };
                    self.backup_note = Some(msg.to_owned());
                }
            },
        }
        if let Some(page) = self.settings.as_ref().map(|w| w.state().page) {
            let state = self.settings_state(page);
            if let Some(window) = &mut self.settings {
                window.update(state);
            }
        }
    }

    fn on_settings_escape(&mut self) -> bool {
        let Some(window) = &mut self.settings else {
            return true;
        };
        if window.search_has_focus() || !self.search_query.is_empty() {
            let search_was_shown = !self.search_query.trim().is_empty();
            self.search_query.clear();
            window.clear_search();
            window.leave_search_focus();
            let page = window.state().page;
            if page == Page::Activities
                && search_was_shown
                && self.sync_agent_watch_with_retry(true)
            {
                self.refresh();
            }
            let state = self.settings_state(page);
            if let Some(window) = &mut self.settings {
                window.update(state);
            }
            return false;
        }
        if window.address_has_focus() {
            window.leave_address_focus();
            self.escape_warned_calendar = false;
            return false;
        }
        let page = window.state().page;
        if page.has_address_field() {
            let typed = window.address();
            let saved = calendar_address().unwrap_or_default();
            if typed != saved && !self.escape_warned_calendar {
                self.escape_warned_calendar = true;
                let state = SettingsState {
                    calendar_note: Some(tf(
                        self.language,
                        "The calendar address hasn't been saved. Press Esc again to close.",
                        "Kaydedilmemi\u{15f} takvim adresi var; kapatmak i\u{e7}in tekrar Esc'ye bas\u{131}n",
                    )),
                    ..self.settings_state(page)
                };
                if let Some(window) = &mut self.settings {
                    window.update(state);
                }
                return false;
            }
        }
        self.confirm_action = None;
        self.escape_warned_calendar = false;
        true
    }

    fn override_badges(&self) -> crate::settings_view::OverrideBadges {
        use island_core::settings::{RuntimeContext, Settings, preference_source};
        let text = config_store::text().unwrap_or_default();
        let parsed = Settings::read(&text);
        let ctx = RuntimeContext {
            energy_saver: self.tracker.strict_saver_on(),
            reduced_motion: self.reduced_motion,
            force_wave_still: self.wave_still,
            transparency_disabled: !transparency_allowed(),
        };
        let material_constrained = parsed.material(ctx).constraint.is_some();
        let wave_constrained = parsed
            .wave(ctx)
            .constraint
            .is_some_and(|c| c != island_core::settings::Constraint::WaveDisabled);
        crate::settings_view::OverrideBadges {
            material: preference_source(parsed.appearance.material.is_some(), material_constrained),
            liquid_look: preference_source(parsed.appearance.liquid_look.is_some(), false),
            island_style: preference_source(parsed.appearance.island_style.is_some(), false),
            settings_theme: preference_source(parsed.appearance.settings_theme.is_some(), false),
            indicator_style: preference_source(parsed.indicators.indicator_style.is_some(), false),
            media_layout: preference_source(parsed.music.media_layout.is_some(), false),
            album_artwork_color: preference_source(
                parsed.music.album_artwork_color.is_some(),
                false,
            ),
            sound_wave: preference_source(parsed.music.sound_wave.is_some(), wave_constrained),
            wave_shape: preference_source(parsed.music.wave_shape.is_some(), false),
            wave_pattern: preference_source(parsed.music.wave_pattern.is_some(), false),
            wave_style: preference_source(parsed.music.wave_style.is_some(), false),
            task_layout: preference_source(parsed.activities.task_layout.is_some(), false),
            progress_style: preference_source(parsed.activities.progress_style.is_some(), false),
            claude_sessions: preference_source(parsed.activities.claude_sessions.is_some(), false),
            codex_sessions: preference_source(parsed.activities.codex_sessions.is_some(), false),
            quick_timeout: preference_source(
                parsed.quick_controls.timeout_seconds.is_some(),
                false,
            ),
        }
    }

    fn apply_visual_state(&mut self, state: PreviewRestore) {
        self.material = state.material;
        self.liquid_look = state.liquid_look;
        self.apply_material();
        if self.placement.style != state.style {
            self.set_style(state.style);
        }
        self.preferences = state.preferences;
        self.renderer.set_preferences(state.preferences);
        self.wave_style = state.wave_style;
        let _ = self.renderer.set_wave_style(state.wave_style);
        self.wave_shape = state.wave_shape;
        let _ = self.renderer.set_wave_shape(state.wave_shape);
        self.wave_pattern = state.wave_pattern;
        let _ = self.renderer.set_wave_pattern(state.wave_pattern);
        self.task_layout = state.task_layout;
        self.island.set_task_layout(state.task_layout);
        self.progress_style = state.progress_style;
        self.island.set_progress_style(state.progress_style);
        self.refresh();
    }

    fn restore_settings_preview_visuals(&mut self) -> bool {
        if let Some(saved) = self.preview_restore.take() {
            self.apply_visual_state(saved);
            true
        } else {
            false
        }
    }

    fn clear_settings_preview(&mut self) {
        if self.restore_settings_preview_visuals()
            && let Some(page) = self.settings.as_ref().map(|w| w.state().page)
        {
            let state = self.settings_state(page);
            if let Some(window) = &mut self.settings {
                window.update(state);
            }
        }
    }

    fn on_settings_hover(&mut self, hovered: Option<Action>) {
        let is_previewable = matches!(
            hovered,
            Some(
                Action::Material(_)
                    | Action::LiquidLook(_)
                    | Action::Style(_)
                    | Action::IndicatorStyle(_)
                    | Action::MediaLayout(_)
                    | Action::WaveStyle(_)
                    | Action::WaveShape(_)
                    | Action::WavePattern(_)
                    | Action::Layout(_)
                    | Action::Progress(_)
            )
        );
        if !is_previewable {
            self.clear_settings_preview();
            return;
        }
        let base = *self.preview_restore.get_or_insert(PreviewRestore {
            material: self.material,
            liquid_look: self.liquid_look,
            style: self.placement.style,
            preferences: self.preferences,
            wave_style: self.wave_style,
            wave_shape: self.wave_shape,
            wave_pattern: self.wave_pattern,
            task_layout: self.task_layout,
            progress_style: self.progress_style,
        });
        let mut candidate = base;
        match hovered.unwrap() {
            Action::Material(m) => candidate.material = m,
            Action::LiquidLook(look) => candidate.liquid_look = look,
            Action::Style(s) => candidate.style = s,
            Action::IndicatorStyle(i) => candidate.preferences.indicator_style = i,
            Action::MediaLayout(l) => candidate.preferences.media_layout = l,
            Action::WaveStyle(w) => candidate.wave_style = w,
            Action::WaveShape(w) => candidate.wave_shape = w,
            Action::WavePattern(w) => candidate.wave_pattern = w,
            Action::Layout(l) => candidate.task_layout = l,
            Action::Progress(p) => candidate.progress_style = p,
            _ => return,
        }
        self.apply_visual_state(candidate);
        if let Some(page) = self.settings.as_ref().map(|w| w.state().page) {
            let state = self.settings_state(page);
            if let Some(window) = &mut self.settings {
                window.update(state);
            }
        }
    }

    /// Every change takes effect at once, and the window then shows what is true.
    fn on_settings_action(&mut self, action: Action) {
        self.clear_settings_preview();
        let Some(mut page) = self.settings.as_ref().map(|window| window.state().page) else {
            return;
        };
        let mut calendar_note = None;
        let mut found = None;
        self.escape_warned_calendar = false;
        if self.confirm_action.is_some() && self.confirm_action != Some(action) {
            self.confirm_action = None;
        }
        match action {
            Action::Open(chosen) => {
                page = chosen;
                self.last_settings_page = chosen;
                if !self.search_query.is_empty() {
                    self.search_query.clear();
                    if let Some(window) = &mut self.settings {
                        window.clear_search();
                    }
                }
            }
            Action::SearchJump { section, key } => {
                page = Page::from_section(section);
                found = Some(key);
                self.last_settings_page = page;
                self.search_query.clear();
                if let Some(window) = &mut self.settings {
                    window.clear_search();
                    window.leave_search_focus();
                }
            }
            Action::ClearSearch => {
                self.search_query.clear();
                if let Some(window) = &mut self.settings {
                    window.clear_search();
                    window.leave_search_focus();
                }
            }
            Action::Material(material) => self.choose_material(material),
            Action::LiquidLook(look) => {
                let previous = self.liquid_look;
                self.liquid_look = look;
                settings::persist_or_rollback("liquid_look", look.setting(), || {
                    self.liquid_look = previous;
                    true
                });
                self.refresh();
            }
            Action::SettingsTheme(theme) => {
                let previous = self.settings_theme;
                self.settings_theme = theme;
                settings::persist_or_rollback("settings_theme", theme.setting(), || {
                    self.settings_theme = previous;
                    true
                });
            }
            Action::Language(language) => {
                let previous = self.language;
                self.language = language;
                crate::i18n::set(language);
                settings::persist_or_rollback("language", language.setting(), || {
                    self.language = previous;
                    crate::i18n::set(previous);
                    true
                });
                if let Some(window) = &self.settings {
                    window.sync_language();
                }
                // The dates of the events are already written out.
                self.load_schedule();
            }
            Action::SuppressNativeToast => {
                let previous = self.suppress_native_toast;
                self.suppress_native_toast = !self.suppress_native_toast;
                self.update_native_toast();
                settings::persist_or_rollback(
                    "suppress_native_toast",
                    if self.suppress_native_toast {
                        "on"
                    } else {
                        "off"
                    },
                    || {
                        self.suppress_native_toast = previous;
                        self.update_native_toast();
                        true
                    },
                );
            }
            Action::SuppressNativeOsd => {
                let previous = self.suppress_native_osd;
                self.suppress_native_osd = !self.suppress_native_osd;
                self.update_native_osd();
                settings::persist_or_rollback(
                    "suppress_native_osd",
                    if self.suppress_native_osd {
                        "on"
                    } else {
                        "off"
                    },
                    || {
                        self.suppress_native_osd = previous;
                        self.update_native_osd();
                        true
                    },
                );
            }
            Action::FullscreenLevels => {
                self.fullscreen_levels = !self.fullscreen_levels;
                self.sync_levels();
                settings::persist_or_rollback(
                    "fullscreen_levels",
                    if self.fullscreen_levels { "on" } else { "off" },
                    || {
                        self.fullscreen_levels = !self.fullscreen_levels;
                        self.sync_levels();
                        true
                    },
                );
            }
            Action::IndicatorStyle(style) => {
                let previous = self.preferences;
                self.preferences.indicator_style = style;
                self.renderer.set_preferences(self.preferences);
                settings::persist_or_rollback("indicator_style", style.setting(), || {
                    self.preferences = previous;
                    self.renderer.set_preferences(previous);
                    true
                });
                self.refresh();
            }
            Action::MediaLayout(layout) => {
                let previous = self.preferences;
                self.preferences.media_layout = layout;
                self.renderer.set_preferences(self.preferences);
                settings::persist_or_rollback("media_layout", layout.setting(), || {
                    self.preferences = previous;
                    self.renderer.set_preferences(previous);
                    true
                });
                self.refresh();
            }
            Action::Style(style) => self.choose_style(style),
            Action::Layout(layout) => {
                let previous = self.task_layout;
                self.task_layout = layout;
                self.island.set_task_layout(layout);
                settings::persist_or_rollback("task_layout", layout.setting(), || {
                    self.task_layout = previous;
                    self.island.set_task_layout(previous);
                    true
                });
                self.refresh();
            }
            Action::Progress(style) => {
                let previous = self.progress_style;
                self.progress_style = style;
                self.island.set_progress_style(style);
                settings::persist_or_rollback("progress_style", style.setting(), || {
                    self.progress_style = previous;
                    self.island.set_progress_style(previous);
                    true
                });
                self.refresh();
            }
            Action::MonitorStep { next } => self.choose_monitor(next),
            Action::AlbumArtworkColor => {
                let previous = self.album_artwork_color;
                let next = !previous;
                if settings::persist_or_rollback(
                    "album_artwork_color",
                    if next { "on" } else { "off" },
                    || {
                        self.album_artwork_color = previous;
                        true
                    },
                ) {
                    self.album_artwork_color = next;
                    self.sync_artwork_accent();
                    self.refresh();
                }
            }
            Action::SoundWave => {
                self.sound_wave = !self.sound_wave;
                if self.apply_wave() {
                    settings::persist_or_rollback(
                        "sound_wave",
                        if self.sound_wave { "on" } else { "off" },
                        || {
                            self.sound_wave = !self.sound_wave;
                            if self.apply_wave() {
                                true
                            } else {
                                self.sound_wave = !self.sound_wave;
                                false
                            }
                        },
                    );
                } else {
                    self.sound_wave = !self.sound_wave;
                    let restored = self.apply_wave();
                    settings::report_error(if restored {
                        tf(
                            self.language,
                            "The sound wave setting couldn't be applied. The previous state was restored.",
                            "Ses dalgas\u{131} uygulanamad\u{131}; \u{f6}nceki durum geri y\u{fc}klendi.",
                        )
                    } else {
                        tf(
                            self.language,
                            "The sound wave setting couldn't be applied, and the previous appearance couldn't be restored. Check the setting.",
                            "Ses dalgas\u{131} uygulanamad\u{131} ve \u{f6}nceki g\u{f6}r\u{fc}n\u{fc}m geri y\u{fc}klenemedi. Ayar\u{131} kontrol edin.",
                        )
                    });
                }
            }
            Action::AgentSessions(app) => {
                let key = match app {
                    AgentApp::Claude => "claude_sessions",
                    AgentApp::Codex => "codex_sessions",
                };
                if let Err(failure) = save_agent_switch(
                    watches_agent(stored_agent_sessions(), app),
                    |value| settings::try_remember(key, value),
                    || {
                        if self.sync_agent_watch() {
                            self.refresh();
                        }
                    },
                ) {
                    settings::report_persistence_failure(failure);
                }
            }
            Action::AirPodsEarPause => {
                self.airpods_ear_pause = !self.airpods_ear_pause;
                self.restart_ear();
                settings::persist_or_rollback(
                    "airpods_ear_pause",
                    if self.airpods_ear_pause { "on" } else { "off" },
                    || {
                        self.airpods_ear_pause = !self.airpods_ear_pause;
                        self.restart_ear();
                        true
                    },
                );
            }
            Action::ReducedMotion => {
                self.reduced_motion = !self.reduced_motion;
                render::set_reduced_motion(self.reduced_motion);
                if self.apply_wave() {
                    settings::persist_or_rollback(
                        "reduced_motion",
                        if self.reduced_motion { "on" } else { "off" },
                        || {
                            self.reduced_motion = !self.reduced_motion;
                            render::set_reduced_motion(self.reduced_motion);
                            if self.apply_wave() {
                                true
                            } else {
                                self.reduced_motion = !self.reduced_motion;
                                render::set_reduced_motion(self.reduced_motion);
                                false
                            }
                        },
                    );
                } else {
                    self.reduced_motion = !self.reduced_motion;
                    render::set_reduced_motion(self.reduced_motion);
                    let restored = self.apply_wave();
                    settings::report_error(if restored {
                        tf(
                            self.language,
                            "The motion setting couldn't be applied. The previous state was restored.",
                            "Hareket ayar\u{131} uygulanamad\u{131}; \u{f6}nceki durum geri y\u{fc}klendi.",
                        )
                    } else {
                        tf(
                            self.language,
                            "The motion setting couldn't be applied, and the previous appearance couldn't be restored. Check the setting.",
                            "Hareket ayar\u{131} uygulanamad\u{131} ve \u{f6}nceki g\u{f6}r\u{fc}n\u{fc}m geri y\u{fc}klenemedi. Ayar\u{131} kontrol edin.",
                        )
                    });
                }
            }
            Action::VisibleIdle => {
                let previous = self.visible_idle;
                self.visible_idle = !self.visible_idle;
                self.island.set_visible_idle(self.visible_idle);
                settings::persist_or_rollback(
                    "visible_idle",
                    if self.visible_idle { "on" } else { "off" },
                    || {
                        self.visible_idle = previous;
                        self.island.set_visible_idle(previous);
                        true
                    },
                );
                self.refresh();
            }
            Action::QuickTimeout { next } => {
                let previous = self.quick_timeout;
                self.quick_timeout = stepped_timeout(previous, next);
                settings::persist_or_rollback(
                    "quick_controls_timeout",
                    &self.quick_timeout.to_string(),
                    || {
                        self.quick_timeout = previous;
                        true
                    },
                );
            }
            Action::WaveStyle(style) => match self.renderer.set_wave_style(style) {
                Ok(()) => {
                    let previous = self.wave_style;
                    self.wave_style = style;
                    settings::persist_or_rollback("wave_style", style.setting(), || {
                        if self.renderer.set_wave_style(previous).is_ok() {
                            self.wave_style = previous;
                            true
                        } else {
                            false
                        }
                    });
                }
                Err(error) => {
                    eprintln!("wave style failed: {error}");
                    let restored = self.renderer.set_wave_style(self.wave_style).is_ok();
                    settings::report_error(if restored {
                        tf(
                            self.language,
                            "The wave style couldn't be applied. The previous style was restored.",
                            "Dalga stili uygulanamad\u{131}; \u{f6}nceki stil geri y\u{fc}klendi.",
                        )
                    } else {
                        tf(
                            self.language,
                            "The wave style couldn't be applied, and the previous style couldn't be restored. Check the setting.",
                            "Dalga stili uygulanamad\u{131} ve \u{f6}nceki stil geri y\u{fc}klenemedi. Ayar\u{131} kontrol edin.",
                        )
                    });
                }
            },
            Action::WaveShape(shape) => match self.renderer.set_wave_shape(shape) {
                Ok(()) => {
                    let previous = self.wave_shape;
                    self.wave_shape = shape;
                    settings::persist_or_rollback("wave_shape", shape.setting(), || {
                        if self.renderer.set_wave_shape(previous).is_ok() {
                            self.wave_shape = previous;
                            true
                        } else {
                            false
                        }
                    });
                }
                Err(error) => {
                    eprintln!("wave shape failed: {error}");
                    let restored = self.renderer.set_wave_shape(self.wave_shape).is_ok();
                    settings::report_error(if restored {
                        tf(
                            self.language,
                            "The wave shape couldn't be applied. The previous shape was restored.",
                            "Dalga \u{15f}ekli uygulanamad\u{131}; \u{f6}nceki \u{15f}ekil geri y\u{fc}klendi.",
                        )
                    } else {
                        tf(
                            self.language,
                            "The wave shape couldn't be applied, and the previous shape couldn't be restored. Check the setting.",
                            "Dalga \u{15f}ekli uygulanamad\u{131} ve \u{f6}nceki \u{15f}ekil geri y\u{fc}klenemedi. Ayar\u{131} kontrol edin.",
                        )
                    });
                }
            },
            Action::WavePattern(pattern) => match self.renderer.set_wave_pattern(pattern) {
                Ok(()) => {
                    let previous = self.wave_pattern;
                    self.wave_pattern = pattern;
                    settings::persist_or_rollback("wave_pattern", pattern.setting(), || {
                        if self.renderer.set_wave_pattern(previous).is_ok() {
                            self.wave_pattern = previous;
                            true
                        } else {
                            false
                        }
                    });
                }
                Err(error) => {
                    eprintln!("wave pattern failed: {error}");
                    let restored = self.renderer.set_wave_pattern(self.wave_pattern).is_ok();
                    settings::report_error(if restored {
                        tf(
                            self.language,
                            "The wave pattern couldn't be applied. The previous pattern was restored.",
                            "Dalga deseni uygulanamad\u{131}; \u{f6}nceki desen geri y\u{fc}klendi.",
                        )
                    } else {
                        tf(
                            self.language,
                            "The wave pattern couldn't be applied, and the previous pattern couldn't be restored. Check the setting.",
                            "Dalga deseni uygulanamad\u{131} ve \u{f6}nceki desen geri y\u{fc}klenemedi. Ayar\u{131} kontrol edin.",
                        )
                    });
                }
            },
            Action::Notice(index) => self.toggle_notice(NOTICES[index].0),
            Action::WindowsNotifications => {
                if !self.windows_notifications {
                    let source = match NotificationSource::start(self.island_window) {
                        Ok(source) => source,
                        Err(error) => {
                            eprintln!("notification thread failed: {error}");
                            settings::report_error(tf(
                                self.language,
                                "The notification source couldn't be started. Try again.",
                                "Bildirim kayna\u{11f}\u{131} ba\u{15f}lat\u{131}lamad\u{131}. Yeniden deneyin.",
                            ));
                            return;
                        }
                    };
                    if let Err(error) = source.request_access() {
                        eprintln!("notification access request failed: {error}");
                        settings::report_error(tf(
                            self.language,
                            "Windows notification access could not be requested. Check Windows settings and try again.",
                            "Windows bildirim eri\u{15f}imi istenemedi. Windows ayarlar\u{131}n\u{131} kontrol edip yeniden deneyin.",
                        ));
                    } else {
                        self.notification_source = Some(source);
                        self.windows_notifications = true;
                        self.update_native_toast();
                        settings::persist_or_rollback("windows_notifications", "on", || {
                            self.notification_source = None;
                            self.windows_notifications = false;
                            self.update_native_toast();
                            // A Windows consent request cannot be cancelled here.
                            false
                        });
                    }
                } else {
                    let previous_source = self.notification_source.take();
                    self.windows_notifications = false;
                    self.update_native_toast();
                    if settings::persist_or_rollback("windows_notifications", "off", || {
                        self.notification_source = previous_source;
                        self.windows_notifications = true;
                        self.update_native_toast();
                        true
                    }) {
                        self.notification_queue.clear();
                        self.notification_note = None;
                        clear_external_notification(
                            &mut self.island,
                            &mut self.active_notification,
                        );
                        self.refresh();
                    }
                }
            }
            Action::FocusHidesNotifications => {
                self.focus_hides_notifications = !self.focus_hides_notifications;
                if settings::persist_or_rollback(
                    "focus_hides_notifications",
                    if self.focus_hides_notifications {
                        "on"
                    } else {
                        "off"
                    },
                    || {
                        self.focus_hides_notifications = !self.focus_hides_notifications;
                        true
                    },
                ) {
                    self.sync_focus_notification_setting();
                    self.refresh();
                }
            }
            Action::ClearMutedApps => {
                if self.confirm_action != Some(Action::ClearMutedApps) {
                    self.confirm_action = Some(Action::ClearMutedApps);
                } else {
                    self.confirm_action = None;
                    let previous = self.muted_apps.clone();
                    let previous_queue = self.notification_queue.clone();
                    self.muted_apps.clear();
                    self.notification_queue.set_muted(Vec::new());
                    settings::persist_or_rollback("muted_apps", "", || {
                        self.muted_apps = previous;
                        self.notification_queue = previous_queue;
                        true
                    });
                }
            }
            Action::Preset { index, longer } => {
                let mut presets = self.island.presets();
                let previous = presets;
                presets[index] = stepped_preset(presets[index], longer);
                self.island.set_presets(presets);
                settings::persist_or_rollback(
                    "timer_presets",
                    &presets.map(|minutes| minutes.to_string()).join(", "),
                    || {
                        self.island.set_presets(previous);
                        true
                    },
                );
                self.refresh();
            }
            Action::Mode(mode) => {
                self.choose_start_mode(mode);
            }
            Action::SaveCalendar => calendar_note = self.save_calendar(),
            Action::Autostart => {
                report_autostart_result(settings::locked_update(|text, save| {
                    autostart_transaction(
                        text,
                        save,
                        false,
                        autostart::snapshot,
                        autostart::is_on,
                        autostart::set,
                        autostart::restore,
                    )
                }));
            }
            Action::UpdateCheck => {
                let value = if stored_update_check() { "off" } else { "on" };
                settings::persist_or_rollback("update_check", value, || true);
            }
            Action::CheckForUpdate => self.start_update_check(false),
            Action::InstallUpdate => self.start_update_install(),
            Action::UpdateNotes => {
                if let UpdateStatus::Available(version)
                | UpdateStatus::Downloading(version)
                | UpdateStatus::NotWritable(version) = self.update.status
                {
                    tray::open_release_page(version);
                }
            }
            Action::Demo => self.toggle_demo(),
            Action::Reload => self.reload(),
            Action::EditFile => settings::open_in_editor(),
            Action::ExportBackup => {
                let owner = self
                    .settings
                    .as_ref()
                    .map_or(self.island_window, SettingsWindow::hwnd);
                let default_name = crate::platform::file_dialog::backup_filename();
                let current = config_store::text().unwrap_or_default();
                let json = island_core::backup::export_json(&current);
                queue_file_dialog(PendingFileDialog::Export {
                    owner,
                    default_name,
                    json,
                });
            }
            Action::ImportBackup => {
                let owner = self
                    .settings
                    .as_ref()
                    .map_or(self.island_window, SettingsWindow::hwnd);
                queue_file_dialog(PendingFileDialog::Import { owner });
            }
            Action::ConfirmImport => {
                if let Some((backup, _)) = self.pending_import.take() {
                    if settings::transform_or_report(|text| {
                        island_core::backup::apply_merge(text, &backup)
                    }) {
                        self.reload();
                        self.backup_note = Some(
                            tf(
                                self.language,
                                "Backup imported.",
                                "Yedek i\u{e7}e aktar\u{131}ld\u{131}.",
                            )
                            .to_owned(),
                        );
                    } else {
                        self.backup_note = Some(
                            tf(
                                self.language,
                                "The backup couldn't be applied. Your current settings were kept.",
                                "Yedek uygulanamad\u{131}; mevcut ayarlar korundu.",
                            )
                            .to_owned(),
                        );
                    }
                }
            }
            Action::CancelImport => {
                self.pending_import = None;
                self.backup_note = Some(
                    tf(
                        self.language,
                        "Import canceled.",
                        "\u{130}\u{e7}e aktarma iptal edildi.",
                    )
                    .to_owned(),
                );
            }
            Action::ResetFeature(feature) => {
                if self.confirm_action != Some(action) {
                    self.confirm_action = Some(action);
                } else {
                    self.confirm_action = None;
                    if settings::transform_or_report(|text| {
                        island_core::settings::reset_feature(text, feature)
                    }) {
                        if feature == island_core::settings::Feature::General {
                            // Its default is on, which otherwise waits for the next start.
                            start_with_windows_by_default();
                        }
                        self.reload();
                    }
                }
            }
            Action::ResetAll => {
                if self.confirm_action != Some(action) {
                    self.confirm_action = Some(action);
                } else {
                    self.confirm_action = None;
                    if settings::transform_or_report(island_core::settings::reset_all) {
                        if autostart::is_on() {
                            let _ = autostart::set(false);
                        }
                        self.reload();
                    }
                }
            }
            Action::Quit => {
                self.quit();
                return;
            }
        }
        let activities_shown = page == Page::Activities
            && matches!(
                action,
                Action::Open(_) | Action::SearchJump { .. } | Action::ClearSearch
            );
        if config_store::take_reload_request() {
            self.reload();
        } else if self.sync_agent_watch_with_retry(activities_shown) {
            self.refresh();
        }
        let state = SettingsState {
            calendar_note,
            ..self.settings_state(page)
        };
        if let Some(window) = &mut self.settings {
            window.update(state);
            if let Some(key) = found {
                window.show_setting(key);
            }
        }
    }

    fn quit(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.island_window);
        }
    }

    fn on_update_timer(&mut self) {
        self.set_timer(TIMER_UPDATE_CHECK, UPDATE_CHECK_MS);
        self.on_update();
        self.announce_found_update();
        let general = stored_general();
        if update::auto_check_due(
            automatic_checks_allowed(config_store::text().as_deref()),
            update::source().is_some(),
            update::unix_seconds(),
            general.update_last_check,
            self.update.checked_at,
        ) {
            self.start_update_check(true);
            self.sync_settings_window();
        }
    }

    /// Looks for a newer release on a worker thread, unless one is busy.
    fn start_update_check(&mut self, automatic: bool) {
        if self.update.job.is_some() {
            return;
        }
        let (Some(source), Some(current)) =
            (update::source(), Version::parse(env!("CARGO_PKG_VERSION")))
        else {
            self.update.status = UpdateStatus::Failed;
            return;
        };
        self.update.status = update::status_while_checking(self.update.status, automatic);
        self.update.job = Some(update::start(
            self.island_window,
            automatic,
            None,
            update::Done::Checked(update::CheckResult::Failed),
            move || update::Done::Checked(update::check(&source, current)),
        ));
    }

    /// Downloads the found release and puts it in this exe's place.
    fn start_update_install(&mut self) {
        let UpdateStatus::Available(version) = self.update.status else {
            return;
        };
        if self.update.job.is_some() {
            return;
        }
        let (Some(source), Some(manifest), Ok(exe)) = (
            update::source(),
            self.update.manifest,
            std::env::current_exe(),
        ) else {
            self.update.status = UpdateStatus::Failed;
            return;
        };
        self.update.status = UpdateStatus::Downloading(version);
        let target = exe.clone();
        self.update.job = Some(update::start(
            self.island_window,
            false,
            Some(exe),
            update::Done::Installed(Err(InstallError::Failed)),
            move || update::Done::Installed(update::install(&source, &manifest, &target)),
        ));
    }

    fn on_update(&mut self) {
        let Some(done) = self.update.job.as_ref().and_then(update::Job::take) else {
            return;
        };
        let Some(job) = self.update.job.take() else {
            return;
        };
        match done {
            update::Done::Checked(result) => self.finish_update_check(result, job.automatic),
            update::Done::Installed(outcome) => {
                if let Some(exe) = job.exe
                    && self.finish_update_install(outcome, &exe)
                {
                    // Leaving: the windows are gone, so there is nothing to repaint.
                    return;
                }
            }
        }
        self.sync_settings_window();
    }

    fn finish_update_check(&mut self, result: update::CheckResult, automatic: bool) {
        self.update.status = update::status_after_check(self.update.status, result);
        match result {
            update::CheckResult::Available(manifest) => self.update.manifest = Some(manifest),
            update::CheckResult::UpToDate => self.update.manifest = None,
            update::CheckResult::Failed => {}
        }
        if !automatic {
            return;
        }
        let checked_at = update::unix_seconds();
        self.update.checked_at = Some(checked_at);
        // Unsaved, these are only forgotten at the next start: nothing to report.
        let _ = settings::try_remember("update_last_check", &checked_at.to_string());
        let update::CheckResult::Available(manifest) = result else {
            return;
        };
        self.update.unsaid = Some(manifest.version);
        // The menu goes on offering it after a restart.
        let _ = settings::try_remember("update_notified", &manifest.version.to_string());
        self.announce_found_update();
    }

    fn announce_found_update(&mut self) {
        if !stored_update_check() {
            self.update.unsaid = None;
        }
        let held_back = self.update.unsaid.is_some() && self.holds_back_notices();
        if let Some(version) = self.update.take_notice(held_back) {
            self.announce_update(version);
        }
    }

    fn offered_update(&self) -> Option<Version> {
        update::source()?;
        let general = stored_general();
        update::offered_version(
            Version::parse(env!("CARGO_PKG_VERSION"))?,
            self.update.status,
            general.update_notified,
            general.update_check(),
        )
    }

    /// The menu's new version leads to the update button, which needs a check
    /// in this run first.
    fn show_offered_update(&mut self) {
        if !matches!(
            self.update.status,
            UpdateStatus::Available(_) | UpdateStatus::NotWritable(_)
        ) {
            self.start_update_check(false);
        }
        self.open_settings_on(Page::Updates);
        self.sync_settings_window();
    }

    /// Do not disturb and focus hold these back as they do Windows notifications.
    fn holds_back_notices(&self) -> bool {
        holds_back_notice(
            self.focus_hides_notifications,
            self.focus_state.status(),
            notifications::is_windows_dnd,
        )
    }

    fn announce_update(&mut self, version: Version) {
        let now = self.now();
        let activity = config_notice::update_activity(self.language, version, now);
        let announcement = format!("{}. {}", activity.title, activity.detail);
        self.island.upsert_at(activity, now);
        self.island_uia
            .announce("islora.notice", &announcement, false);
        self.refresh();
    }

    /// The settings closed with the old copy; they come back where they were.
    fn show_updated(&mut self, announce: bool) {
        if announce {
            self.announce_updated();
        }
        self.open_settings_on(Page::Updates);
    }

    fn announce_updated(&mut self) {
        let now = self.now();
        let version = env!("CARGO_PKG_VERSION");
        let activity = config_notice::updated_activity(self.language, version, now);
        let announcement = format!("{}. {}", activity.title, activity.detail);
        self.island.upsert_at(activity, now);
        self.island_uia
            .announce("islora.notice", &announcement, false);
        self.refresh();
    }

    /// Starts the new exe and leaves; if it will not start, the old one goes
    /// back. Whether the app is leaving.
    fn finish_update_install(
        &mut self,
        outcome: std::result::Result<(), InstallError>,
        exe: &Path,
    ) -> bool {
        let UpdateStatus::Downloading(version) = self.update.status else {
            return false;
        };
        match outcome {
            Ok(()) => {
                let args: Vec<String> = std::env::args().skip(1).collect();
                let args = update_install::relaunch_args(&args, std::process::id());
                if update_install::launch(exe, &args) {
                    self.quit();
                    return true;
                }
                update_install::restore(exe);
                self.update.status = UpdateStatus::Failed;
            }
            Err(InstallError::NotWritable) => {
                self.update.status = UpdateStatus::NotWritable(version);
                tray::open_release_page(version);
            }
            Err(InstallError::Failed) => self.update.status = UpdateStatus::Failed,
        }
        false
    }

    fn choose_start_mode(&mut self, mode: StartMode) {
        let Some(result) = change_start_mode(&mut self.island, mode, |value| {
            settings::try_remember("start_mode", value)
        }) else {
            return;
        };
        if let Err(restored) = result {
            settings::report_persistence_failure(restored);
        }
        if config_store::take_reload_request() {
            self.reload();
        }
        self.refresh();
        self.sync_settings_window();
    }

    fn sync_settings_window(&mut self) {
        if let Some(page) = self.settings.as_ref().map(|window| window.state().page) {
            let state = self.settings_state(page);
            if let Some(window) = &mut self.settings {
                window.update(state);
            }
        }
    }

    /// The plain glass takes over from a liquid one that could not go on.
    fn on_liquid_stopped(&mut self, id: usize) {
        match self.renderer.liquid_stopped(id) {
            Ok(true) => self.refresh(),
            Ok(false) => {}
            Err(error) => eprintln!("glass could not take over: {error}"),
        }
    }

    fn choose_material(&mut self, material: Material) {
        if material == self.material {
            return;
        }
        let effective = material.in_effect(transparency_allowed(), self.tracker.strict_saver_on());
        if let Err(error) = self.renderer.set_material(effective) {
            eprintln!("material failed: {error}");
            let old = self
                .material
                .in_effect(transparency_allowed(), self.tracker.strict_saver_on());
            let restored = self.renderer.set_material(old).is_ok();
            settings::report_error(if restored {
                tf(
                    self.language,
                    "The material couldn't be applied. The previous appearance was restored.",
                    "Malzeme uygulanamad\u{131}; \u{f6}nceki g\u{f6}r\u{fc}n\u{fc}m geri y\u{fc}klendi.",
                )
            } else {
                tf(
                    self.language,
                    "The material couldn't be applied, and the previous appearance couldn't be restored. Check the setting.",
                    "Malzeme uygulanamad\u{131} ve \u{f6}nceki g\u{f6}r\u{fc}n\u{fc}m geri y\u{fc}klenemedi. Ayar\u{131} kontrol edin.",
                )
            });
            return;
        }
        let previous = self.material;
        self.material = material;
        if !settings::persist_or_rollback("material", material.setting(), || {
            let effective =
                previous.in_effect(transparency_allowed(), self.tracker.strict_saver_on());
            if self.renderer.set_material(effective).is_ok() {
                self.material = previous;
                true
            } else {
                false
            }
        }) {
            self.refresh();
            return;
        }
        // Otherwise a change made with nothing on screen would not show.
        self.island.peek(self.now());
        self.refresh();
    }

    fn choose_style(&mut self, style: IslandStyle) {
        if style == self.placement.style {
            return;
        }
        let previous = self.placement.style;
        if !self.set_style(style) {
            let restored = self.renderer.set_style(previous).is_ok();
            settings::report_error(if restored {
                tf(
                    self.language,
                    "The island shape couldn't be applied. The previous shape was restored.",
                    "Ada bi\u{e7}imi uygulanamad\u{131}; \u{f6}nceki bi\u{e7}im geri y\u{fc}klendi.",
                )
            } else {
                tf(
                    self.language,
                    "The island shape couldn't be applied, and the previous shape couldn't be restored. Check the setting.",
                    "Ada bi\u{e7}imi uygulanamad\u{131} ve \u{f6}nceki bi\u{e7}im geri y\u{fc}klenemedi. Ayar\u{131} kontrol edin.",
                )
            });
            return;
        }
        if !settings::persist_or_rollback("island_style", style.setting(), || {
            self.set_style(previous)
        }) {
            self.refresh();
            return;
        }
        // Otherwise a change made with nothing on screen would not show.
        self.island.peek(self.now());
        self.refresh();
    }

    /// Both the user's off switch and Energy Saver remove the wave. The stored
    /// choice returns when Energy Saver ends.
    fn apply_wave(&mut self) -> bool {
        let motion = selected_wave_motion(
            self.sound_wave,
            self.tracker.strict_saver_on(),
            self.wave_still || self.reduced_motion,
        );
        if let Err(error) = self.renderer.set_wave_motion(motion) {
            eprintln!("wave failed: {error}");
            return false;
        }
        self.refresh();
        true
    }

    fn toggle_notice(&mut self, name: &str) {
        let previous = self.notices_off.clone();
        self.notices_off = toggled_notice(&self.notices_off, name);
        self.suppress_native_osd = stored_suppress_native_osd();
        self.update_native_osd();
        self.suppress_native_toast = stored_suppress_native_toast();
        self.update_native_toast();
        self.language = stored_language();
        crate::i18n::set(self.language);
        self.sync_load_timer();
        self.island
            .set_track_notices(!self.is_turned_off("track_change"));
        settings::persist_or_rollback("notices_off", &self.notices_off.join(", "), || {
            self.notices_off = previous;
            self.update_native_osd();
            self.sync_load_timer();
            self.island
                .set_track_notices(!self.is_turned_off("track_change"));
            true
        });
        self.on_camera();
    }

    fn sync_load_timer(&mut self) {
        let want_cpu = !self.quiet && !self.is_turned_off("cpu");
        let want_mem = !self.quiet && !self.is_turned_off("memory");
        if want_cpu || want_mem {
            if want_cpu && self.cpu_sample.is_none() {
                self.cpu_sample = read_cpu_times();
            }
            self.set_timer(TIMER_LOAD, LOAD_SAMPLE_MS);
        } else {
            self.cancel_timer(TIMER_LOAD);
            self.cpu_sample = None;
        }
    }

    fn sample_system_load(&mut self) {
        let cpu = if !self.is_turned_off("cpu") {
            let current = read_cpu_times();
            let usage = match (self.cpu_sample, current) {
                (Some((pi, pk, pu)), Some((i, k, u))) => cpu_percent(pi, pk, pu, i, k, u),
                _ => None,
            };
            self.cpu_sample = current;
            usage
        } else {
            self.cpu_sample = None;
            None
        };
        let memory = if !self.is_turned_off("memory") {
            read_memory_percent()
        } else {
            None
        };
        for indicator in self.load_tracker.update(cpu, memory) {
            self.show_indicator(indicator);
        }
    }

    fn update_native_osd(&mut self) {
        let want = !self.quiet
            && self.suppress_native_osd
            && !self.is_turned_off("volume")
            && !self.is_turned_off("brightness");
        if want {
            if self.native_osd.is_none() {
                self.native_osd = optional(
                    "Windows level flyout",
                    native_osd::NativeOsd::start_guarded(),
                );
            }
        } else {
            self.native_osd = None;
        }
    }

    /// Decides who shows a level: the island, or Windows where the island is away.
    fn sync_levels(&mut self) {
        let over_fullscreen = self.fullscreen_levels && !fullscreen::exclusive_now();
        self.island.set_fullscreen_levels(over_fullscreen);
        native_osd::set_paused(!self.island.can_show_levels());
    }

    /// One line under the switch that hides the Windows flyout.
    fn native_osd_status_text(&self) -> String {
        let lang = self.language;
        if native_osd::is_self_disabled() {
            return crate::i18n::tf(
                lang,
                "It turned itself off because hiding did not work.",
                "Gizleme çalışmadığı için kendiliğinden kapandı.",
            )
            .to_owned();
        }
        match native_osd::check_support() {
            native_osd::OsdSupport::Supported(_) => crate::i18n::tf(
                lang,
                "The Windows flyout comes back when Islora closes.",
                "Islora kapanınca Windows'un kutusu geri gelir.",
            )
            .to_owned(),
            native_osd::OsdSupport::UnsupportedBuild(build) => format!(
                "{} (build {build})",
                crate::i18n::tf(
                    lang,
                    "Does not work on this version of Windows",
                    "Bu Windows sürümünde çalışmaz"
                )
            ),
            native_osd::OsdSupport::UnknownBuild => crate::i18n::tf(
                lang,
                "Does not work: the version of Windows is unknown.",
                "Çalışmıyor: Windows sürümü okunamadı.",
            )
            .to_owned(),
        }
    }

    fn update_native_toast(&mut self) {
        // A self-closed hook can safely stay in native_toast until the next health or setting change.
        let source = self
            .notification_source
            .as_ref()
            .filter(|_| !self.quiet && self.windows_notifications && self.suppress_native_toast)
            .and_then(|source| Some((source, source.reader_health().fresh_generation()?)));
        let Some((source, generation)) = source else {
            self.native_toast = None;
            return;
        };
        if self
            .native_toast
            .as_ref()
            .is_some_and(|hook| hook.reader_generation() != generation)
        {
            self.native_toast = None;
        }
        if self.native_toast.is_none() {
            self.native_toast = optional(
                "Windows toast banner suppression",
                native_toast::NativeToast::start_guarded(
                    Arc::clone(source.reader_health()),
                    generation,
                    source.refresh_trigger(),
                ),
            );
        }
    }

    fn save_calendar(&mut self) -> Option<&'static str> {
        let address = self.settings.as_ref()?.address();
        if !is_calendar_address(&address) {
            return Some(tf(
                self.language,
                "Enter a calendar address that starts with https://",
                "Bu bir takvim adresi de\u{11f}il, https:// ile ba\u{15f}lamal\u{131}",
            ));
        }
        if let Err(error) = settings::try_remember("calendar_ics_url", &address) {
            eprintln!("calendar settings could not be saved: {error}");
            return Some(calendar_save_note(self.language, &error));
        }
        self.calendar.set_address(Some(address.clone()));
        Some(if address.is_empty() {
            tf(
                self.language,
                "Calendar address removed",
                "Takvim adresi kald\u{131}r\u{131}ld\u{131}",
            )
        } else {
            tf(
                self.language,
                "Saved. Refreshing the calendar",
                "Kaydedildi, takvim yenileniyor",
            )
        })
    }

    fn set_style(&mut self, style: IslandStyle) -> bool {
        if style == self.placement.style {
            return true;
        }
        if let Err(error) = self.renderer.set_style(style) {
            eprintln!("style failed: {error}");
            return false;
        }
        self.placement.style = style;
        self.reappear();
        true
    }

    fn monitor_label(&self) -> String {
        let monitors = window::monitors();
        if let Some(selected) = &self.selected_monitor
            && !monitors.iter().any(|monitor| &monitor.device == selected)
        {
            return tf(
                self.language,
                "Selected display disconnected \u{b7} Using the primary display",
                "Se\u{e7}ilen ekran ba\u{11f}l\u{131} de\u{11f}il \u{b7} Birincil kullan\u{131}l\u{131}yor",
            )
            .into();
        }
        let Some(monitor) = window::selected_monitor(&monitors, self.selected_monitor.as_deref())
        else {
            return tf(self.language, "No display found", "Ekran bulunamad\u{131}").into();
        };
        let name = monitor
            .device
            .rsplit('\\')
            .next()
            .unwrap_or(&monitor.device);
        format!(
            "{} · {} × {}{}",
            name,
            monitor.rect.right - monitor.rect.left,
            monitor.rect.bottom - monitor.rect.top,
            if monitor.primary {
                tf(self.language, " \u{b7} Primary", " \u{b7} Birincil")
            } else {
                ""
            }
        )
    }

    fn choose_monitor(&mut self, next: bool) {
        let monitors = window::monitors();
        let Some(monitor) = window::step_monitor(&monitors, self.selected_monitor.as_deref(), next)
        else {
            return;
        };
        let previous = self.selected_monitor.clone();
        self.selected_monitor = Some(monitor.device.clone());
        if !self.on_display_changed() {
            self.selected_monitor = previous;
            let restored = self.on_display_changed();
            settings::report_error(if restored {
                tf(
                    self.language,
                    "The display couldn't be changed. The previous display was restored.",
                    "Ekran de\u{11f}i\u{15f}tirilemedi; \u{f6}nceki ekran geri y\u{fc}klendi.",
                )
            } else {
                tf(
                    self.language,
                    "The display couldn't be changed, and the previous placement couldn't be restored. Check your displays.",
                    "Ekran de\u{11f}i\u{15f}tirilemedi ve \u{f6}nceki yerle\u{15f}im geri y\u{fc}klenemedi. Ekranlar\u{131} kontrol edin.",
                )
            });
            return;
        }
        settings::persist_or_rollback("monitor", &monitor.device, || {
            self.selected_monitor = previous;
            self.on_display_changed()
        });
        self.island.peek(self.now());
        self.refresh();
    }

    /// Brings the pill back from nothing, after a change to how it is placed.
    fn reappear(&mut self) {
        self.clear_pointer_hover();
        self.shown = Presentation::Hidden;
        self.window_visible = false;
        self.island_target_bottom = 0;
        self.island_transition_bottom = None;
        window::hide(self.island_window);
        self.refresh();
    }

    /// Converts client pixels to DIPs relative to the expanded pill, which a
    /// bubble beside it pushes left.
    fn to_expanded_pill(&self, x: i32, y: i32) -> (f32, f32) {
        let scale = self.placement.scale;
        let left = self
            .renderer
            .pill_left(self.renderer.pill_for(Presentation::Expanded));
        (
            (x as f32 - left) / scale,
            y as f32 / scale - self.placement.style.margin(),
        )
    }

    /// Side by side, the right end of the music pill holds the task, and the
    /// strip along the bottom of the open code holds the music.
    fn on_companion(&self, x: i32, y: i32, pill: Pill) -> bool {
        if self.companion.is_none() {
            return false;
        }
        let scale = self.placement.scale;
        let from_left = (x as f32 - self.renderer.pill_left(pill)) / scale;
        let from_top = y as f32 / scale - self.placement.style.margin();
        let width = pill.width / scale;
        match self.shown {
            Presentation::Compact => (width - TASK_RESERVED..=width).contains(&from_left),
            Presentation::Expanded => {
                from_top >= Pill::EXPANDED.height && (0.0..=width).contains(&from_left)
            }
            _ => false,
        }
    }

    /// Jumps on release only, so a drag sends the player a single command.
    fn on_button_up(&mut self, x: i32) {
        self.release_drop_press();
        if let Some((index, ..)) = self.pressed_file.take() {
            let _ = unsafe { ReleaseCapture() };
            if let Some(item) = self.island.shelf().items().get(index) {
                shell::open(&item.path);
            }
            return;
        }
        if self.quick_scrub.take().is_some() {
            // SAFETY: Balances the `SetCapture` taken when slider drag started.
            let _ = unsafe { ReleaseCapture() };
            self.settle_hover();
            return;
        }
        if self.scrub.take().is_none() {
            return;
        }
        let _ = unsafe { ReleaseCapture() };
        if let Some(duration) = self.seekable_ms {
            let (pill_x, _) = self.to_expanded_pill(x, 0);
            let position = (duration as f32 * progress_fraction(pill_x)) as u64;
            self.media.seek(position);
            self.island.seek_media(position, self.now());
        }
        self.settle_hover();
        self.refresh();
    }

    /// The pointer may have left during the drag without the island hearing.
    fn settle_hover(&mut self) {
        if self.island.is_suppressed() || !self.window_visible || self.shown == Presentation::Hidden
        {
            self.clear_pointer_hover();
            return;
        }
        let mut cursor = POINT::default();
        let inside = unsafe {
            GetCursorPos(&mut cursor).is_ok() && WindowFromPoint(cursor) == self.island_window
        };
        if inside {
            self.pointer_inside = false;
            self.track_pointer();
        } else {
            self.pointer_inside = false;
            self.island.set_hovered(false, self.now());
        }
    }

    fn on_capture_lost(&mut self) {
        self.release_drop_press();
        self.pressed_file = None;
        if self.quick_scrub.take().is_some() {
            self.settle_hover();
            self.refresh();
        }
        if self.scrub.take().is_some() {
            self.settle_hover();
            self.refresh();
        }
    }

    fn on_media(&mut self) {
        // The ear control sees every report, in order, while the screen only
        // needs where it ended up.
        let mut latest = None;
        // What the control wants done is done once every report is in: a
        // resume on a stop that a later report shows was followed by a play
        // would start music that the user paused again.
        let mut action = None;
        for event in self.media.events() {
            // What the control wants, and whether someone else took over: the
            // player plays, or another track or player came.
            let (wanted, taken_over, session) = match event {
                MediaEvent::Snapshot {
                    session,
                    snapshot,
                    playing,
                } => {
                    let (wanted, changed) = self.feed_ear_media(session, &snapshot, playing);
                    latest = Some((session, snapshot));
                    (wanted, changed || playing == Some(true), session)
                }
                // The pause did not work, so the stop that a resume was
                // waiting for was not the ear control's doing.
                MediaEvent::PauseRefused(session) => {
                    if self.ear_active() {
                        self.ear.pause_refused(session);
                    }
                    let refused =
                        matches!(action, Some(EarAction::Resume(paused)) if paused == session);
                    (None, refused, None)
                }
                // A step that may be over by the next snapshot, which the
                // control must still see, as a stop followed by a play is the
                // user taking over.
                MediaEvent::State { session, playing } => {
                    self.ear_playing = playing;
                    self.ear_session = Some(session);
                    let wanted = self
                        .ear_active()
                        .then(|| self.ear.media(playing, Some(session), self.now()))
                        .flatten();
                    (wanted, playing, Some(session))
                }
            };
            let other_session = match (action, session) {
                (Some(EarAction::Resume(paused) | EarAction::Pause(paused)), Some(session)) => {
                    paused != session
                }
                _ => false,
            };
            if taken_over || other_session {
                action = None;
            }
            if wanted.is_some() {
                action = wanted;
            }
        }
        self.run_ear_action(action);
        let Some((session, update)) = latest else {
            return;
        };
        // The demo shows a made-up track, which real updates would wipe out.
        if self.demo_step.is_some() {
            return;
        }
        self.media_session = session;
        self.media_snapshot = update.clone();
        self.sync_artwork_accent();
        match update {
            Some(snapshot) => self.island.upsert_media(snapshot, self.now()),
            None => self.island.remove_media(self.now()),
        }
        self.refresh();
    }

    /// Pausing for earbuds is on, and real events are not held back.
    fn ear_active(&self) -> bool {
        self.airpods_ear_pause && !self.quiet
    }

    /// Starts the ear control over, as when it is turned on again, and tells
    /// the sources whether it wants their reports.
    fn restart_ear(&mut self) {
        self.ear = EarControl::new();
        self.sync_ear_output();
        self.ear
            .media(self.ear_playing, self.ear_session, self.now());
        self.ear_switch.store(self.ear_active(), Ordering::Relaxed);
    }

    /// Whether the sound goes to the AirPods: the default output and the
    /// AirPods are one device. If either is not known, it does not.
    fn sync_ear_output(&mut self) {
        let airpods = output_is_airpods(&self.airpods_containers, self.output_container);
        self.ear.output(airpods);
    }

    fn run_ear_action(&self, action: Option<EarAction>) {
        match action {
            Some(EarAction::Pause(session)) => self.media.pause(session),
            Some(EarAction::Resume(session)) => self.media.play(session),
            None => {}
        }
    }

    /// Tells the ear control what the followed player does. Another session,
    /// or another track in the same one, is someone else being in charge of
    /// the music.
    ///
    /// `playing` is `None` when it is not known, which the control is not
    /// told: taken as a stop, it could look like a pause that happened.
    ///
    /// Returns what the control wants done, which the caller runs, and
    /// whether another track came.
    fn feed_ear_media(
        &mut self,
        session: Option<u64>,
        update: &Option<MediaSnapshot>,
        playing: Option<bool>,
    ) -> (Option<EarAction>, bool) {
        let title = update.as_ref().map(|snapshot| snapshot.title.clone());
        // Only one title replacing another counts: no title at all is the
        // player stopped, which the control sees as it is.
        let changed = match (&self.ear_title, &title) {
            (Some(before), Some(now)) => before != now,
            _ => false,
        };
        if title.is_some() {
            self.ear_title = title;
        }
        // Not knowing keeps what was known of the same session, but nothing
        // of another: its being paused must not be taken for a pause of this.
        match playing {
            Some(playing) => self.ear_playing = playing,
            None if self.ear_session != session => self.ear_playing = false,
            None => {}
        }
        self.ear_session = session;
        if !self.ear_active() {
            return (None, changed);
        }
        if changed {
            self.ear.user_acted();
        }
        let wanted = playing.and_then(|playing| self.ear.media(playing, session, self.now()));
        (wanted, changed)
    }

    /// AirPods told something about their earbuds or the output. No notice
    /// comes of it.
    fn on_ear(&mut self) {
        while let Ok(event) = self.ear_events.try_recv() {
            match event {
                EarEvent::Containers(containers) => {
                    self.airpods_containers = containers;
                    self.sync_ear_output();
                }
                EarEvent::Gone => {
                    self.airpods_containers.clear();
                    self.ear.disconnected();
                    self.sync_ear_output();
                }
                EarEvent::Worn(count) => {
                    if self.ear_active() {
                        let action = self.ear.worn(Some(count), self.now());
                        self.run_ear_action(action);
                    }
                }
            }
        }
    }

    /// Returns files to drag out of the island, once a press on the shelf
    /// has moved far enough to be a drag.
    fn on_pointer_moved(&mut self, x: i32, y: i32) -> Option<Vec<String>> {
        let now = self.now();
        if let Some(controls) = self.island.quick_controls_mut() {
            controls.touch(now);
            self.refresh();
        }
        if let Some((index, start_x, start_y)) = self.pressed_file {
            let (reach_x, reach_y) =
                unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
            if (x - start_x).abs() > reach_x || (y - start_y).abs() > reach_y {
                self.pressed_file = None;
                let _ = unsafe { ReleaseCapture() };
                let path = self.island.shelf().items().get(index)?.path.clone();
                self.dragging_out = true;
                return Some(vec![path]);
            }
            return None;
        }
        if let Some(page) = self.quick_scrub {
            let (pill_x, _) = self.to_expanded_pill(x, 0);
            let bounds = quick_controls::SLIDER_BOUNDS;
            let percent =
                (((pill_x - bounds.x) / bounds.width).clamp(0.0, 1.0) * 100.0).round() as u8;
            let now = self.now();
            if let Some(controls) = self.island.quick_controls_mut() {
                controls.touch(now);
            }
            match page {
                QuickPage::Volume => {
                    if self.island.quick_volume().map(|(v, _)| v) != Some(percent)
                        && let Some(Ok(Some(level))) = self
                            .audio
                            .as_ref()
                            .map(|audio| audio.set_output_level(percent))
                    {
                        self.island.set_quick_volume(Some(level));
                        self.refresh();
                    }
                }
                QuickPage::Brightness if self.quick_brightness.set_scrub(percent) => {
                    self.island.set_quick_brightness(Some(percent));
                    self.refresh();
                }
                _ => {}
            }
            return None;
        }
        if self.scrub.is_some() {
            let (pill_x, _) = self.to_expanded_pill(x, 0);
            self.scrub = Some(progress_fraction(pill_x));
            self.refresh();
            return None;
        }
        self.track_pointer();
        None
    }

    /// Files dragged out may have been moved, which the shelf then forgets.
    fn after_drag_out(&mut self) {
        self.dragging_out = false;
        self.island
            .forget_missing(|path| std::path::Path::new(path).exists());
        self.settle_hover();
        self.refresh();
    }

    fn on_drag_enter(&mut self, files: Vec<DroppedFile>, point: POINT) -> bool {
        if self.dragging_out || self.island.is_suppressed() {
            return false;
        }
        self.cancel_timer(TIMER_DRAG_LEAVE);
        if self.drop_view.is_none() || self.dragged != files {
            self.drop_view = Some(DropView::for_files(&files, self.language));
            self.dragged = files;
            if let Some(view) = &self.drop_view {
                self.island.drag_over(view.clone());
            }
            self.refresh();
        }
        self.on_drag_over(point)
    }

    /// Lights the zone under the pointer, and says whether it takes the files.
    fn on_drag_over(&mut self, point: POINT) -> bool {
        let zone = self.zone_at(point);
        let Some(view) = &mut self.drop_view else {
            return false;
        };
        if view.hovered != zone {
            view.hovered = zone;
            self.island.drag_over(view.clone());
            self.refresh();
        }
        zone.is_some()
    }

    fn zone_at(&self, point: POINT) -> Option<Zone> {
        let view = self.drop_view.as_ref()?;
        let mut client = point;
        let _ = unsafe { ScreenToClient(self.island_window, &mut client) };
        let (x, y) = self.to_expanded_pill(client.x, client.y);
        view.accepting(x, y)
    }

    fn on_drag_leave(&mut self) {
        if self.drop_view.is_some() {
            self.set_timer(TIMER_DRAG_LEAVE, DRAG_LEAVE_MS);
        }
    }

    fn end_drag(&mut self) {
        self.drop_view = None;
        self.dragged.clear();
        self.island.drag_ended();
        self.refresh();
    }

    fn on_drop(&mut self, point: POINT) -> bool {
        self.cancel_timer(TIMER_DRAG_LEAVE);
        let zone = self.zone_at(point);
        let files = std::mem::take(&mut self.dragged);
        self.drop_view = None;
        self.island.drag_ended();
        let now = self.now();
        match zone {
            Some(Zone::Shelf) => {
                let paths: Vec<String> = files.iter().map(|file| file.path.clone()).collect();
                let added = self.island.drop_on_shelf(&paths, now);
                let size = (THUMBNAIL_DIPS * self.placement.scale).ceil() as i32;
                self.imaging.thumbnails(added, size);
            }
            Some(Zone::Phone) => self.send_to_phone(files),
            Some(Zone::Convert) => {
                let pictures: Vec<DroppedFile> =
                    files.into_iter().filter(DroppedFile::is_image).collect();
                self.to_convert = pictures.iter().map(|file| file.path.clone()).collect();
                self.island
                    .open_convert(summary(&pictures, self.language), now);
            }
            None => {}
        }
        self.refresh();
        zone.is_some()
    }

    fn send_to_phone(&mut self, files: Vec<DroppedFile>) {
        if files.is_empty() {
            return;
        }
        if self.phone_receive.is_some() {
            self.phone_send_failed(tf(
                self.language,
                "Stop receiving before sending files.",
                "Dosya göndermeden önce alma oturumunu durdur.",
            ));
            return;
        }
        let Some(placeholder) = QrMatrix::encode("Islora") else {
            return;
        };
        // One send at a time, including any folder still being read.
        self.clear_phone_transfer();
        let preparing = files.iter().any(|file| file.is_folder);
        if preparing {
            self.begin_transfer(&files, placeholder, "Islora".into(), true);
            self.listing = Some((Listing::start(self.island_window, files), false));
        } else {
            match plain_phone_items(&files) {
                Ok(items) => {
                    self.begin_transfer(&files, placeholder, "Islora".into(), false);
                    self.shared_items = Some(Arc::new(items));
                    self.start_initial_sharing(false);
                }
                Err(error) => {
                    self.island.cancel_transfer();
                    self.phone_send_failed(listing_error(self.language, &error));
                }
            }
        }
    }

    fn can_start_phone_receive(&mut self) -> bool {
        if self.island.transfer_stage().is_none() {
            return true;
        }
        self.receive_notice(tf(
            self.language,
            "Stop the current phone session first.",
            "Önce açık telefon oturumunu durdur.",
        ));
        self.refresh();
        false
    }

    fn start_phone_receive(&mut self, folder: PathBuf) {
        if !self.can_start_phone_receive() {
            return;
        }
        let Some(network) = sharing::local_network().filter(|network| network.wifi) else {
            self.receive_notice(tf(
                self.language,
                "Connect your computer and phone to the same Wi-Fi.",
                "Bilgisayarını ve telefonunu aynı Wi-Fi ağına bağla.",
            ));
            self.refresh();
            return;
        };
        let Ok(destination_dir) = crate::platform::config_fs::ConfigDir::open(&folder) else {
            self.receive_notice(tf(
                self.language,
                "This folder could not be opened. Choose another folder.",
                "Bu klasör açılamadı. Başka bir klasör seç.",
            ));
            self.refresh();
            return;
        };
        let now = self.now();
        let session = Receiving::start(network.address, self.language, destination_dir)
            .ok()
            .and_then(|server| Some((QrMatrix::encode(&server.url)?, server)));
        let Some((code, server)) = session else {
            self.receive_notice(connection_failed(self.language));
            self.refresh();
            return;
        };
        let receiving = PhoneReceive {
            snapshot: server.snapshot(),
            server,
            network,
            folder,
        };
        let destination = receiving
            .folder
            .file_name()
            .unwrap_or(receiving.folder.as_os_str())
            .to_string_lossy()
            .into_owned();
        self.island.start_transfer(Transfer {
            lang: self.language,
            receive: Some(receiving.snapshot.status),
            name: receive::title(self.language).into(),
            summary: destination,
            total: 0,
            count: 0,
            finished: 0,
            code: Arc::new(code),
            network: sharing::describe(&receiving.network),
            warning: None,
            stage: Stage::Waiting {
                until: now + receive::CODE_WAIT_MS,
            },
            direct: None,
            offline: false,
            nudge_at: Some(now + NUDGE_MS),
        });
        self.firewall_ticket = self.firewall_ticket.wrapping_add(1);
        self.firewall_watch = Some((receiving.network.profile, Reach::Open));
        self.phone_receive = Some(receiving);
        self.look_at_firewall_again();
        self.set_timer(TIMER_PHONE_RECEIVE, 250);
        self.refresh();
    }

    fn update_phone_receive(&mut self) {
        let Some(receiving) = &mut self.phone_receive else {
            return;
        };
        let snapshot = receiving.server.snapshot();
        let remaining = snapshot.deadline.map_or(std::time::Duration::MAX, |end| {
            end.saturating_duration_since(std::time::Instant::now())
        });
        if remaining.is_zero() {
            if snapshot.finished {
                self.phone_receive_finished(snapshot.count);
            } else {
                self.phone_code_timed_out();
            }
            self.refresh();
        } else if snapshot != receiving.snapshot {
            let status_changed = snapshot.status != receiving.snapshot.status;
            receiving.snapshot = snapshot;
            self.island.receive_status(
                snapshot.status,
                self.now()
                    .saturating_add(u64::try_from(remaining.as_millis()).unwrap_or(u64::MAX)),
                snapshot.count,
            );
            if status_changed {
                self.phone_got_through();
            }
            self.refresh();
        }
    }

    /// The phone has sent all it wanted, so nothing stays open.
    fn phone_receive_finished(&mut self, count: usize) {
        self.island.cancel_transfer();
        self.clear_phone_transfer();
        if let Some(received) = receive::received(self.language, count) {
            self.raise_notice(receive::title(self.language), &received, Icon::Check);
        }
    }

    fn receive_notice(&mut self, reason: &str) {
        self.raise_notice(receive::title(self.language), reason, Icon::Warning);
    }

    fn clear_phone_transfer(&mut self) {
        if self.phone_receive.take().is_some() {
            self.cancel_timer(TIMER_PHONE_RECEIVE);
        }
        self.listing = None;
        self.sharing = None;
        self.direct = None;
        self.waiting_for_wifi = false;
        self.shared_items = None;
        self.shared_kept = None;
        self.phone_network_moved = false;
        self.firewall_watch = None;
    }

    fn on_listed(&mut self) {
        let Some(result) = self
            .listing
            .as_ref()
            .and_then(|(listing, _)| listing.result())
        else {
            return;
        };
        let direct = self.listing.take().is_some_and(|(_, direct)| direct);
        let items = match result {
            Ok(items) => items,
            Err(error) => {
                self.island.cancel_transfer();
                self.phone_send_failed(listing_error(self.language, &error));
                self.refresh();
                return;
            }
        };
        let total = items.iter().map(Item::size).fold(0, u64::saturating_add);
        let count = items.len();
        let name = match items.as_slice() {
            [only] => only.name().to_owned(),
            _ => format!("{count} {}", tf(self.language, "items", "\u{f6}\u{11f}e")),
        };
        let summary = format!("{name} \u{b7} {}", format_size(total, self.language));
        self.shared_items = Some(Arc::new(items));
        self.island
            .transfer_listed(self.now(), name, summary, total, count);
        self.start_initial_sharing(direct);
        self.refresh();
    }

    fn start_initial_sharing(&mut self, direct: bool) {
        // Tests reach the server from this computer without a firewall rule.
        let network = if std::env::args().any(|a| a == "--share-loopback") {
            Some(sharing::loopback())
        } else {
            sharing::local_network()
        };
        let Some(network) = network else {
            self.start_direct();
            return;
        };
        if !self.serve_computer_network(&network) {
            self.island.cancel_transfer();
            self.phone_send_failed(connection_failed(self.language));
        } else if direct {
            self.start_direct();
        }
    }

    fn kept_phone_send(&self) -> Option<Kept> {
        self.sharing
            .as_ref()
            .map(Sharing::keep)
            .or_else(|| self.shared_kept.clone())
    }

    fn phone_server(&self, address: Ipv4Addr, label: &str) -> Option<(Sharing, QrMatrix)> {
        let items = self.shared_items.as_ref()?.clone();
        let server =
            Sharing::start(self.island_window, items, address, self.kept_phone_send()).ok()?;
        let code = QrMatrix::encode(&server.url)?;
        if address.is_loopback() || prints_address() {
            eprintln!("{label} listening on {}", server.endpoint());
        }
        Some((server, code))
    }

    fn install_phone_server(&mut self, server: Sharing, profile: Option<u32>) {
        self.sharing = Some(server);
        self.shared_kept = None;
        self.waiting_for_wifi = false;
        self.island.transfer_warning(None);
        self.island.transfer_offline(false);
        self.firewall_ticket = self.firewall_ticket.wrapping_add(1);
        self.firewall_watch = profile.map(|profile| (profile, Reach::Open));
        if let Some(profile) = profile {
            firewall::check(self.island_window, profile, self.firewall_ticket);
        }
    }

    fn serve_computer_network(&mut self, network: &LocalNetwork) -> bool {
        let Some((server, code)) = self.phone_server(network.address, "sharing") else {
            return false;
        };
        if !self.pause_replaced_phone_server(&server) {
            return true;
        }
        self.island
            .transfer_new_code(self.now(), code, sharing::describe(network));
        let profile = (!network.address.is_loopback()).then_some(network.profile);
        self.install_phone_server(server, profile);
        true
    }

    fn on_firewall(&mut self, wparam: WPARAM, lparam: LPARAM) {
        let (reach, ticket) = firewall::answer(wparam, lparam);
        if ticket != self.firewall_ticket
            || (self.sharing.is_none() && self.phone_receive.is_none())
        {
            return;
        }
        let Some((_, known)) = &mut self.firewall_watch else {
            return;
        };
        let changed = std::mem::replace(known, reach) != reach;
        if reach != Reach::Open {
            self.set_timer(TIMER_FIREWALL_AGAIN, FIREWALL_AGAIN_MS);
        }
        if changed {
            if prints_address() {
                eprintln!("firewall {reach:?}");
            }
            self.warn_of_firewall();
            self.refresh();
        }
    }

    fn warn_of_firewall(&mut self) {
        let warning = self
            .firewall_watch
            .and_then(|(_, reach)| reach.warning(crate::i18n::current()));
        self.island.transfer_warning(warning.map(str::to_owned));
    }

    /// The user may have allowed the app since, so the warning can go.
    fn look_at_firewall_again(&mut self) {
        if (self.sharing.is_some() || self.phone_receive.is_some())
            && let Some((profile, _)) = self.firewall_watch
        {
            firewall::check(self.island_window, profile, self.firewall_ticket);
        }
    }

    /// A phone that opened the page got through, whatever the rules say.
    fn phone_got_through(&mut self) {
        self.island.transfer_visited();
        self.firewall_watch = None;
        self.island.transfer_warning(None);
    }

    fn on_network_changed(&mut self) {
        if let Some(receiving) = &self.phone_receive {
            if sharing::local_network().as_ref() != Some(&receiving.network) {
                self.island.cancel_transfer();
                self.clear_phone_transfer();
                self.receive_notice(tf(
                    self.language,
                    "Wi-Fi changed. Start a new receive session.",
                    "Wi-Fi değişti. Yeni bir alma oturumu başlat.",
                ));
                self.refresh();
            }
            return;
        }
        self.phone_network_moved = true;
        if self.update_phone_network() {
            self.refresh();
        }
    }

    fn update_phone_network(&mut self) -> bool {
        if !matches!(self.island.transfer_stage(), Some(Stage::Waiting { .. }))
            || self.island.transfer_is_direct()
        {
            return false;
        }
        let current = match self.sharing.as_ref().map(|server| server.endpoint().ip()) {
            Some(IpAddr::V4(address)) if !address.is_loopback() => Some(address),
            None if self.waiting_for_wifi => None,
            _ => return false,
        };
        self.phone_network_moved = false;
        let network = sharing::local_network();
        let change = network_change(current, network.as_ref().map(|network| network.address));
        if change == NetworkChange::None {
            return false;
        }
        if let Some(server) = &self.sharing {
            if !server.retire() {
                self.phone_network_moved = true;
                return false;
            }
            // A request may have finished while the network was being checked.
            self.read_sharing_events();
            if !matches!(self.island.transfer_stage(), Some(Stage::Waiting { .. })) {
                return true;
            }
        }
        match (change, network) {
            (NetworkChange::NewCode, Some(network)) => {
                if !self.serve_computer_network(&network) {
                    self.phone_send_offline();
                    self.phone_send_failed(connection_failed(self.language));
                }
                true
            }
            (NetworkChange::Offline, _) => {
                self.phone_send_offline();
                true
            }
            _ => false,
        }
    }

    fn phone_send_offline(&mut self) {
        if let Some(server) = self.sharing.take() {
            let kept = server.keep();
            self.island
                .transfer_paused(self.now(), kept.finished_count());
            self.shared_kept = Some(kept);
        }
        self.island.transfer_offline(true);
        self.firewall_watch = None;
        self.waiting_for_wifi = true;
    }

    fn phone_send_failed(&mut self, reason: &str) {
        self.raise_notice(
            tf(
                self.language,
                "Couldn't send to phone",
                "Telefona g\u{f6}nderilemedi",
            ),
            reason,
            Icon::Warning,
        );
    }

    fn phone_code_timed_out(&mut self) {
        if self.phone_receive.is_some() {
            self.island.cancel_transfer();
            self.clear_phone_transfer();
            self.receive_notice(tf(
                self.language,
                "The receive session expired.",
                "Alma oturumunun süresi doldu.",
            ));
            return;
        }
        let (sent, count) = self
            .kept_phone_send()
            .map_or((0, 0), |kept| (kept.finished_count(), kept.count()));
        let detail = transfer_timeout_detail(self.language, sent, count);
        self.island.cancel_transfer();
        self.clear_phone_transfer();
        self.raise_notice(
            tf(
                self.language,
                "The code timed out",
                "Kodun s\u{fc}resi doldu",
            ),
            &detail,
            Icon::Warning,
        );
    }

    fn begin_transfer(
        &mut self,
        files: &[DroppedFile],
        code: QrMatrix,
        network: String,
        preparing: bool,
    ) {
        let name = match files {
            [only] => only.name().to_owned(),
            _ => count_label(files, self.language),
        };
        let now = self.now();
        self.island.start_transfer(Transfer {
            lang: self.language,
            receive: None,
            name,
            summary: summary(files, self.language),
            total: files
                .iter()
                .map(|file| file.size)
                .fold(0, u64::saturating_add),
            count: files.len(),
            finished: 0,
            code: Arc::new(code),
            network,
            warning: None,
            stage: if preparing {
                Stage::Preparing
            } else {
                Stage::Waiting {
                    until: now + WAIT_MS,
                }
            },
            direct: None,
            offline: false,
            nudge_at: (!preparing).then_some(now + NUDGE_MS),
        });
    }

    /// Starts the island's own network, with a new name and passphrase each
    /// time, which the phone joins through a code.
    fn start_direct(&mut self) {
        // With Windows' Mobile Hotspot on, the card cannot make a network of its
        // own, and the phone may well be on the hotspot already.
        if self.direct.is_none()
            && let Some(address) = direct_link::hotspot_address()
        {
            self.serve_hotspot(address);
            return;
        }
        let Some(random) = sharing::random(direct::RANDOM_BYTES) else {
            self.direct_failed(tf(
                self.language,
                "Couldn't generate a password",
                "\u{15e}ifre \u{fc}retilemedi",
            ));
            return;
        };
        let (name, secret) = random.split_at(4);
        let network = direct::network_name(name);
        let passphrase = direct::passphrase(secret);
        let link = DirectLink::start(self.island_window, network.clone(), passphrase.clone());
        self.direct = Some((link, network, passphrase));
        self.island.transfer_direct_preparing();
        self.refresh();
    }

    fn on_direct(&mut self) {
        let Some(events) = self.direct.as_ref().map(|(link, ..)| link.events()) else {
            return;
        };
        if matches!(self.island.transfer_stage(), Some(Stage::Done { .. })) {
            // The files arrived another way while the network was starting.
            return;
        }
        for event in events {
            match event {
                DirectEvent::Ready(address) => self.serve_direct(address),
                DirectEvent::Joined => self.island.transfer_direct_joined(),
                DirectEvent::RadioOff => self.radio_off(),
                DirectEvent::Failed(reason) => self.direct_failed(reason),
            }
        }
        self.refresh();
    }

    /// Serves the same items on the island's own network.
    fn serve_direct(&mut self, address: Ipv4Addr) {
        let Some((_, network, passphrase)) = &self.direct else {
            return;
        };
        let join = QrMatrix::encode(&direct::join_code_text(network, passphrase));
        let network = network.clone();
        if let (Some(join), Some((server, download))) =
            (join, self.phone_server(address, "direct sharing"))
        {
            if !self.pause_replaced_phone_server(&server) {
                return;
            }
            self.island
                .transfer_direct_ready(self.now(), join, network, download);
            self.install_phone_server(server, Some(sharing::profile_at(address)));
        } else {
            self.direct_failed(connection_failed(self.language));
        }
    }

    fn serve_hotspot(&mut self, address: Ipv4Addr) {
        if let Some((server, download)) = self.phone_server(address, "hotspot sharing") {
            if !self.pause_replaced_phone_server(&server) {
                self.refresh();
                return;
            }
            self.island.transfer_hotspot(
                download,
                tf(self.language, "Mobile hotspot", "Mobil etkin nokta").into(),
            );
            self.install_phone_server(server, Some(sharing::profile_at(address)));
        } else {
            if self.sharing.is_none() {
                self.phone_send_offline();
            }
            self.raise_notice(
                tf(
                    self.language,
                    "Couldn't send via the hotspot",
                    "Etkin noktadan g\u{f6}nderilemedi",
                ),
                connection_failed(self.language),
                Icon::Warning,
            );
        }
        self.refresh();
    }

    fn phone_send_done(&mut self) {
        self.island.transfer_done(self.now());
        self.sharing = None;
        if let Some(bottom) = self.island_transition_bottom {
            // While the region is open, the bounce can show its 4% scale-up.
            let bounce_bottom = bottom + (bottom + 24) / 25;
            tray::close_overlapped_island_menu(self.placement.edge.top + bounce_bottom);
            self.island_transition_bottom = Some(bounce_bottom);
        }
        if let Err(error) = self.renderer.bounce() {
            eprintln!("bounce failed: {error}");
        }
    }

    fn pause_replaced_phone_server(&mut self, server: &Sharing) -> bool {
        if let Some(previous) = &self.sharing {
            previous.close();
            self.read_sharing_events();
            if self.sharing.is_none() {
                return false;
            }
            let kept = server.keep();
            if kept.finished_count() == kept.count() {
                // The last item arrived, but another request held Done back.
                self.phone_send_done();
                return false;
            }
            self.island
                .transfer_paused(self.now(), kept.finished_count());
        }
        true
    }

    /// Wi-Fi is off. With a network of the computer's still there, its code
    /// stands; without one, the send waits for Wi-Fi to come back.
    fn radio_off(&mut self) {
        self.direct = None;
        self.island.transfer_direct_failed();
        // The usual code is back, and so is what stands in its way.
        self.warn_of_firewall();
        if self.sharing.is_some() {
            self.notify(
                tf(
                    self.language,
                    "Couldn't connect to the phone",
                    "Telefona ba\u{11f}lan\u{131}lamad\u{131}",
                ),
                tf(self.language, "Wi-Fi is off", "Wi-Fi kapal\u{131}"),
                Icon::Warning,
            );
        } else {
            self.phone_send_offline();
        }
    }

    fn direct_failed(&mut self, reason: &'static str) {
        self.direct = None;
        self.island.transfer_direct_failed();
        // The usual code is back, and so is what stands in its way.
        self.warn_of_firewall();
        // Without a network of the computer's either, there is nothing left to show.
        if self.sharing.is_none() {
            self.island.cancel_transfer();
        }
        self.notify(
            tf(
                self.language,
                "Couldn't connect to the phone",
                "Telefona ba\u{11f}lan\u{131}lamad\u{131}",
            ),
            reason,
            Icon::Warning,
        );
    }

    fn on_sharing(&mut self) {
        if self.sharing.is_none() {
            return;
        }
        // Asking Windows for the network after every part would slow the island.
        if self.read_sharing_events() && self.phone_network_moved {
            self.update_phone_network();
        }
        self.refresh();
    }

    fn read_sharing_events(&mut self) -> bool {
        let Some(events) = self.sharing.as_ref().map(Sharing::events) else {
            return false;
        };
        let now = self.now();
        let mut paused = false;
        for event in events {
            match event {
                SharingEvent::Visited => self.phone_got_through(),
                SharingEvent::Progress(sent) => {
                    if let Some(server) = &self.sharing {
                        self.island.transfer_total(server.total());
                        self.island.transfer_progress(sent);
                    }
                }
                SharingEvent::Paused { finished } => {
                    self.island.transfer_paused(now, finished);
                    paused = true;
                }
                SharingEvent::Done => {
                    self.phone_send_done();
                    break;
                }
                SharingEvent::Expired => {
                    self.phone_code_timed_out();
                    break;
                }
                SharingEvent::Gone(name) => self.raise_notice(
                    tf(self.language, "File not found", "Dosya bulunamad\u{131}"),
                    &name,
                    Icon::Warning,
                ),
                SharingEvent::Skipped(count) => self.raise_notice(
                    &skipped_phone_files(self.language, count),
                    "",
                    Icon::Warning,
                ),
            }
        }
        paused
    }

    fn start_convert(&mut self, target: Target) {
        if self.to_convert.is_empty() {
            return;
        }
        self.island.set_converting(true);
        if let Err(error) = self
            .imaging
            .convert(std::mem::take(&mut self.to_convert), target)
        {
            eprintln!("couldn't queue image conversion: {error}");
            self.island.set_converting(false);
            self.island.close_views();
            self.notify_conversion_failed(None);
        }
        self.refresh();
    }

    fn sync_artwork_accent(&mut self) {
        let (session, media) = if self.demo_step.is_some() {
            (None, None)
        } else {
            (self.media_session, self.media_snapshot.as_ref())
        };
        if let Some(request) = self
            .artwork_accent
            .update(self.album_artwork_color, session, media)
            && !self.imaging.request_accent(request.clone())
        {
            self.artwork_accent.complete(&request, None);
        }
    }

    fn on_imaging(&mut self) {
        let mut changed = false;
        let mut accent_changed = false;
        for made in self.imaging.results() {
            match made {
                Made::Thumbnail { path, picture } => {
                    self.island.set_thumbnail(&path, picture);
                    changed = true;
                }
                Made::Converted(done) => {
                    changed = true;
                    self.island.set_converting(false);
                    self.island.close_views();
                    let now = self.now();
                    match done.outputs.first() {
                        Some(first) => {
                            let title = match done.outputs.len() {
                                1 => tf(
                                    self.language,
                                    "Converted",
                                    "D\u{f6}n\u{fc}\u{15f}t\u{fc}r\u{fc}ld\u{fc}",
                                )
                                .to_owned(),
                                count => format!(
                                    "{count} {}",
                                    tf(
                                        self.language,
                                        "images converted",
                                        "g\u{f6}rsel d\u{f6}n\u{fc}\u{15f}t\u{fc}r\u{fc}ld\u{fc}"
                                    ),
                                ),
                            };
                            let detail = match &done.failure {
                                Some(reason) => format!("{} · {reason}", file_name(first)),
                                None => file_name(first).to_owned(),
                            };
                            self.island.upsert_at(
                                Activity {
                                    title,
                                    detail,
                                    icon: Some(Icon::Convert),
                                    preview: done.preview.clone(),
                                    file: Some(first.clone()),
                                    reveal: true,
                                    expires_at: Some(now + CONVERTED_MS),
                                    ..Activity::new(Kind::Notification)
                                },
                                now,
                            );
                            self.converted = done.outputs;
                        }
                        None => {
                            self.notify_conversion_failed(done.failure.as_deref());
                        }
                    }
                }
                Made::ArtworkAccent { request, color } => {
                    if self.artwork_accent.complete(&request, color) {
                        changed = true;
                        accent_changed = true;
                    }
                }
            }
        }
        if changed {
            self.refresh();
        }
        if accent_changed && let Some(page) = self.settings.as_ref().map(|w| w.state().page) {
            let state = self.settings_state(page);
            if let Some(window) = &mut self.settings {
                window.update(state);
            }
        }
    }

    fn notify_conversion_failed(&mut self, reason: Option<&str>) {
        let title = tf(
            self.language,
            "Couldn't convert",
            "D\u{f6}n\u{fc}\u{15f}t\u{fc}r\u{fc}lemedi",
        );
        self.notify(title, reason.unwrap_or(title), Icon::Warning);
    }

    fn notify(&mut self, title: &str, detail: &str, icon: Icon) {
        self.raise_notice(title, detail, icon);
        self.refresh();
    }

    fn raise_notice(&mut self, title: &str, detail: &str, icon: Icon) {
        let now = self.now();
        self.island.upsert_at(
            Activity {
                title: title.to_owned(),
                detail: detail.to_owned(),
                icon: Some(icon),
                expires_at: Some(now + NOTIFICATION_MS),
                ..Activity::new(Kind::Notification)
            },
            now,
        );
        self.announce_notice(
            title,
            detail,
            matches!(icon, Icon::Warning | Icon::BatteryLow),
        );
    }

    fn announce_notice(&self, title: &str, detail: &str, assertive: bool) {
        let announcement = if detail.is_empty() {
            title.to_owned()
        } else {
            format!("{title}. {detail}")
        };
        self.island_uia
            .announce("islora.notice", &announcement, assertive);
        if let Some(window) = &self.settings {
            window.announce("islora.settings.notice", &announcement, assertive);
        }
    }

    fn quick_controls_targets(&self, page: QuickPage, modes_offered: bool) -> Vec<QuickTarget> {
        match page {
            QuickPage::Main => QuickTarget::ALL.to_vec(),
            QuickPage::Timer => {
                let mut targets = vec![QuickTarget::Back];
                if modes_offered {
                    targets.extend(StartMode::ALL.into_iter().map(QuickTarget::TimerMode));
                }
                targets.extend((0..4).map(QuickTarget::TimerPreset));
                targets.push(QuickTarget::Privacy);
                targets.push(QuickTarget::Settings);
                targets
            }
            QuickPage::Calendar => {
                let mut targets = vec![QuickTarget::Back];
                if self.island.quick_calendar().state == CalendarState::NotSet {
                    targets.push(QuickTarget::CalendarSetup);
                }
                targets.push(QuickTarget::Privacy);
                targets.push(QuickTarget::Settings);
                targets
            }
            QuickPage::Volume => {
                let mut targets = vec![QuickTarget::Back, QuickTarget::Slider];
                if self.island.quick_volume().is_some() {
                    targets.push(QuickTarget::Mute);
                }
                targets.push(QuickTarget::Privacy);
                targets.push(QuickTarget::Settings);
                targets
            }
            QuickPage::Brightness => vec![
                QuickTarget::Back,
                QuickTarget::Slider,
                QuickTarget::Privacy,
                QuickTarget::Settings,
            ],
        }
    }

    fn quick_target_bounds(target: QuickTarget) -> Option<island_core::geometry::Rect> {
        match target {
            QuickTarget::Control(control) => Some(control.bounds()),
            QuickTarget::Privacy => Some(quick_controls::PRIVACY_BOUNDS),
            QuickTarget::Settings => Some(quick_controls::SETTINGS_BOUNDS),
            QuickTarget::Back => Some(quick_controls::BACK_BOUNDS),
            QuickTarget::Slider => Some(quick_controls::SLIDER_BOUNDS),
            QuickTarget::Mute => Some(quick_controls::MUTE_BOUNDS),
            QuickTarget::CalendarSetup => Some(quick_controls::CALENDAR_SETUP_BOUNDS),
            QuickTarget::TimerMode(mode) => Some(quick_controls::timer_mode_bounds(mode)),
            QuickTarget::TimerPreset(index) => quick_controls::timer_preset_bounds(index as usize),
        }
    }

    // Slider IDs are distinct across pages and from positional button IDs.
    const UIA_VOLUME_SLIDER_ID: i32 = 1001;
    const UIA_BRIGHTNESS_SLIDER_ID: i32 = 1002;

    fn sync_island_uia(&mut self, frame: &Frame, now: Millis) {
        let agents = expanded_agents(frame);
        self.agent_uia_rows.sync(agents);
        if let Some(PanelView::QuickControls(view)) = &frame.panel {
            let targets = self.quick_controls_targets(view.page, view.modes_offered);
            let focused = self.island.quick_controls().and_then(|c| c.focused);
            let scale = self.placement.scale;
            let mut nodes = Vec::with_capacity(targets.len());
            for (idx, target) in targets.into_iter().enumerate() {
                let Some(rect) = Self::quick_target_bounds(target) else {
                    continue;
                };
                let (left, top, width, height) = uia::dip_rect_to_screen(
                    self.island_window,
                    scale,
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                );
                let (name, role, toggled, value_text) = match target {
                    QuickTarget::Control(QuickControl::Wifi) => (
                        "Wi-Fi".to_owned(),
                        A11yRole::Switch,
                        Some(view.wifi == quick_controls::RadioState::On),
                        None,
                    ),
                    QuickTarget::Control(QuickControl::Bluetooth) => (
                        "Bluetooth".to_owned(),
                        A11yRole::Switch,
                        Some(view.bluetooth == quick_controls::RadioState::On),
                        None,
                    ),
                    QuickTarget::Control(QuickControl::Volume) => (
                        tf(self.language, "Volume", "Ses d\u{fc}zeyi").to_owned(),
                        A11yRole::Button,
                        None,
                        view.volume.map(|(pct, _)| crate::i18n::percent(pct)),
                    ),
                    QuickTarget::Control(QuickControl::Brightness) => (
                        tf(self.language, "Brightness", "Parlakl\u{131}k").to_owned(),
                        A11yRole::Button,
                        None,
                        view.brightness.map(crate::i18n::percent),
                    ),
                    QuickTarget::Control(QuickControl::Timer) => (
                        tf(self.language, "Timer", "Zamanlay\u{131}c\u{131}").to_owned(),
                        A11yRole::Button,
                        None,
                        None,
                    ),
                    QuickTarget::Control(QuickControl::Calendar) => (
                        tf(self.language, "Calendar", "Takvim").to_owned(),
                        A11yRole::Button,
                        None,
                        None,
                    ),
                    QuickTarget::Privacy => (
                        tf(self.language, "Privacy mode", "Gizlilik modu").to_owned(),
                        A11yRole::Switch,
                        Some(view.privacy),
                        None,
                    ),
                    QuickTarget::Settings => (
                        tf(self.language, "Settings", "Ayarlar").to_owned(),
                        A11yRole::Button,
                        None,
                        None,
                    ),
                    QuickTarget::Back => (
                        tf(self.language, "Back", "Geri").to_owned(),
                        A11yRole::Button,
                        None,
                        None,
                    ),
                    QuickTarget::Slider => match view.page {
                        QuickPage::Volume => match view.volume {
                            Some((pct, _)) => (
                                tf(
                                    self.language,
                                    "Volume slider",
                                    "Ses kayd\u{131}r\u{131}c\u{131}s\u{131}",
                                )
                                .to_owned(),
                                A11yRole::Slider,
                                None,
                                Some(crate::i18n::percent(pct)),
                            ),
                            None => (
                                tf(
                                    self.language,
                                    "Open Windows sound settings",
                                    "Windows ses ayarlar\u{131}n\u{131} a\u{e7}",
                                )
                                .to_owned(),
                                A11yRole::Button,
                                None,
                                None,
                            ),
                        },
                        QuickPage::Brightness => match view.brightness {
                            Some(pct) => (
                                tf(
                                    self.language,
                                    "Brightness slider",
                                    "Parlakl\u{131}k kayd\u{131}r\u{131}c\u{131}s\u{131}",
                                )
                                .to_owned(),
                                A11yRole::Slider,
                                None,
                                Some(crate::i18n::percent(pct)),
                            ),
                            None => (
                                tf(
                                    self.language,
                                    "Open Windows display settings",
                                    "Windows ekran ayarlar\u{131}n\u{131} a\u{e7}",
                                )
                                .to_owned(),
                                A11yRole::Button,
                                None,
                                None,
                            ),
                        },
                        _ => (
                            tf(self.language, "Slider", "Kayd\u{131}r\u{131}c\u{131}").to_owned(),
                            A11yRole::Slider,
                            None,
                            None,
                        ),
                    },
                    QuickTarget::Mute => (
                        tf(self.language, "Mute", "Sessize al").to_owned(),
                        A11yRole::Switch,
                        view.volume.map(|(_, muted)| muted),
                        None,
                    ),
                    QuickTarget::CalendarSetup => (
                        tf(self.language, "Set up calendar", "Takvim ayarla").to_owned(),
                        A11yRole::Button,
                        None,
                        None,
                    ),
                    QuickTarget::TimerMode(mode) => (
                        match mode {
                            StartMode::Timer => tf(self.language, "Timer", "Saya\u{e7}").to_owned(),
                            StartMode::Focus => tf(self.language, "Focus", "Odak").to_owned(),
                        },
                        A11yRole::TabItem,
                        Some(view.mode == mode),
                        None,
                    ),
                    QuickTarget::TimerPreset(index) => {
                        let mins = view.presets.get(index as usize).copied().unwrap_or(0);
                        let unit = tf(
                            self.language,
                            if mins == 1 { "minute" } else { "minutes" },
                            "dakika",
                        );
                        (format!("{mins} {unit}"), A11yRole::Button, None, None)
                    }
                };
                let slider = match (target, view.page) {
                    (QuickTarget::Slider, QuickPage::Volume) => view
                        .volume
                        .map(|(percent, _)| (Self::UIA_VOLUME_SLIDER_ID, percent)),
                    (QuickTarget::Slider, QuickPage::Brightness) => view
                        .brightness
                        .map(|percent| (Self::UIA_BRIGHTNESS_SLIDER_ID, percent)),
                    _ => None,
                };
                let node = A11yNode {
                    runtime_id: slider.map_or(idx as i32 + 1, |(id, _)| id),
                    automation_id: format!("qc_{}", idx + 1),
                    name,
                    role,
                    left,
                    top,
                    width,
                    height,
                    enabled: true,
                    offscreen: false,
                    focused: focused == Some(target),
                    toggled,
                    value_text,
                };
                nodes.push(uia::A11yNodeSnapshot {
                    node,
                    range_value: slider.map(|(_, percent)| uia::A11yRangeValue::percent(percent)),
                });
            }
            self.island_uia.update_node_snapshots(nodes);
        } else if let Some(view) = agents {
            let scale = self.placement.scale;
            let pill = self.renderer.pill_for(Presentation::Expanded);
            let pill_left = self.renderer.pill_left(pill) / scale;
            let margin = self.placement.style.margin();
            let nodes = view
                .rows
                .iter()
                .enumerate()
                .filter_map(|(index, row)| {
                    let runtime_id = self.agent_uia_rows.id_of(row)?;
                    let rect = agent_row_rect(index, view.rows.len(), view.more > 0);
                    let (left, top, width, height) = uia::dip_rect_to_screen(
                        self.island_window,
                        scale,
                        pill_left + rect.x,
                        margin + rect.y,
                        rect.width,
                        rect.height,
                    );
                    Some(A11yNode {
                        runtime_id,
                        automation_id: format!("agent_row_{runtime_id}"),
                        name: agents::spoken(row, now),
                        role: if row.link == AgentLink::None {
                            A11yRole::Text
                        } else {
                            A11yRole::Button
                        },
                        left,
                        top,
                        width,
                        height,
                        enabled: true,
                        offscreen: false,
                        focused: false,
                        toggled: None,
                        value_text: None,
                    })
                })
                .collect();
            self.island_uia.update_nodes(nodes);
        } else if uia::clients_listening() {
            let mut nodes = Vec::new();
            if let Some(activity) = frame.activity.as_ref().filter(|a| !a.title.is_empty()) {
                let (left, top, width, height) = uia::dip_rect_to_screen(
                    self.island_window,
                    self.placement.scale,
                    0.0,
                    0.0,
                    quick_controls::PANEL_WIDTH,
                    48.0,
                );
                nodes.push(A11yNode {
                    runtime_id: 1,
                    automation_id: "island_status".into(),
                    name: activity.title.clone(),
                    role: A11yRole::Text,
                    left,
                    top,
                    width,
                    height,
                    enabled: true,
                    offscreen: false,
                    focused: false,
                    toggled: None,
                    value_text: (!activity.detail.is_empty()).then(|| activity.detail.clone()),
                });
            }
            self.island_uia.update_nodes(nodes);
        } else {
            self.island_uia.update_nodes(Vec::new());
        }
    }

    fn on_island_uia_set_value(&mut self, runtime_id: i32, percent: isize) {
        if !(0..=100).contains(&percent) {
            return;
        }
        let now = self.now();
        let Some(PanelView::QuickControls(view)) = self.island.frame(now).panel else {
            return;
        };
        let brightness_scrub = match (runtime_id, view.page) {
            (Self::UIA_VOLUME_SLIDER_ID, QuickPage::Volume)
                if view.volume.is_some() && self.audio.is_some() =>
            {
                false
            }
            (Self::UIA_BRIGHTNESS_SLIDER_ID, QuickPage::Brightness)
                if view.brightness.is_some() =>
            {
                if self.sync_quick_brightness() && self.island.quick_brightness().is_none() {
                    self.refresh();
                    return;
                }
                if self.quick_scrub != Some(QuickPage::Brightness)
                    && !self.quick_brightness.begin_scrub()
                {
                    return;
                }
                true
            }
            _ => return,
        };
        // The brightness scrub has no release step and stays armed; the next press or UIA set re-arms it with begin_scrub, so this is harmless.
        // Enter the same slider path as the initial press of a pointer drag.
        let bounds = quick_controls::SLIDER_BOUNDS;
        let x =
            (bounds.x + bounds.width * percent as f32 / 100.0).min(bounds.x + bounds.width - 0.01);
        self.on_quick_controls_press(x, bounds.y + bounds.height / 2.0, now, brightness_scrub);
    }

    fn on_island_uia_invoke(&mut self, runtime_id: i32) {
        if runtime_id >= AGENT_UIA_FIRST {
            if let Some(index) = self
                .shown_agents
                .as_ref()
                .and_then(|view| self.agent_uia_rows.row_index(view, runtime_id))
            {
                self.open_agent_row(index);
            }
            return;
        }
        let now = self.now();
        let Some(PanelView::QuickControls(view)) = self.island.frame(now).panel else {
            return;
        };
        let targets = self.quick_controls_targets(view.page, view.modes_offered);
        let Some(index) = runtime_id
            .checked_sub(1)
            .and_then(|v| usize::try_from(v).ok())
        else {
            return;
        };
        let Some(&target) = targets.get(index) else {
            return;
        };
        if let Some(rect) = Self::quick_target_bounds(target) {
            self.on_quick_controls_click(
                rect.x + rect.width / 2.0,
                rect.y + rect.height / 2.0,
                now,
            );
        }
    }

    fn track_pointer(&mut self) {
        if self.pointer_inside
            || self.island.is_suppressed()
            || !self.window_visible
            || self.shown == Presentation::Hidden
        {
            return;
        }
        self.pointer_inside = true;
        let mut tracking = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: self.island_window,
            dwHoverTime: 0,
        };
        unsafe {
            let _ = TrackMouseEvent(&mut tracking);
        }
        self.island.set_hovered(true, self.now());
        self.refresh();
    }

    fn clear_pointer_hover(&mut self) {
        if self.pointer_inside {
            let mut tracking = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_CANCEL | TME_LEAVE,
                hwndTrack: self.island_window,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tracking);
            }
        }
        self.pointer_inside = false;
        self.island.clear_hover(self.now());
    }

    fn on_pointer_left(&mut self) {
        if self.island.is_suppressed() || !self.window_visible || self.shown == Presentation::Hidden
        {
            self.clear_pointer_hover();
            return;
        }
        if !self.pointer_inside {
            return;
        }
        self.pointer_inside = false;
        if self.scrub.is_some() || self.quick_scrub.is_some() {
            return;
        }
        self.island.set_hovered(false, self.now());
        self.refresh();
    }

    fn on_indicators(&mut self) {
        if self.quiet {
            while self.indicators.try_recv().is_ok() {}
            return;
        }
        let mut quick_updated = false;
        let quick_open = self.island.quick_controls().is_some();
        while let Ok(indicator) = self.indicators.try_recv() {
            let shown = match indicator {
                Indicator::Volume { percent, muted } => {
                    self.island.set_quick_volume(Some((percent, muted)));
                    quick_updated = true;
                    let changed = self.tracker.volume_changed(percent, muted);
                    if quick_open { None } else { changed }
                }
                Indicator::Brightness { percent } => {
                    if quick_open {
                        self.read_quick_brightness();
                        quick_updated = true;
                        None
                    } else {
                        Some(Indicator::Brightness { percent })
                    }
                }
                Indicator::Microphone { muted } => self.tracker.microphone_changed(muted),
                other if other.is_about_network() && self.now() < self.network_quiet_until => None,
                other => Some(other),
            };
            if let Some(indicator) = shown {
                self.show_indicator(indicator);
            }
        }
        if quick_updated && quick_open {
            self.refresh();
        }
    }

    fn on_power(&mut self, event: PowerEvent) {
        if self.quiet {
            return;
        }
        let now = self.now();
        let indicator = match event {
            PowerEvent::Source { on_battery } => self.tracker.power_source_changed(on_battery),
            PowerEvent::Battery(percent) => self.tracker.battery_changed(percent),
            PowerEvent::Brightness(percent) => {
                let shown = self.tracker.brightness_changed(percent, now);
                if self.island.quick_controls().is_some() {
                    self.read_quick_brightness();
                    self.refresh();
                    None
                } else {
                    shown
                }
            }
            PowerEvent::Saver { source, on, strict } => {
                let indicator = self.tracker.saver_changed(source, on, strict, now);
                self.apply_material();
                self.apply_wave();
                if let Some(page) = self.settings.as_ref().map(|window| window.state().page) {
                    let state = self.settings_state(page);
                    if let Some(window) = &mut self.settings {
                        window.update(state);
                    }
                }
                indicator
            }
        };
        if let Some(indicator) = indicator {
            self.show_indicator(indicator);
        }
    }

    fn show_indicator(&mut self, indicator: Indicator) {
        if matches!(indicator, Indicator::Screenshot { .. }) {
            // The file's notice, with its picture, stands for the clip as well.
            self.cancel_timer(TIMER_SCREEN_CLIP);
            if !self.copies.screenshot_saved(self.now()) {
                return;
            }
        }
        let turned_off = indicator
            .setting()
            .is_some_and(|name| self.is_turned_off(name));
        if turned_off || (indicator.is_brief() && self.island.is_open()) {
            return;
        }
        if cfg!(debug_assertions) {
            eprintln!("{} ms: {indicator:?}", self.now());
        }
        if self.out_for_fullscreen {
            self.sync_levels();
        }
        let is_volume = matches!(&indicator, Indicator::Volume { .. });
        let is_low_battery = matches!(&indicator, Indicator::LowBattery { .. });
        let now = self.now();
        let copied_content = match &indicator {
            Indicator::Copied { what } => Some(match *what {
                CLIPBOARD_IMAGE => tf(self.language, "Image", CLIPBOARD_IMAGE),
                CLIPBOARD_FILE => tf(self.language, "File", CLIPBOARD_FILE),
                CLIPBOARD_TEXT => tf(self.language, "Text", CLIPBOARD_TEXT),
                other => other,
            }),
            _ => None,
        };
        let mut activity = indicator.into_activity(now);
        if let Some(content) = copied_content {
            activity.leading = tf(self.language, "Copied", "Kopyaland\u{131}").to_owned();
            activity.trailing = content.to_owned();
        }
        if is_volume
            && let Some(name) = self.tracker.audio_output()
            && let Some(context) = &mut activity.indicator_context
        {
            context.subtitle = Some(name.to_owned());
        }
        if is_low_battery {
            self.island.refresh_low_battery(activity, now);
        } else {
            self.island.upsert_at(activity, now);
        }
        self.refresh();
    }

    fn on_audio_device_changed(&mut self, device: usize) {
        if self.quiet {
            return;
        }
        let Some(audio) = &mut self.audio else { return };
        if device == DEVICE_MICROPHONE {
            audio.follow_default_microphone();
            return;
        }
        let name = audio.follow_default_device();
        // Where the sound goes decides whether earbuds pause it.
        self.output_container = audio.default_output_container();
        self.sync_ear_output();
        match name {
            Some(name) => {
                if let Some(indicator) = self.tracker.audio_output_changed(name) {
                    self.show_indicator(indicator);
                }
            }
            None => self.tracker.clear_audio_output(),
        }
    }

    /// Shows every indicator in turn, since most need real hardware to trigger.
    fn advance_indicator_demo(&mut self) {
        let Some(step) = self.indicator_demo_step else {
            return;
        };
        let name = String::from(tf(self.language, "Headphones", "Kulakl\u{131}k"));
        let all = [
            Indicator::Volume {
                percent: 40,
                muted: false,
            },
            Indicator::Volume {
                percent: 40,
                muted: true,
            },
            Indicator::Brightness { percent: 70 },
            Indicator::CapsLock { on: true },
            Indicator::NumLock { on: false },
            Indicator::PluggedIn { percent: 64 },
            Indicator::Unplugged { percent: 64 },
            Indicator::LowBattery { percent: 20 },
            Indicator::BluetoothConnected { name: name.clone() },
            Indicator::BluetoothBattery {
                name: name.clone(),
                percent: 80,
            },
            Indicator::AirPods {
                name: "AirPods Pro".into(),
                left: Some(80),
                right: Some(90),
                case: Some(50),
            },
            Indicator::AirPodsLow {
                left: Some(20),
                right: None,
            },
            Indicator::BluetoothDisconnected { name: name.clone() },
            Indicator::AudioOutput { name: name.clone() },
            Indicator::Microphone { muted: true },
            Indicator::Microphone { muted: false },
            Indicator::MicrophoneInUse {
                app: "Discord".into(),
            },
            Indicator::Internet {
                online: false,
                network: None,
            },
            Indicator::Internet {
                online: true,
                network: Some(tf(self.language, "Home Wi-Fi", "Ev Wi-Fi").into()),
            },
            Indicator::Wifi {
                name: tf(self.language, "School Wi-Fi", "Okul Wi-Fi").into(),
            },
            Indicator::Vpn {
                connected: true,
                name: tf(self.language, "School VPN", "Okul VPN").into(),
            },
            Indicator::AirplaneMode { on: true },
            Indicator::Usb {
                added: true,
                name: "SANDISK (E:)".into(),
            },
            Indicator::Usb {
                added: false,
                name: "SANDISK (E:)".into(),
            },
            Indicator::Display {
                added: true,
                count: 2,
            },
            Indicator::Display {
                added: false,
                count: 1,
            },
            Indicator::Screenshot {
                path: String::new(),
                image: None,
            },
            Indicator::Copied {
                what: CLIPBOARD_TEXT,
            },
            Indicator::BatterySaver { on: true },
            Indicator::KeyboardLanguage { code: "EN".into() },
        ];
        self.indicator_demo_step = Some((step + 1) % all.len());
        self.show_indicator(all[step].clone());
    }

    fn on_summon(&mut self) {
        self.island.summon(self.now());
        self.refresh();
    }

    fn on_fullscreen(&mut self, reported: bool) {
        // The notice may be about another screen while this one is still
        // reported, so what Windows says now counts as well.
        self.fullscreen.report(
            reported || fullscreen::fullscreen_now(),
            fullscreen::covers_island(self.island_window),
        );
        self.watch_cover();
        self.apply_fullscreen();
        self.stay_on_top();
        // A window going full screen may reach its final size just after.
        self.schedule_fullscreen_check(0);
    }

    fn schedule_fullscreen_check(&mut self, done: usize) {
        self.fullscreen_checks = done;
        if let Some(&wait) = FULLSCREEN_CHECKS_MS.get(done) {
            self.set_timer(TIMER_FULLSCREEN, wait);
        }
    }

    /// Checks again whether a window fills the island's screen in front of it.
    fn look_again_for_fullscreen(&mut self) {
        self.fullscreen.front_changed(
            fullscreen::fullscreen_now(),
            fullscreen::covers_island(self.island_window),
        );
        self.watch_cover();
    }

    fn watch_cover(&mut self) {
        let app = self.fullscreen.known_app();
        if self.cover_watch.as_ref().map(|watch| watch.window()) != app {
            self.cover_watch = app.and_then(fullscreen::CoverWatch::start);
        }
    }

    fn on_front_changed(&mut self) {
        self.look_again_for_fullscreen();
        self.stay_on_top();
        // Bringing it back can be done at once; hiding waits for the first look.
        if !self.fullscreen.active() {
            self.apply_fullscreen();
        }
        self.schedule_fullscreen_check(0);
    }

    /// A window that fills the screen can cover the edge strip and the island as
    /// it comes to the front, after which the pointer reaches it and not the
    /// strip. Seen with maximized windows over a taskbar that hides itself.
    fn stay_on_top(&mut self) {
        self.keep_on_top();
        self.set_timer(TIMER_RAISE, RAISE_AGAIN_MS);
    }

    fn restore_pending_raise(&mut self) {
        if take_pending_raise(&mut self.raise_pending, tray::menu_is_open()) {
            self.stay_on_top();
        }
    }

    /// The island stays above the strip, as when it is shown.
    fn keep_on_top(&mut self) {
        // A foreground switch can precede the delayed fullscreen suppression.
        if self.fullscreen.active() || self.out_for_fullscreen {
            return;
        }
        // The menu loop can dispatch a foreground change or raise timer.
        if tray::menu_is_open() {
            self.raise_pending = true;
            return;
        }
        window::raise(self.edge_window);
        if self.window_visible {
            window::raise(self.island_window);
            self.renderer.raise_glass();
        }
    }

    fn apply_fullscreen(&mut self) {
        let active = self.fullscreen.active();
        if active == self.out_for_fullscreen {
            return;
        }
        self.out_for_fullscreen = active;
        let now = self.now();
        self.sync_agent_suppression(active, now);
        self.island
            .set_suppressed(Suppression::Fullscreen, active, now);
        self.sync_levels();
        if active {
            self.clear_pointer_hover();
        }
        if !active {
            window::let_island_be_clicked_through(self.island_window, false);
            self.apply_material();
        }
        if active {
            window::hide(self.edge_window);
            self.forget_edge_pointer();
        } else {
            window::show(self.edge_window);
        }
        self.refresh();
    }

    fn set_suppressed(&mut self, reason: Suppression, active: bool) {
        let now = self.now();
        if reason == Suppression::SessionLocked {
            self.session_locked = active;
            self.notification_queue.set_session_locked(active);
            if active && self.active_notification.is_some() {
                clear_external_notification(&mut self.island, &mut self.active_notification);
            }
        }
        self.sync_agent_suppression(active, now);
        self.island.set_suppressed(reason, active, now);
        self.sync_levels();
        if active {
            self.clear_pointer_hover();
        }
        self.refresh();
    }

    fn on_display_changed(&mut self) -> bool {
        match window::place(
            self.island_window,
            self.edge_window,
            self.placement.style,
            self.selected_monitor.as_deref(),
        ) {
            Ok(placement) => {
                self.placement = placement;
                self.sync_quick_brightness();
                if let Err(error) = self.renderer.set_metrics(placement.scale, placement.width) {
                    eprintln!("metrics failed: {error}");
                    return false;
                }
                self.reappear();
                // What fills one screen says nothing about the one now chosen.
                self.look_again_for_fullscreen();
                self.apply_fullscreen();
                if let Some(indicator) = self.tracker.monitors_changed(monitor_count()) {
                    self.show_indicator(indicator);
                }
                if let Some(page) = self.settings.as_ref().map(|window| window.state().page) {
                    let state = self.settings_state(page);
                    if let Some(window) = &mut self.settings {
                        window.update(state);
                    }
                }
                true
            }
            Err(error) => {
                eprintln!("placement failed: {error}");
                false
            }
        }
    }

    /// Shows one view of the drop panel, the shelf, a conversion or a send,
    /// with made-up files. Nothing is sent: the code leads nowhere.
    fn show_drop_demo(&mut self, step: u32) {
        let now = self.now();
        let file = |path: &str, size| DroppedFile {
            path: path.into(),
            size,
            is_folder: false,
        };
        let photo = file(r"C:\Demo\Kapadokya.jpg", 2_516_582);
        let report = file(r"C:\Demo\Rapor.pdf", 1_048_576);
        // The pointer is said to rest on the island, which keeps every view open.
        self.island.set_hovered(true, now);
        match step {
            0..=2 => {
                let files = if step == 2 { vec![report] } else { vec![photo] };
                let mut view = DropView::for_files(&files, self.language);
                view.hovered = match step {
                    1 => Some(Zone::Phone),
                    2 => Some(Zone::Shelf),
                    _ => None,
                };
                self.island.drag_over(view);
            }
            3 | 4 | 13 => {
                let mut paths = demo_pictures(if step == 4 { 6 } else { 2 });
                paths.push(report.path.clone());
                let added = self.island.drop_on_shelf(&paths, now);
                self.imaging
                    .thumbnails(added, (THUMBNAIL_DIPS * self.placement.scale).ceil() as i32);
                if step == 13 {
                    self.island.close_views();
                }
            }
            5 => self
                .island
                .open_convert(summary(std::slice::from_ref(&photo), self.language), now),
            // 16 is the code without a warning, as most networks show it. 26 waits
            // for Wi-Fi, 27 suggests the own network, 28 serves on the hotspot.
            6..=11 | 16 | 26..=28 => {
                let code = QrMatrix::encode("http://192.168.1.20:52731/q7m2k4vx9pd3hz6tbw5n");
                let Some(code) = code else { return };
                self.island.start_transfer(Transfer {
                    receive: None,
                    lang: self.language,
                    name: photo.name().to_owned(),
                    summary: summary(std::slice::from_ref(&photo), self.language),
                    total: photo.size,
                    count: 1,
                    finished: 0,
                    code: Arc::new(code),
                    network: tf(self.language, "Wi-Fi \u{b7} Home", "Wi-Fi \u{b7} Ev").into(),
                    warning: (step == 6).then(|| {
                        Reach::Blocked
                            .warning(self.language)
                            .unwrap_or_default()
                            .to_owned()
                    }),
                    stage: Stage::Waiting {
                        until: now + WAIT_MS,
                    },
                    direct: None,
                    offline: step == 26,
                    nudge_at: Some(if step == 27 { now } else { now + NUDGE_MS }),
                });
                let (style, permille) = match step {
                    7 => (ProgressStyle::Ring, 400),
                    8 => (ProgressStyle::Edge, 600),
                    9 => (ProgressStyle::Fill, 750),
                    11 => (self.progress_style, 640),
                    _ => (self.progress_style, 0),
                };
                self.island.set_progress_style(style);
                if permille > 0 {
                    self.island.transfer_progress(photo.size * permille / 1000);
                }
                if step == 10 {
                    // Done stays for long enough to be photographed.
                    self.island.transfer_done(now + 60_000);
                }
                if step == 11 {
                    self.island.close_views();
                }
                if step == 28
                    && let Some(download) =
                        QrMatrix::encode("http://192.168.137.1:52731/q7m2k4vx9pd3hz6tbw5n")
                {
                    self.island.transfer_hotspot(
                        download,
                        tf(self.language, "Mobile hotspot", "Mobil etkin nokta").into(),
                    );
                }
            }
            // The island's own network: starting, its code, and the phone on it.
            18..=20 => {
                let file = |text: &str| QrMatrix::encode(text);
                let (Some(waiting), Some(join), Some(download)) = (
                    file("Islora"),
                    file(&direct::join_code_text("Islora-K4FX", "abcdefghjkmn")),
                    file("http://192.168.137.1:52731/q7m2k4vx9pd3hz6tbw5n"),
                ) else {
                    return;
                };
                self.begin_transfer(
                    std::slice::from_ref(&photo),
                    waiting,
                    "Islora".into(),
                    false,
                );
                self.island.transfer_direct_preparing();
                if step >= 19 {
                    self.island
                        .transfer_direct_ready(now, join, "Islora-K4FX".into(), download);
                }
                if step == 20 {
                    self.island.transfer_direct_joined();
                }
            }
            12 => {
                self.island.upsert_at(
                    Activity {
                        title: tf(
                            self.language,
                            "Converted",
                            "D\u{f6}n\u{fc}\u{15f}t\u{fc}r\u{fc}ld\u{fc}",
                        )
                        .into(),
                        detail: "Kapadokya.png".into(),
                        icon: Some(Icon::Convert),
                        file: Some(r"C:\Demo\Kapadokya.png".into()),
                        reveal: true,
                        expires_at: Some(now + 60_000),
                        ..Activity::new(Kind::Notification)
                    },
                    now,
                );
            }
            14 => {
                // A browser video: no tracks to skip, so the sides jump instead.
                let video = MediaSnapshot {
                    is_music: false,
                    can_previous: false,
                    can_next: false,
                    can_seek: true,
                    shuffle: None,
                    repeat: None,
                    duration_ms: 500_000,
                    ..demo_track(
                        tf(self.language, "A Long Video", "Uzun bir video"),
                        true,
                        now,
                    )
                };
                // Real updates would wipe out the made-up video, as in the demo.
                self.demo_step = Some(0);
                self.island.upsert_media(video, now);
                self.island.click(now);
            }
            15 => self.show_indicator(Indicator::ScreenClip),
            17 => {
                // Music playing in the small pill, with its wave, and nothing else.
                self.demo_step = Some(0);
                self.island.upsert_media(
                    demo_track(
                        tf(self.language, "Short Track", "K\u{131}sa \u{15e}ark\u{131}"),
                        true,
                        now,
                    ),
                    now,
                );
            }
            // Music playing while a send waits, closes, goes, and is done, and
            // the volume changing while its code is open.
            21..=25 => {
                self.demo_step = Some(0);
                self.island.upsert_media(
                    demo_track(
                        tf(self.language, "Short Track", "K\u{131}sa \u{15e}ark\u{131}"),
                        true,
                        now,
                    ),
                    now,
                );
                let Some(code) = QrMatrix::encode("http://192.168.1.20:52731/q7m2k4vx9pd3hz6tbw5n")
                else {
                    return;
                };
                self.begin_transfer(
                    std::slice::from_ref(&photo),
                    code,
                    tf(self.language, "Wi-Fi \u{b7} Home", "Wi-Fi \u{b7} Ev").into(),
                    false,
                );
                if step == 25 {
                    let mut volume = Indicator::Volume {
                        percent: 40,
                        muted: false,
                    }
                    .into_activity(now);
                    // Long enough to be photographed.
                    volume.expires_at = Some(now + 60_000);
                    self.island.upsert(volume);
                }
                if (22..=24).contains(&step) {
                    self.island.set_hovered(false, now);
                    self.island.close_views();
                    self.island.set_hovered(true, now);
                }
                if step == 23 {
                    self.island.transfer_progress(photo.size * 2 / 5);
                }
                if step == 24 {
                    self.island.transfer_done(now + 60_000);
                }
            }
            _ => {}
        }
        self.refresh();
    }

    fn toggle_demo(&mut self) {
        if self.demo_step.take().is_some() {
            self.cancel_timer(TIMER_DEMO);
            self.island.remove(Kind::Media);
            self.refresh();
        } else {
            self.demo_step = Some(0);
            self.advance_demo();
            self.set_timer(TIMER_DEMO, DEMO_STEP_MS);
        }
    }

    /// Walks through every transition with made-up content.
    fn advance_demo(&mut self) {
        let Some(step) = self.demo_step else { return };
        self.demo_step = Some((step + 1) % DEMO_STEPS);
        let now = self.now();
        match step {
            0 => self.island.upsert_media(
                demo_track(
                    tf(self.language, "Short Track", "K\u{131}sa \u{15e}ark\u{131}"),
                    true,
                    now,
                ),
                now,
            ),
            1 => self.island.upsert_media(
                demo_track(
                    tf(
                        self.language,
                        "A Sample Song Title Appears Here",
                        "\u{d6}rnek \u{15e}ark\u{131} Ad\u{131} Burada G\u{f6}r\u{fc}n\u{fc}r",
                    ),
                    true,
                    now,
                ),
                now,
            ),
            2 => self.island.upsert_media(
                demo_track(
                    tf(self.language, "Short Track", "K\u{131}sa \u{15e}ark\u{131}"),
                    false,
                    now,
                ),
                now,
            ),
            3 => self.island.click(now),
            4 => {
                self.island.click(now);
                self.island.upsert(
                    Indicator::Volume {
                        percent: 40,
                        muted: false,
                    }
                    .into_activity(now),
                );
            }
            5 => self.island.upsert(demo_activity(
                Kind::Notification,
                (tf(self.language, "New message", "Yeni ileti"), ""),
                (
                    tf(self.language, "New notification", "Yeni bildirim"),
                    tf(
                        self.language,
                        "The pill briefly shows the notification, then closes",
                        "Pill bildirimi k\u{131}sa s\u{fc}re g\u{f6}sterip kapan\u{131}r",
                    ),
                ),
                Some(now + NOTIFICATION_MS),
            )),
            6 => {
                self.island.start_timer(25 * 60_000, now);
                self.island.set_camera(Some("Zoom".to_owned()));
            }
            7 => {
                self.island.set_camera(None);
                self.island.remove(Kind::Media);
                self.island.click(now);
            }
            8 => self.island.toggle_timer(now),
            9 => {
                self.island.start_timer(90 * 60_000, now);
                self.island.click(now);
            }
            _ => {
                self.island.cancel_timer();
                self.island.set_camera(None);
                self.island.remove(Kind::Media);
            }
        }
        self.refresh();
    }
}

/// Pictures Windows ships with, which stand in for the user's own files.
fn demo_pictures(count: usize) -> Vec<String> {
    let folders = [
        r"C:\Windows\Web\Wallpaper\Windows",
        r"C:\Windows\Web\Screen",
        r"C:\Windows\Web\4K\Wallpaper\Windows",
    ];
    let mut pictures: Vec<String> = folders
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .filter_map(|entry| {
            entry
                .ok()
                .map(|entry| entry.path().to_string_lossy().into_owned())
        })
        .filter(|path| island_core::files::is_image(path))
        .collect();
    pictures.truncate(count);
    pictures
}

fn demo_track(title: &str, playing: bool, now: Millis) -> MediaSnapshot {
    MediaSnapshot {
        new_position: true,
        shuffle: Some(true),
        repeat: Some(RepeatMode::Off),
        title: title.to_owned(),
        artist: t("Artist", "Sanat\u{e7}\u{131}").to_owned(),
        playing,
        position_ms: 42_000,
        duration_ms: 201_000,
        rate: 1.0,
        sampled_at: now,
        can_seek: false,
        artwork: None,
        is_music: true,
        can_previous: true,
        can_next: true,
    }
}

/// An optional feature that fails to start is logged, not fatal: a machine
/// without Bluetooth should still get everything else.
fn optional<T>(name: &str, started: Result<T>) -> Option<T> {
    started
        .map_err(|error| eprintln!("{name} unavailable: {error}"))
        .ok()
}

fn argument_after(flag: &str) -> Option<String> {
    std::env::args()
        .skip_while(|argument| argument != flag)
        .nth(1)
}

fn monitor_count() -> u32 {
    unsafe { GetSystemMetrics(SM_CMONITORS) as u32 }
}

fn filetime_u64(time: FILETIME) -> u64 {
    ((time.dwHighDateTime as u64) << 32) | (time.dwLowDateTime as u64)
}

fn read_cpu_times() -> Option<(u64, u64, u64)> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? };
    Some((filetime_u64(idle), filetime_u64(kernel), filetime_u64(user)))
}

fn read_memory_percent() -> Option<u8> {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut status).ok()? };
    memory_percent(status.ullTotalPhys, status.ullAvailPhys)
}

fn stored_notices_off() -> Vec<String> {
    config::read_notices_off(&config_store::text().unwrap_or_default())
}

fn stored_windows_notifications() -> bool {
    config_store::text().is_some_and(|text| {
        island_core::settings::Settings::read(&text)
            .notifications
            .windows_notifications()
    })
}

/// Nobody has chosen yet whether Windows notifications show, so they do, and
/// Windows has to be asked for them once.
fn windows_notifications_by_default(text: Option<&str>, test_copy: bool) -> bool {
    !test_copy
        && text.is_some_and(|text| config::read_value(text, "windows_notifications").is_none())
}

fn stored_monitor() -> Option<String> {
    config_store::text().and_then(|text| config::read_value(&text, "monitor"))
}

fn stored_focus_hides_notifications() -> bool {
    config_store::text()
        .and_then(|text| config::read_value(&text, "focus_hides_notifications"))
        .as_deref()
        != Some("off")
}

fn stored_muted_apps() -> Vec<String> {
    stored_app_list("muted_apps")
}

fn stored_high_priority_apps() -> Vec<String> {
    stored_app_list("high_priority_apps")
}

fn stored_private_apps() -> Vec<String> {
    stored_app_list("private_apps")
}

fn stored_app_list(key: &str) -> Vec<String> {
    config_store::text()
        .and_then(|text| config::read_value(&text, key))
        .map_or_else(Vec::new, |value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect()
        })
}

/// Tests ask for the notch directly, which leaves the user's choice alone.
fn stored_style() -> IslandStyle {
    if std::env::args().any(|a| a == "--notch") {
        return IslandStyle::Notch;
    }
    config_store::text()
        .and_then(|text| config::read_island_style(&text))
        .unwrap_or_default()
}

fn transparency_allowed() -> bool {
    allows_glass(
        tray::transparency_is_on(),
        accessibility::is_high_contrast(),
    )
}

fn allows_glass(transparency: bool, high_contrast: bool) -> bool {
    transparency && !high_contrast
}

fn stored_material() -> Material {
    config_store::text()
        .and_then(|text| config::read_material(&text))
        .unwrap_or_default()
}

fn stored_preferences() -> island_core::presentation::PresentationPreferences {
    config_store::text().map_or_else(Default::default, |text| presentation_for_config(&text))
}

fn presentation_for_config(text: &str) -> island_core::presentation::PresentationPreferences {
    use island_core::migration::{CriticalKey, MigrationError, MigrationOutcome};
    use island_core::settings::Settings;
    let without_density =
        || Settings::read(&config::remove_settings(text, &["ui_density"])).presentation();
    match settings::classify_ignoring_unsupported(text) {
        Ok(MigrationOutcome::Prepared { .. }) => Settings::read(text).presentation(),
        Ok(MigrationOutcome::AlreadyCurrent | MigrationOutcome::Future { .. }) => without_density(),
        // The presentation keys or the schema version that scopes the legacy
        // fallback are themselves in doubt.
        Err(
            MigrationError::DuplicateCriticalKey(
                CriticalKey::ConfigVersion
                | CriticalKey::UiDensity
                | CriticalKey::IndicatorStyle
                | CriticalKey::MediaLayout,
            )
            | MigrationError::MalformedCriticalSetting(
                CriticalKey::ConfigVersion
                | CriticalKey::UiDensity
                | CriticalKey::IndicatorStyle
                | CriticalKey::MediaLayout,
            )
            | MigrationError::InvalidModernValue(
                CriticalKey::ConfigVersion
                | CriticalKey::UiDensity
                | CriticalKey::IndicatorStyle
                | CriticalKey::MediaLayout,
            )
            | MigrationError::InvalidLegacyValue
            | MigrationError::InvalidSchemaVersion,
        ) => Default::default(),
        // Unsupported lines are stripped before the classification retry.
        Err(MigrationError::UnsupportedFormat { .. }) => without_density(),
        // Size and output failures retain the default presentation.
        Err(
            MigrationError::OutputTooLarge
            | MigrationError::InvalidOutput
            | MigrationError::InputTooLarge,
        ) => Default::default(),
    }
}

fn stored_sound_wave() -> bool {
    config_store::text().is_none_or(|text| {
        island_core::settings::Settings::read(&text)
            .music
            .sound_wave()
    })
}

fn stored_album_artwork_color() -> bool {
    config_store::text().is_some_and(|text| {
        island_core::settings::Settings::read(&text)
            .music
            .album_artwork_color()
    })
}

fn stored_airpods_ear_pause() -> bool {
    config_store::text().is_none_or(|text| {
        island_core::settings::Settings::read(&text)
            .music
            .airpods_ear_pause()
    })
}

fn stored_reduced_motion() -> bool {
    config_store::text().is_some_and(|text| {
        island_core::settings::Settings::read(&text)
            .appearance
            .reduced_motion()
    })
}

fn stored_suppress_native_toast() -> bool {
    config_store::text().is_some_and(|text| {
        island_core::settings::Settings::read(&text)
            .notifications
            .suppress_native_toast()
    })
}

fn stored_language() -> island_core::settings::Language {
    let text = config_store::text().unwrap_or_default();
    island_core::settings::Settings::read(&text)
        .general
        .language_or(crate::platform::locale::system_language())
}

fn stored_visible_idle() -> bool {
    config_store::text().is_some_and(|text| {
        island_core::settings::Settings::read(&text)
            .appearance
            .visible_idle()
    })
}

fn stored_fullscreen_levels() -> bool {
    let text = config_store::text().unwrap_or_default();
    island_core::settings::Settings::read(&text)
        .indicators
        .fullscreen_levels()
}

fn stored_suppress_native_osd() -> bool {
    let text = config_store::text().unwrap_or_default();
    island_core::settings::Settings::read(&text)
        .indicators
        .suppress_native_osd()
}

fn stored_settings_theme() -> island_core::settings::SettingsTheme {
    config_store::text().map_or_else(island_core::settings::SettingsTheme::default, |text| {
        island_core::settings::Settings::read(&text)
            .appearance
            .settings_theme()
    })
}

fn settings_window_state_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(
        std::path::PathBuf::from(base)
            .join("Islora")
            .join("settings_window.txt"),
    )
}

fn load_settings_window_state() -> (Option<Page>, Option<island_core::settings::WindowBounds>) {
    let Some(path) = settings_window_state_path() else {
        return (None, None);
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return (None, None);
    };
    let mut page = None;
    let mut x = None;
    let mut y = None;
    let mut width = None;
    let mut height = None;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            let v = v.trim();
            match k.trim() {
                "page" => page = Page::from_id(v),
                "x" => x = v.parse::<i32>().ok(),
                "y" => y = v.parse::<i32>().ok(),
                "width" => width = v.parse::<i32>().ok(),
                "height" => height = v.parse::<i32>().ok(),
                _ => {}
            }
        }
    }
    let bounds = match (x, y, width, height) {
        (Some(x), Some(y), Some(width), Some(height)) if width > 0 && height > 0 => {
            Some(island_core::settings::WindowBounds {
                x,
                y,
                width,
                height,
            })
        }
        _ => None,
    };
    (page, bounds)
}

fn save_settings_window_state(page: Page, bounds: Option<island_core::settings::WindowBounds>) {
    if std::env::args().any(|a| a == "--settings-offscreen") {
        return;
    }
    let Some(path) = settings_window_state_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut out = format!("page={}\n", page.id());
    if let Some(b) = bounds {
        out.push_str(&format!(
            "x={}\ny={}\nwidth={}\nheight={}\n",
            b.x, b.y, b.width, b.height
        ));
    }
    let _ = std::fs::write(path, out);
}

fn stored_quick_timeout() -> u64 {
    config_store::text().map_or(8, |text| {
        island_core::settings::Settings::read(&text)
            .quick_controls
            .timeout_seconds()
    })
}

fn stored_general() -> island_core::settings::General {
    config_store::text().map_or_else(Default::default, |text| {
        island_core::settings::Settings::read(&text).general
    })
}

/// Without the settings text an `update_check = "off"` cannot be seen, so then
/// nothing is checked. A new install has the text: it is written at first start,
/// and on by default.
fn automatic_checks_allowed(text: Option<&str>) -> bool {
    text.is_some_and(|text| {
        island_core::settings::Settings::read(text)
            .general
            .update_check()
    })
}

fn stored_update_check() -> bool {
    stored_general().update_check()
}

fn stored_wave_style() -> WaveStyle {
    config_store::text().map_or(WaveStyle::Normal, |text| {
        island_core::settings::Settings::read(&text)
            .music
            .wave_style()
    })
}

fn stored_wave_shape() -> WaveShape {
    config_store::text().map_or_else(WaveShape::default, |text| {
        island_core::settings::Settings::read(&text)
            .music
            .wave_shape()
    })
}

fn stored_liquid_look() -> LiquidLook {
    config_store::text().map_or_else(LiquidLook::default, |text| {
        island_core::settings::Settings::read(&text)
            .appearance
            .liquid_look()
    })
}

fn stored_wave_pattern() -> WavePattern {
    config_store::text().map_or_else(WavePattern::default, |text| {
        island_core::settings::Settings::read(&text)
            .music
            .wave_pattern()
    })
}

fn selected_wave_motion(enabled: bool, saver: bool, force_still: bool) -> WaveMotion {
    use island_core::settings::{RuntimeContext, Settings, WaveBehavior};
    let mut settings = Settings::default();
    settings.music.sound_wave = Some(enabled);
    match settings
        .wave(RuntimeContext {
            energy_saver: saver,
            force_wave_still: force_still,
            ..Default::default()
        })
        .value
    {
        WaveBehavior::Still => WaveMotion::Still,
        WaveBehavior::Animated => WaveMotion::Always,
        WaveBehavior::Hidden => WaveMotion::Hidden,
    }
}

fn ask_running_copy_for_settings() {
    let Some(running) = window::find_running() else {
        return;
    };
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(running, Some(&mut process));
        // Only the app in front may bring another to the front.
        let _ = AllowSetForegroundWindow(process);
        let _ = PostMessageW(Some(running), MSG_OPEN_SETTINGS, WPARAM(0), LPARAM(0));
    }
}

#[derive(Debug, PartialEq, Eq)]
enum NetworkChange {
    None,
    NewCode,
    Offline,
}

fn network_change(current: Option<Ipv4Addr>, available: Option<Ipv4Addr>) -> NetworkChange {
    match available {
        _ if current == available => NetworkChange::None,
        Some(_) => NetworkChange::NewCode,
        None => NetworkChange::Offline,
    }
}

fn connection_failed(lang: Language) -> &'static str {
    tf(
        lang,
        "Couldn't open the connection",
        "Ba\u{11f}lant\u{131} a\u{e7}\u{131}lamad\u{131}",
    )
}

fn plain_phone_items(files: &[DroppedFile]) -> std::result::Result<Vec<Item>, ListError> {
    if files.len() > MOST_FILES {
        return Err(ListError::TooMany);
    }
    Ok(files
        .iter()
        .map(|file| Item::File {
            path: Path::new(&file.path).components().collect(),
            name: file.name().to_owned(),
            size: file.size,
        })
        .collect())
}

fn listing_error(lang: Language, error: &ListError) -> &str {
    match error {
        ListError::TooMany => tf(lang, "More than 20,000 files", "20.000'den fazla dosya var"),
        ListError::Unreadable(name) => name,
        ListError::Stopped => tf(
            lang,
            "Couldn't list the folder",
            "Klas\u{f6}r listelenemedi",
        ),
    }
}

fn skipped_phone_files(lang: Language, count: usize) -> String {
    format!(
        "{count} {}",
        tf(lang, "files were left out", "dosya atland\u{131}")
    )
}

fn transfer_timeout_detail(lang: Language, sent: usize, count: usize) -> String {
    if sent == 0 {
        tf(
            lang,
            "Nothing was downloaded",
            "Hi\u{e7}bir dosya indirilmedi",
        )
        .into()
    } else {
        format!("{sent}/{count} {}", tf(lang, "sent", "g\u{f6}nderildi"))
    }
}

/// Tests read where the server listens, which nothing prints otherwise.
fn prints_address() -> bool {
    std::env::args().any(|a| a == "--print-address")
}

fn stored_progress_style() -> ProgressStyle {
    config_store::text()
        .map(|text| config::read_progress_style(&text))
        .unwrap_or_default()
}

fn calendar_save_note(lang: Language, error: &std::io::Error) -> &'static str {
    if let Some(mode) = config_store::refused_mode(error) {
        match mode {
            config_store::RefusedMode::ReadOnly => tf(
                lang,
                "The calendar address wasn't saved because the settings file belongs to a newer version of Islora.",
                "Takvim adresi kaydedilmedi: ayar dosyas\u{131} daha yeni bir Islora s\u{fc}r\u{fc}m\u{fc}ne ait.",
            ),
            config_store::RefusedMode::Recovery => tf(
                lang,
                "The calendar address wasn't saved because the settings file needs repair.",
                "Takvim adresi kaydedilmedi: ayar dosyas\u{131} onar\u{131}m bekliyor.",
            ),
            config_store::RefusedMode::NotReady => tf(
                lang,
                "The calendar address wasn't saved because the settings file isn't ready. Try again using 'Reload calendar & settings'.",
                "Takvim adresi kaydedilmedi: ayar dosyas\u{131} \u{15f}u anda haz\u{131}r de\u{11f}il. 'Takvimi ve ayarlar\u{131} yenile' ile yeniden deneyin.",
            ),
        }
    } else if crate::platform::config_commit::is_primary_changed(error) {
        tf(
            lang,
            "The calendar address couldn't be saved because another program changed config.toml.",
            "Takvim adresi kaydedilemedi; config.toml ba\u{15f}ka bir program taraf\u{131}ndan de\u{11f}i\u{15f}tirildi",
        )
    } else {
        tf(
            lang,
            "The calendar address couldn't be saved. Check your file permissions.",
            "Takvim adresi kaydedilemedi; dosya eri\u{15f}imini kontrol edin",
        )
    }
}

fn change_start_mode(
    island: &mut Island,
    mode: StartMode,
    save: impl FnOnce(&str) -> std::io::Result<()>,
) -> Option<std::result::Result<(), settings::SaveFailure>> {
    let previous = island.start_mode();
    if !island.set_start_mode(mode) {
        return None;
    }
    Some(settings::save_with_rollback(
        || save(mode.setting()),
        || {
            island.set_start_mode(previous);
            island.start_mode() == previous
        },
    ))
}

fn is_test_copy() -> bool {
    std::env::args().any(|a| a == "--only-session" || a == "--second-copy")
}

/// Islora starts with Windows unless the user said otherwise once. Copies run
/// by tests and for pictures never touch the real list.
fn start_with_windows_by_default() {
    if is_test_copy() {
        return;
    }
    let result = settings::locked_update(|text, save| {
        autostart_transaction(
            text,
            save,
            true,
            autostart::snapshot,
            autostart::is_on,
            autostart::set,
            autostart::restore,
        )
    });
    if let Err(error) = &result {
        eprintln!("default Windows startup setting skipped: {error}");
        return;
    }
    if autostart_refusal_is_silent(&result) {
        return;
    }
    report_autostart_result(result);
}

fn autostart_refusal_is_silent(result: &std::io::Result<AutostartOutcome>) -> bool {
    matches!(result, Ok(AutostartOutcome::SaveFailed(failure)) if failure.refused.is_some())
}

#[derive(Debug, PartialEq)]
enum AutostartOutcome {
    NoChange,
    SnapshotFailed,
    ApplyFailed(bool),
    SaveFailed(settings::SaveFailure),
    StateUncertain,
}

#[derive(Debug, PartialEq, Eq)]
enum AutostartDecision {
    Keep,
    Rollback,
    MatchDisk(bool),
    Uncertain,
}

fn autostart_after_commit(
    error: &std::io::Error,
    on_disk: Option<&str>,
    target: &str,
    previous: &str,
) -> AutostartDecision {
    if !crate::platform::config_commit::is_commit_unverified(error) {
        return AutostartDecision::Rollback;
    }
    match on_disk {
        Some(actual) if actual == target => AutostartDecision::Keep,
        Some(actual) if actual == previous => AutostartDecision::Rollback,
        other => other
            .and_then(config::read_autostart)
            .map_or(AutostartDecision::Uncertain, AutostartDecision::MatchDisk),
    }
}

fn autostart_transaction(
    text: &str,
    save: &mut dyn FnMut(&str, &str) -> std::io::Result<()>,
    default_only: bool,
    snapshot: impl FnOnce() -> std::io::Result<Option<String>>,
    is_on: impl FnOnce() -> bool,
    mut set: impl FnMut(bool) -> bool,
    restore: impl FnOnce(Option<&str>) -> bool,
) -> std::io::Result<AutostartOutcome> {
    if default_only && !applies_default_autostart(text) {
        return Ok(AutostartOutcome::NoChange);
    }
    let previous = match snapshot() {
        Ok(previous) => previous,
        Err(error) => {
            eprintln!("could not read Windows startup setting: {error}");
            return Ok(AutostartOutcome::SnapshotFailed);
        }
    };
    let on = default_only || !is_on();
    if !set(on) {
        return Ok(AutostartOutcome::ApplyFailed(restore(previous.as_deref())));
    }
    let value = if on { "on" } else { "off" };
    let Err(error) = save("autostart", value) else {
        return Ok(AutostartOutcome::NoChange);
    };
    let decision = if crate::platform::config_commit::is_commit_unverified(&error) {
        // The locked update still holds the writer lock through readback and reconciliation.
        let on_disk = config_store::read_primary().ok();
        let target = config::write_value(text, "autostart", value);
        autostart_after_commit(&error, on_disk.as_deref(), &target, text)
    } else {
        AutostartDecision::Rollback
    };
    Ok(match decision {
        AutostartDecision::Keep => AutostartOutcome::NoChange,
        AutostartDecision::Rollback => {
            eprintln!("settings could not be saved: {error}");
            AutostartOutcome::SaveFailed(settings::SaveFailure::from_error(
                &error,
                restore(previous.as_deref()),
            ))
        }
        AutostartDecision::MatchDisk(disk_on) if disk_on == on || set(disk_on) => {
            AutostartOutcome::NoChange
        }
        AutostartDecision::MatchDisk(_) | AutostartDecision::Uncertain => {
            eprintln!("could not confirm Windows startup setting: {error}");
            AutostartOutcome::StateUncertain
        }
    })
}

fn report_autostart_result(result: std::io::Result<AutostartOutcome>) {
    match result {
        Ok(AutostartOutcome::NoChange) => {}
        Ok(AutostartOutcome::SnapshotFailed) => settings::report_error(t(
            "The Windows startup setting couldn't be read. No changes were made.",
            "Windows ba\u{15f}lang\u{131}\u{e7} ayar\u{131} okunamad\u{131}; de\u{11f}i\u{15f}iklik yap\u{131}lmad\u{131}.",
        )),
        Ok(AutostartOutcome::ApplyFailed(restored)) => settings::report_error(if restored {
            t(
                "The Windows startup setting couldn't be applied. The previous entry was restored.",
                "Windows ba\u{15f}lang\u{131}\u{e7} ayar\u{131} uygulanamad\u{131}; \u{f6}nceki kay\u{131}t geri y\u{fc}klendi.",
            )
        } else {
            t(
                "The Windows startup setting couldn't be applied, and the previous entry couldn't be verified. Check your Windows startup settings.",
                "Windows ba\u{15f}lang\u{131}\u{e7} ayar\u{131} uygulanamad\u{131} ve \u{f6}nceki kay\u{131}t do\u{11f}rulanamad\u{131}. Windows ba\u{15f}lang\u{131}\u{e7} ayarlar\u{131}n\u{131} kontrol edin.",
            )
        }),
        Ok(AutostartOutcome::SaveFailed(restored)) => {
            settings::report_persistence_failure(restored)
        }
        Ok(AutostartOutcome::StateUncertain) => settings::report_error(t(
            "Islora couldn't confirm that its saved preference matches the Windows startup entry. Check your Windows startup settings.",
            "Islora, kay\u{131}tl\u{131} tercihin Windows ba\u{15f}lang\u{131}\u{e7} kayd\u{131}yla e\u{15f}le\u{15f}ti\u{11f}ini do\u{11f}rulayamad\u{131}. Windows ba\u{15f}lang\u{131}\u{e7} ayarlar\u{131}n\u{131} kontrol edin.",
        )),
        Err(error) => {
            eprintln!("could not lock Windows startup setting: {error}");
            settings::report_persistence_failure(settings::SaveFailure::from_error(&error, true));
        }
    }
}

/// The default applies only when no choice is recorded and the choice could
/// be recorded: a file the ordinary writer refuses, including one the added
/// setting would push past the size limit, leaves the registry alone.
fn applies_default_autostart(text: &str) -> bool {
    config::read_autostart(text).is_none()
        && settings::prepared_write(text, "autostart", "on").is_ok()
}

fn stored_task_layout() -> TaskLayout {
    config_store::text()
        .map(|text| config::read_task_layout(&text))
        .unwrap_or_default()
}

fn apply_settings(island: &mut Island) {
    let text = config_store::text().unwrap_or_default();
    island.set_progress_style(config::read_progress_style(&text));
    island.set_task_layout(config::read_task_layout(&text));
    island.set_presets(config::read_presets(&text).unwrap_or(TIMER_PRESETS));
    island.set_track_notices(
        !config::read_notices_off(&text)
            .iter()
            .any(|name| name == "track_change"),
    );
    if let Some(mode) = config::read_start_mode(&text) {
        island.set_start_mode(mode);
    }
}

fn demo_activity(
    kind: Kind,
    (leading, trailing): (&str, &str),
    (title, detail): (&str, &str),
    expires_at: Option<Millis>,
) -> Activity {
    Activity {
        leading: leading.into(),
        trailing: trailing.into(),
        title: title.into(),
        detail: detail.into(),
        expires_at,
        ..Activity::new(kind)
    }
}

fn clock_text() -> ClockText {
    let now = unsafe { GetLocalTime() };
    ClockText {
        time: format!("{:02}:{:02}", now.wHour, now.wMinute),
        date: ics::local_day(unix_now()).unwrap_or_default(),
    }
}

fn quick_context_menu_labels(lang: Language, target: Option<QuickControl>) -> Vec<String> {
    let mut labels = vec![tf(lang, "Islora settings", "Islora ayarlar\u{131}").to_owned()];
    if let Some(control) = target {
        let label = match control {
            QuickControl::Wifi => tf(lang, "Wi-Fi settings", "Wi-Fi ayarlar\u{131}"),
            QuickControl::Bluetooth => tf(lang, "Bluetooth settings", "Bluetooth ayarlar\u{131}"),
            QuickControl::Volume => tf(lang, "Volume control", "Ses kontrol\u{fc}"),
            QuickControl::Brightness => {
                tf(lang, "Brightness control", "Parlakl\u{131}k kontrol\u{fc}")
            }
            QuickControl::Timer => tf(lang, "Timer", "Zamanlay\u{131}c\u{131}"),
            QuickControl::Calendar => tf(lang, "Calendar", "Takvim"),
        };
        labels.push(label.to_owned());
    }
    labels
}

/// The native popup runs its own message loop, so it must not borrow App.
fn quick_context_menu(
    hwnd: HWND,
    target: Option<QuickControl>,
    island_bounds: Option<tray::IslandMenuBounds>,
) -> usize {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            eprintln!("could not create the Quick Controls menu");
            return 0;
        };
        let mut ok = true;
        for (index, label) in quick_context_menu_labels(crate::i18n::current(), target)
            .into_iter()
            .enumerate()
        {
            ok &= AppendMenuW(menu, MF_STRING, index + 1, &HSTRING::from(label)).is_ok();
        }
        let chosen = ok
            .then(|| tray::track_menu(hwnd, menu, tray::MenuPlacement::Island(island_bounds)))
            .flatten();
        let _ = DestroyMenu(menu);
        chosen.unwrap_or_else(|| {
            eprintln!("could not open the Quick Controls menu");
            0
        })
    }
}

unsafe extern "system" fn island_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_KEYDOWN => {
            let key = VIRTUAL_KEY(wparam.0 as u16);
            let repeated = (lparam.0 & (1 << 30)) != 0;
            if repeated && matches!(key, VK_SPACE | VK_RETURN) {
                return LRESULT(0);
            }
            let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
            if with_app(|app| {
                if app.island.quick_controls().is_some() {
                    app.on_quick_controls_key(key, shift);
                    true
                } else {
                    false
                }
            }) == Some(true)
            {
                return LRESULT(0);
            }
        }
        WM_KILLFOCUS => unsafe {
            let _ = PostMessageW(Some(hwnd), MSG_QUICK_FOCUS_LOST, WPARAM(0), LPARAM(0));
        },
        MSG_QUICK_FOCUS_LOST => {
            with_app(|app| {
                if app.quick_previous_window.is_some()
                    && app
                        .island
                        .quick_controls()
                        .is_some_and(|controls| !controls.is_interacting())
                    && unsafe { GetForegroundWindow() } != hwnd
                {
                    app.island.close_views();
                    app.refresh();
                }
            });
        }
        WM_LBUTTONDOWN => {
            let (x, y) = pointer_position(lparam);
            with_app(|app| app.on_button_down(x, y));
        }
        WM_LBUTTONUP => {
            let (x, _) = pointer_position(lparam);
            with_app(|app| app.on_button_up(x));
        }
        WM_RBUTTONDOWN => {
            let island_bounds = with_app(|app| app.visible_island_bounds()).flatten();
            let (x, y) = pointer_position(lparam);
            let quick = with_app(|app| {
                let (x, y) = app.to_expanded_pill(x, y);
                let now = app.now();
                let controls = app.island.quick_controls_mut()?;
                let target = if controls.page == QuickPage::Main {
                    match QuickTarget::at(x, y) {
                        Some(QuickTarget::Control(control)) => Some(control),
                        _ => None,
                    }
                } else {
                    None
                };
                controls.set_interacting(true, now);
                Some(target)
            })
            .flatten();
            if let Some(target) = quick {
                if matches!(target, Some(QuickControl::Wifi | QuickControl::Bluetooth)) {
                    with_app(|app| {
                        let now = app.now();
                        if let Some(controls) = app.island.quick_controls_mut() {
                            controls.set_interacting(false, now);
                        }
                    });
                    match target {
                        Some(QuickControl::Wifi) => shell::open("ms-settings:network-wifi"),
                        Some(QuickControl::Bluetooth) => shell::open("ms-settings:bluetooth"),
                        _ => {}
                    }
                    return LRESULT(0);
                }
                let selected = quick_context_menu(hwnd, target, island_bounds);
                with_app(|app| {
                    app.restore_pending_raise();
                    let now = app.now();
                    if let Some(controls) = app.island.quick_controls_mut() {
                        controls.set_interacting(false, now);
                    }
                    if selected == 0 && unsafe { GetForegroundWindow() } != hwnd {
                        app.island.close_views();
                        app.refresh();
                        return;
                    }
                    match selected {
                        1 => {
                            app.island.close_views();
                            app.refresh();
                            app.open_settings();
                        }
                        2 => {
                            if let Some(control) = target {
                                let bounds = control.bounds();
                                app.on_quick_controls_click(
                                    bounds.x + bounds.width / 2.0,
                                    bounds.y + bounds.height / 2.0,
                                    now,
                                );
                            }
                        }
                        _ => app.refresh(),
                    }
                });
            } else {
                let mute_offer = with_app(|app| {
                    app.active_notification
                        .as_ref()
                        .filter(|_| app.shown_notification)
                        .map(|notice| notice.app_id.clone())
                })
                .flatten();
                open_tray_menu(hwnd, mute_offer, tray::MenuPlacement::Island(island_bounds));
            }
        }
        WM_CAPTURECHANGED => {
            with_app(App::on_capture_lost);
        }
        WM_CANCELMODE => {
            with_app(App::release_drop_press);
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_MOUSEMOVE => {
            let (x, y) = pointer_position(lparam);
            if let Some(Some(paths)) = with_app(|app| app.on_pointer_moved(x, y)) {
                // The drag runs its own loop, during which the app must be free
                // to answer the messages that arrive.
                if let Err(error) = shell::drag_out(hwnd, &paths) {
                    eprintln!("drag out failed: {error}");
                }
                with_app(App::after_drag_out);
            }
        }
        WM_MOUSELEAVE => {
            with_app(App::on_pointer_left);
        }
        MSG_SHARING => {
            if with_app(App::on_sharing).is_none() {
                unsafe {
                    SetTimer(
                        Some(hwnd),
                        TIMER_SHARING_RESULT,
                        PHONE_RESULT_RETRY_MS,
                        None,
                    )
                };
            }
        }
        MSG_LISTED => {
            if with_app(App::on_listed).is_none() {
                unsafe { SetTimer(Some(hwnd), TIMER_LISTED_RESULT, PHONE_RESULT_RETRY_MS, None) };
            }
        }
        MSG_IMAGING => {
            with_app(App::on_imaging);
        }
        MSG_DIRECT => {
            if with_app(App::on_direct).is_none() {
                unsafe { SetTimer(Some(hwnd), TIMER_DIRECT_RESULT, PHONE_RESULT_RETRY_MS, None) };
            }
        }
        MSG_FIREWALL => {
            if with_app(|app| app.on_firewall(wparam, lparam)).is_none() {
                // The answer is lost, so the firewall is looked at once more.
                unsafe {
                    SetTimer(
                        Some(hwnd),
                        TIMER_FIREWALL_AGAIN,
                        PHONE_RESULT_RETRY_MS,
                        None,
                    )
                };
            }
        }
        MSG_NETWORK_CHANGED => {
            if with_app(App::on_network_changed).is_none() {
                unsafe {
                    SetTimer(
                        Some(hwnd),
                        TIMER_NETWORK_RESULT,
                        PHONE_RESULT_RETRY_MS,
                        None,
                    )
                };
            }
        }
        WM_TIMER => {
            with_app(|app| app.on_timer(wparam.0));
        }
        WM_HOTKEY => {
            with_app(App::on_summon);
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            with_app(App::on_display_changed);
        }
        WM_POWERBROADCAST => {
            if wparam.0 as u32 == PBT_APMRESUMEAUTOMATIC {
                with_app(App::on_resume);
            } else if let Some(on) = fullscreen::display_state(wparam, lparam) {
                with_app(|app| app.on_display(on));
            } else if let Some(event) = power::decode(wparam, lparam) {
                with_app(|app| app.on_power(event));
            }
        }
        WM_WTSSESSION_CHANGE => {
            if let Some(locked) = fullscreen::session_locked(wparam) {
                with_app(|app| app.set_suppressed(Suppression::SessionLocked, locked));
            }
        }
        MSG_APPBAR if wparam.0 as u32 == ABN_FULLSCREENAPP => {
            with_app(|app| app.on_fullscreen(lparam.0 != 0));
        }
        MSG_FRONT_CHANGED => {
            with_app(App::on_front_changed);
        }
        MSG_OPEN_SETTINGS => {
            with_app(App::open_settings);
        }
        MSG_SETTINGS_CLOSED => {
            with_app(|app| app.settings = None);
        }
        MSG_MEDIA => {
            with_app(App::on_media);
        }
        render::MSG_LIQUID => {
            with_app(|app| match lparam.0 {
                render::RESTING => app.renderer.liquid_rests(wparam.0),
                render::ARRIVING => {
                    if let Err(error) = app.renderer.liquid_arrives(wparam.0) {
                        eprintln!("content did not follow its glass: {error}");
                    }
                }
                _ => app.on_liquid_stopped(wparam.0),
            });
        }
        update::MSG_UPDATE => {
            // A result must not be lost, or the settings stay on "Checking".
            if with_app(App::on_update).is_none() {
                unsafe { SetTimer(Some(hwnd), TIMER_UPDATE_RESULT, UPDATE_RETRY_MS, None) };
            }
        }
        MSG_AGENTS => {
            // The list waits in its channel, so a busy App only puts it off.
            if with_app(App::on_agents).is_none() {
                unsafe { SetTimer(Some(hwnd), TIMER_AGENTS_RESULT, UPDATE_RETRY_MS, None) };
            }
        }
        MSG_NOTIFICATIONS => {
            with_app(App::on_notifications);
        }
        MSG_QUICK_RADIOS => {
            with_app(App::on_quick_radios);
        }
        WM_MOVE => unsafe {
            // Placement can send this while App is borrowed and still moving the window.
            let _ = PostMessageW(Some(hwnd), MSG_QUICK_BRIGHTNESS, WPARAM(0), LPARAM(0));
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        },
        MSG_QUICK_BRIGHTNESS => {
            with_app(App::on_quick_brightness);
        }
        MSG_INDICATOR => {
            with_app(App::on_indicators);
        }
        MSG_EAR_CHANGED => {
            with_app(App::on_ear);
        }
        MSG_CALENDAR => {
            with_app(App::on_calendar);
        }
        MSG_FOCUS => {
            with_app(App::on_focus);
        }
        MSG_FOCUS_REFUSED => {
            with_app(|app| app.on_focus_refused(wparam.0 as Millis));
        }
        MSG_CLOCK_TIMERS => {
            with_app(App::on_clock_timers);
        }
        MSG_CAMERA => {
            with_app(App::on_camera);
        }
        WM_DEVICECHANGE => {
            with_app(|app| app.on_device_change(wparam, lparam));
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_TIMECHANGE => {
            with_app(App::on_time_changed);
        }
        MSG_AUDIO_DEVICE => {
            with_app(|app| app.on_audio_device_changed(wparam.0));
        }
        WM_INPUT => {
            match keys::key_event(lparam) {
                Some(KeyEvent::Lock(indicator)) => {
                    with_app(|app| app.show_indicator(indicator));
                }
                Some(KeyEvent::LanguageKey) => {
                    with_app(|app| app.set_timer(TIMER_LANGUAGE, LANGUAGE_SETTLE_MS));
                }
                Some(KeyEvent::ScreenClip) => {
                    with_app(|app| app.copies.clip_started(app.now()));
                }
                None => {}
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_CLIPBOARDUPDATE => {
            with_app(App::on_clipboard);
        }
        MSG_WINDOW_DRAG => {
            with_app(|app| app.set_suppressed(Suppression::WindowDrag, wparam.0 != 0));
        }
        MSG_TRAY if matches!(lparam.0 as u32, WM_RBUTTONUP | WM_LBUTTONUP) => {
            open_tray_menu(hwnd, None, tray::MenuPlacement::Tray);
        }
        WM_SETTINGCHANGE => {
            if tray::is_theme_change(lparam)
                || accessibility::is_accessibility_change(wparam, lparam)
            {
                with_app(|app| {
                    if let Some(tray) = &mut app.tray {
                        tray.follow_theme();
                    }
                    app.renderer.painter().set_text_scale(
                        accessibility::text_scale_factor()
                            .clamp(1.0, accessibility::ISLAND_MAX_TEXT_SCALE),
                    );
                    app.renderer.invalidate_layout();
                    app.apply_material();
                    app.refresh();
                    if let Some(page) = app.settings.as_ref().map(|w| w.state().page) {
                        let state = app.settings_state(page);
                        if let Some(window) = &mut app.settings {
                            window.update(state);
                        }
                    }
                });
            }
        }
        WM_SYSCOLORCHANGE => {
            with_app(|app| {
                if let Some(tray) = &mut app.tray {
                    tray.follow_theme();
                }
                app.renderer.invalidate_layout();
                app.apply_material();
                app.refresh();
                if let Some(page) = app.settings.as_ref().map(|w| w.state().page) {
                    let state = app.settings_state(page);
                    if let Some(window) = &mut app.settings {
                        window.update(state);
                    }
                }
            });
        }
        WM_GETOBJECT => {
            if let Some(Some(result)) = with_app(|app| app.island_uia.on_get_object(wparam, lparam))
            {
                return result;
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        MSG_UIA_INVOKE => {
            with_app(|app| app.on_island_uia_invoke(wparam.0 as i32));
        }
        uia::MSG_UIA_SET_VALUE => {
            with_app(|app| app.on_island_uia_set_value(wparam.0 as i32, lparam.0));
        }
        // The session is ending: the process may go as soon as this returns,
        // without the message loop ever finishing.
        WM_ENDSESSION if wparam.0 != 0 => update_install::close_for_exit(),
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
        }
        _ if msg != 0 && msg == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            with_app(|app| {
                if let Some(tray) = &mut app.tray {
                    tray.restore();
                } else {
                    app.tray = optional("system tray", Tray::add(app.island_window));
                }
                if let Some(presence) = &app.presence {
                    presence.reregister_appbar();
                } else {
                    app.presence =
                        optional("fullscreen presence", Presence::start(app.island_window));
                }
            });
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

unsafe extern "system" fn settings_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        // Painted in full each time, which an erased background would only flash.
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT if with_app(App::paint_settings) == Some(true) => return LRESULT(0),
        WM_MOUSEMOVE => {
            let (x, y) = pointer_position(lparam);
            with_app(|app| {
                let changed = app
                    .settings
                    .as_mut()
                    .and_then(|window| window.on_pointer(x, y));
                if let Some(hovered) = changed {
                    app.on_settings_hover(hovered);
                }
            });
        }
        WM_MOUSELEAVE => {
            with_app(|app| {
                let left = app
                    .settings
                    .as_mut()
                    .is_some_and(SettingsWindow::on_pointer_left);
                if left {
                    app.on_settings_hover(None);
                }
            });
        }
        WM_LBUTTONDOWN => {
            let (x, y) = pointer_position(lparam);
            with_app(|app| {
                if let Some(window) = &mut app.settings {
                    window.take_focus();
                    window.grab_scroll_bar(x, y);
                }
            });
        }
        WM_LBUTTONUP => {
            let (x, y) = pointer_position(lparam);
            with_app(|app| {
                let dragged = app
                    .settings
                    .as_mut()
                    .is_some_and(SettingsWindow::release_scroll_bar);
                if !dragged {
                    app.on_settings_click(x, y);
                }
            });
        }
        WM_CAPTURECHANGED => {
            with_app(|app| app.settings.as_mut().map(SettingsWindow::lose_scroll_bar));
        }
        WM_MOUSEWHEEL => {
            let turned = (wparam.0 >> 16) as i16;
            with_app(|app| {
                let changed = app
                    .settings
                    .as_mut()
                    .and_then(|window| window.on_wheel(turned));
                if let Some(hovered) = changed {
                    app.on_settings_hover(hovered);
                }
            });
            return LRESULT(0);
        }
        WM_COMMAND => {
            let control_id = wparam.0 & 0xFFFF;
            let notify = ((wparam.0 >> 16) & 0xFFFF) as u32;
            if control_id == settings_window::SEARCH_CONTROL_ID && notify == EN_CHANGE {
                with_app(App::on_settings_search_changed);
            } else if notify == EN_SETFOCUS {
                if control_id == settings_window::SEARCH_CONTROL_ID {
                    with_app(|app| {
                        app.settings
                            .as_mut()
                            .map(|w| w.on_edit_focus(crate::settings_view::Focus::Search))
                    });
                } else if control_id == settings_window::ADDRESS_CONTROL_ID {
                    with_app(|app| {
                        app.settings
                            .as_mut()
                            .map(|w| w.on_edit_focus(crate::settings_view::Focus::Address))
                    });
                }
            }
        }
        WM_CTLCOLOREDIT => {
            let dc = HDC(wparam.0 as _);
            if let Some(Some(brush)) =
                with_app(|app| app.settings.as_ref().map(|window| window.color_field(dc)))
            {
                return brush;
            }
        }
        WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => {
            let repeated = (lparam.0 & (1 << 30)) != 0;
            if !repeated && with_app(App::on_settings_escape) != Some(false) {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
        }
        WM_KEYDOWN => {
            let key = VIRTUAL_KEY(wparam.0 as u16);
            let repeated = (lparam.0 & (1 << 30)) != 0;
            if repeated && matches!(key, VK_SPACE | VK_RETURN) {
                return LRESULT(0);
            }
            let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
            with_app(|app| app.on_settings_key(key, shift));
            return LRESULT(0);
        }
        WM_SETCURSOR if (lparam.0 & 0xFFFF) as u32 == HTCLIENT && wparam.0 == hwnd.0 as usize => {
            let on_control = with_app(|app| {
                app.settings
                    .as_ref()
                    .is_some_and(SettingsWindow::pointer_on_control)
            });
            if on_control == Some(true) {
                unsafe { SetCursor(LoadCursorW(None, IDC_HAND).ok()) };
                return LRESULT(1);
            }
        }
        WM_GETMINMAXINFO => {
            if lparam.0 != 0 {
                let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                with_app(|app| {
                    app.settings
                        .as_ref()
                        .map(|window| window.on_get_min_max_info(info))
                });
                return LRESULT(0);
            }
        }
        WM_SIZE => {
            let width = (lparam.0 & 0xFFFF) as u32;
            let height = ((lparam.0 >> 16) & 0xFFFF) as u32;
            with_app(|app| {
                app.settings
                    .as_mut()
                    .map(|window| window.on_size(width, height))
            });
            return LRESULT(0);
        }
        WM_MOVE => {
            with_app(|app| app.settings.as_ref().map(SettingsWindow::on_move));
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let dpi = (wparam.0 & 0xFFFF) as u32;
            let suggested = unsafe { *(lparam.0 as *const RECT) };
            with_app(|app| {
                app.settings
                    .as_mut()
                    .map(|window| window.on_dpi_changed(dpi, &suggested))
            });
        }
        WM_TIMER => {
            with_app(|app| app.settings.as_mut().map(SettingsWindow::on_timer));
            return LRESULT(0);
        }
        WM_GETOBJECT => {
            if let Some(Some(result)) = with_app(|app| {
                app.settings
                    .as_ref()
                    .and_then(|window| window.on_get_object(wparam, lparam))
            }) {
                return result;
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        MSG_UIA_INVOKE => {
            let action = with_app(|app| {
                app.settings
                    .as_ref()
                    .and_then(|window| window.action_for_uia_id(wparam.0 as i32))
            })
            .flatten();
            if let Some(action) = action {
                with_app(|app| app.on_settings_action(action));
            }
        }
        WM_DESTROY => {
            with_app(|app| {
                app.restore_settings_preview_visuals();
                app.confirm_action = None;
                app.escape_warned_calendar = false;
                app.search_query.clear();
                app.pending_import = None;
                app.backup_note = None;
                if let Some(window) = &app.settings {
                    app.last_settings_page = window.state().page;
                    if let Some(bounds) = window.window_bounds() {
                        app.last_settings_bounds = Some(bounds);
                    }
                    save_settings_window_state(app.last_settings_page, app.last_settings_bounds);
                }
            });
            settings_window::notify_closed();
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn take_pending_raise(raise_pending: &mut bool, menu_open: bool) -> bool {
    !menu_open && std::mem::take(raise_pending)
}

/// Whether a mouse button is down or was pressed since this was last asked.
fn button_pressed() -> bool {
    // Every button is asked, so that none is left for the next time.
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
        .map(|button| unsafe { GetAsyncKeyState(button.0 as i32) } != 0)
        .contains(&true)
}

fn pointer_position(lparam: LPARAM) -> (i32, i32) {
    (lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32)
}

fn open_tray_menu(hwnd: HWND, mute_offer: Option<String>, placement: tray::MenuPlacement) {
    let new_version = with_app(|app| app.offered_update()).flatten();
    let command = tray::show_menu(hwnd, mute_offer, new_version, placement);
    with_app(App::restore_pending_raise);
    match command {
        Some(Command::MuteApp(app_id)) => {
            with_app(|app| app.mute_app(&app_id));
        }
        Some(Command::OpenSettings) => {
            with_app(App::open_settings);
        }
        Some(Command::ReceiveFromPhone) => {
            if with_app(App::can_start_phone_receive) == Some(true)
                && let Some(folder) = crate::platform::file_dialog::pick_receive_folder(hwnd)
            {
                with_app(|app| app.start_phone_receive(folder));
            }
        }
        Some(Command::Update) => {
            with_app(App::show_offered_update);
        }
        Some(Command::ReleaseNotes) => tray::open_release_notes(),
        Some(Command::Quit) => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        None => {}
    }
}

unsafe extern "system" fn edge_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            with_app(App::on_edge_pointer);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn calendar_address() -> Option<String> {
    config_store::text().and_then(|text| config::read_value(&text, "calendar_ics_url"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_waiting_send_tracks_the_computers_network() {
        let home = Ipv4Addr::new(192, 168, 1, 4);
        let other = Ipv4Addr::new(192, 168, 2, 4);
        assert_eq!(network_change(Some(home), Some(home)), NetworkChange::None);
        assert_eq!(
            network_change(Some(home), Some(other)),
            NetworkChange::NewCode
        );
        assert_eq!(network_change(Some(home), None), NetworkChange::Offline);
        assert_eq!(network_change(None, None), NetworkChange::None);
        assert_eq!(network_change(None, Some(home)), NetworkChange::NewCode);
    }

    #[test]
    fn transfer_notices_are_localized() {
        for (lang, none, some, skipped, too_many, listing_failed) in [
            (
                Language::English,
                "Nothing was downloaded",
                "1/3 sent",
                "2 files were left out",
                "More than 20,000 files",
                "Couldn't list the folder",
            ),
            (
                Language::Turkish,
                "Hi\u{e7}bir dosya indirilmedi",
                "1/3 g\u{f6}nderildi",
                "2 dosya atland\u{131}",
                "20.000'den fazla dosya var",
                "Klas\u{f6}r listelenemedi",
            ),
        ] {
            assert_eq!(transfer_timeout_detail(lang, 0, 3), none);
            assert_eq!(transfer_timeout_detail(lang, 1, 3), some);
            assert_eq!(skipped_phone_files(lang, 2), skipped);
            assert_eq!(listing_error(lang, &ListError::TooMany), too_many);
            assert_eq!(listing_error(lang, &ListError::Stopped), listing_failed);
        }
    }

    #[test]
    fn plain_phone_drop_enforces_the_file_limit() {
        let files = vec![
            DroppedFile {
                path: "a.txt".into(),
                size: 1,
                is_folder: false
            };
            MOST_FILES + 1
        ];
        assert_eq!(
            plain_phone_items(&files[..MOST_FILES]).unwrap().len(),
            MOST_FILES
        );
        assert!(matches!(plain_phone_items(&files), Err(ListError::TooMany)));
    }

    #[test]
    fn unreadable_phone_folder_uses_its_name_as_detail() {
        let error = ListError::Unreadable("Docs".into());
        assert_eq!(listing_error(Language::English, &error), "Docs");
        assert_eq!(listing_error(Language::Turkish, &error), "Docs");
    }

    #[test]
    fn liquid_press_uses_the_existing_button_targets() {
        use island_core::layout::{HOME_SHORTCUT_X, HOME_SHORTCUT_Y, MEDIA_BUTTON_Y, TIMER_RING_Y};

        let media = demo_track("Track", true, 0);
        let at = |view, x, y| drop_button_at(Some(view), Material::Liquid, false, (x, y));
        for button in MediaButton::ALL {
            assert_eq!(
                at(
                    DropButtons::Media(&media),
                    button.center_x(),
                    MEDIA_BUTTON_Y
                ),
                Some(DropButton::Media(button))
            );
        }
        for button in TimerButton::ALL {
            assert_eq!(
                at(DropButtons::Timer, button.center_x(), TIMER_RING_Y),
                Some(DropButton::Timer(button))
            );
        }
        assert_eq!(
            at(DropButtons::Media(&media), HOME_SHORTCUT_X, HOME_SHORTCUT_Y),
            Some(DropButton::MediaShortcut)
        );
        assert_eq!(
            at(DropButtons::Timer, HOME_SHORTCUT_X, HOME_SHORTCUT_Y),
            Some(DropButton::TimerShortcut)
        );
        for target in QuickTarget::ALL {
            let area = match target {
                QuickTarget::Control(control) => control.bounds(),
                QuickTarget::Privacy => quick_controls::PRIVACY_BOUNDS,
                QuickTarget::Settings => quick_controls::SETTINGS_BOUNDS,
                _ => unreachable!(),
            };
            assert_eq!(
                at(
                    DropButtons::Quick,
                    area.x + area.width / 2.0,
                    area.y + area.height / 2.0
                ),
                Some(DropButton::Quick(target))
            );
        }
        assert_eq!(at(DropButtons::Quick, 0.0, 0.0), None);
    }

    #[test]
    fn unavailable_buttons_and_reduced_motion_do_not_press() {
        use island_core::layout::{MEDIA_BUTTON_Y, TIMER_RING_Y};

        let mut media = demo_track("Track", true, 0);
        media.shuffle = None;
        media.repeat = None;
        media.can_seek = false;
        media.can_previous = false;
        media.can_next = false;
        for button in [
            MediaButton::Shuffle,
            MediaButton::Previous,
            MediaButton::Next,
            MediaButton::Repeat,
        ] {
            assert_eq!(
                drop_button_at(
                    Some(DropButtons::Media(&media)),
                    Material::Liquid,
                    false,
                    (button.center_x(), MEDIA_BUTTON_Y),
                ),
                None
            );
        }
        let point = (TimerButton::Toggle.center_x(), TIMER_RING_Y);
        assert_eq!(
            drop_button_at(Some(DropButtons::Timer), Material::Liquid, true, point),
            None
        );
        assert_eq!(drop_button_at(None, Material::Liquid, false, point), None);
        for material in [Material::Black, Material::Glass] {
            assert_eq!(
                drop_button_at(Some(DropButtons::Timer), material, false, point),
                None
            );
        }
    }

    #[test]
    fn drop_press_waits_for_release_with_a_minimum_and_a_limit() {
        let press = DropPress {
            button: DropButton::Timer(TimerButton::Toggle),
            started: 1_000,
            released: false,
        };
        let view = Some(DropButtons::Timer);
        assert_eq!(press.until(view, 1_399), Some(1_400));
        assert_eq!(press.until(view, 1_400), None);
        let released = DropPress {
            released: true,
            ..press
        };
        assert_eq!(released.until(view, 1_119), Some(1_120));
        assert_eq!(released.until(view, 1_120), None);
        assert_eq!(released.until(view, 1_300), None);
    }

    #[test]
    fn a_focus_session_offers_its_buttons_only_when_it_has_them() {
        for has_controls in [true, false] {
            let frame = Frame {
                presentation: Presentation::Expanded,
                activity: Some(Activity {
                    timer: Some(island_core::activity::TimerView {
                        running: true,
                        has_controls,
                        left: None,
                    }),
                    ..Activity::new(Kind::Focus)
                }),
                secondary: None,
                companion: None,
                home: None,
                panel: None,
                chime: false,
                wake_at: None,
            };
            let press = DropPress {
                button: DropButton::Timer(TimerButton::Toggle),
                started: 1_000,
                released: false,
            };
            let view = DropButtons::in_frame(&frame);
            assert_eq!(view.is_some(), has_controls);
            assert_eq!(press.until(view, 1_010).is_some(), has_controls);
        }
    }

    #[test]
    fn a_press_cannot_follow_the_view_it_opens_or_survive_hiding() {
        let press = DropPress {
            button: DropButton::TimerShortcut,
            started: 1_000,
            released: false,
        };
        assert_eq!(press.until(Some(DropButtons::Timer), 1_010), Some(1_400));
        assert_eq!(press.until(Some(DropButtons::Quick), 1_010), None);
        assert_eq!(press.until(None, 1_010), None);
        let main_press = DropPress {
            button: DropButton::Quick(QuickTarget::Settings),
            ..press
        };
        let mut island = Island::new();
        island.open_quick_controls(1_000, None);
        assert!(
            main_press
                .until(DropButtons::in_frame(&island.frame(1_010)), 1_010)
                .is_some()
        );
        island
            .quick_controls_mut()
            .unwrap()
            .set_page(QuickPage::Volume, 1_010);
        assert_eq!(
            main_press.until(DropButtons::in_frame(&island.frame(1_010)), 1_010),
            None
        );
    }

    use super::*;
    use crate::platform::config_migrate::FallbackReason;

    mod agent_settings {
        use super::*;

        #[test]
        fn a_failed_save_turns_the_switch_back() {
            for before in [false, true] {
                let mut switch = before;
                let mut watch = before;
                let result = save_agent_switch(
                    before,
                    |value| {
                        assert_eq!(value, if before { "off" } else { "on" });
                        Err(std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            "locked",
                        ))
                    },
                    || {
                        switch = !before;
                        watch = !before;
                    },
                );
                assert!(result.is_err());
                assert_eq!((switch, watch), (before, before));
            }
        }

        #[test]
        fn a_missing_source_is_looked_for_again() {
            for wanted in [(true, false), (false, true), (true, true)] {
                assert!(agent_watch_needs_restart(wanted, wanted, true));
                assert!(agent_watch_needs_restart(wanted, (false, false), true));
                assert!(!agent_watch_needs_restart(wanted, wanted, false));
            }
            assert!(!agent_watch_needs_restart(
                (false, false),
                (false, false),
                true
            ));
        }
    }

    #[test]
    fn high_contrast_allows_no_glass() {
        assert!(allows_glass(true, false));
        assert!(!allows_glass(true, true));
        assert!(!allows_glass(false, false));
        assert!(!allows_glass(false, true));
    }

    #[test]
    fn menu_raise_pending_is_consumed_only_after_the_menu_closes() {
        let mut raise_pending = true;
        assert!(!take_pending_raise(&mut raise_pending, true));
        assert!(raise_pending);
        assert!(take_pending_raise(&mut raise_pending, false));
        assert!(!raise_pending);
        assert!(!take_pending_raise(&mut raise_pending, false));
    }

    #[test]
    fn quick_context_menu_labels_are_english_when_english_is_active() {
        let active = Language::English;
        assert_eq!(quick_context_menu_labels(active, None), ["Islora settings"]);
        for (control, expected) in [
            (QuickControl::Wifi, "Wi-Fi settings"),
            (QuickControl::Bluetooth, "Bluetooth settings"),
            (QuickControl::Volume, "Volume control"),
            (QuickControl::Brightness, "Brightness control"),
            (QuickControl::Timer, "Timer"),
            (QuickControl::Calendar, "Calendar"),
        ] {
            assert_eq!(
                quick_context_menu_labels(active, Some(control)),
                ["Islora settings", expected],
            );
        }
    }

    #[test]
    fn stored_native_osd_suppression_defaults_on_without_settings_text() {
        assert!(config_store::text().is_none());
        assert!(stored_suppress_native_osd());
    }

    #[test]
    fn reload_refresh_or_refusal_keeps_current_report() {
        let current = Some(MigrationReport::Fallback(FallbackReason::Busy));
        let refreshed = config_store::ReloadOutcome::Refreshed(config_store::test_snapshot(None));
        let refused = config_store::ReloadOutcome::StillRefused(
            config_store::test_snapshot(None),
            FallbackReason::Busy,
        );
        assert_eq!(report_after_reload(current.clone(), &refreshed), current);
        assert_eq!(report_after_reload(current.clone(), &refused), current);
    }

    #[test]
    fn reload_repair_replaces_report_and_keeps_it_if_snapshot_has_none() {
        let current = Some(MigrationReport::Fallback(FallbackReason::Busy));
        let repaired = config_store::ReloadOutcome::Repaired(config_store::test_snapshot(Some(
            MigrationReport::NotNeeded,
        )));
        assert_eq!(
            report_after_reload(current.clone(), &repaired),
            Some(MigrationReport::NotNeeded)
        );
        assert_eq!(report_after_reload(current.clone(), &repaired), current);
    }

    #[test]
    fn windows_is_asked_for_notifications_once_and_never_by_test_copies() {
        let asks = |text| windows_notifications_by_default(text, false);
        assert!(asks(Some("")));
        assert!(!asks(None));
        assert!(!asks(Some("windows_notifications = \"off\"\n")));
        assert!(!windows_notifications_by_default(Some(""), true));
        // What is written before the question keeps the next start from asking.
        let written = config::write_value("", "windows_notifications", "on");
        assert!(!asks(Some(&written)));
    }

    const AUTOSTART_PREVIOUS: &str = "autostart = \"off\"\n";
    const AUTOSTART_TARGET: &str = "autostart = \"on\"\n";

    fn unverified_autostart_decision(on_disk: Option<&str>) -> AutostartDecision {
        autostart_after_commit(
            &std::io::Error::other(crate::platform::config_commit::CommitUnverified),
            on_disk,
            AUTOSTART_TARGET,
            AUTOSTART_PREVIOUS,
        )
    }

    #[test]
    fn autostart_after_commit_keeps_exact_target() {
        assert_eq!(
            unverified_autostart_decision(Some(AUTOSTART_TARGET)),
            AutostartDecision::Keep
        );
    }

    #[test]
    fn autostart_after_commit_rolls_back_exact_previous_text() {
        assert_eq!(
            unverified_autostart_decision(Some(AUTOSTART_PREVIOUS)),
            AutostartDecision::Rollback
        );
    }

    #[test]
    fn autostart_after_commit_matches_a_known_setting_in_different_text() {
        for (text, on) in [
            ("autostart = \"on\" # edited\n", true),
            ("autostart = \"off\" # edited\n", false),
        ] {
            assert_eq!(
                unverified_autostart_decision(Some(text)),
                AutostartDecision::MatchDisk(on)
            );
        }
    }

    #[test]
    fn autostart_after_commit_is_uncertain_without_a_readable_choice() {
        for on_disk in [None, Some("autostart = \"unknown\"\n")] {
            assert_eq!(
                unverified_autostart_decision(on_disk),
                AutostartDecision::Uncertain
            );
        }
    }

    #[test]
    fn autostart_after_commit_rolls_back_a_definite_failure() {
        assert_eq!(
            autostart_after_commit(
                &std::io::Error::from(std::io::ErrorKind::PermissionDenied),
                Some(AUTOSTART_TARGET),
                AUTOSTART_TARGET,
                AUTOSTART_PREVIOUS,
            ),
            AutostartDecision::Rollback
        );
    }

    #[test]
    fn autostart_rollback_holds_writer_lock() {
        let _serial = crate::platform::config_fs::TEST_WRITER_SERIAL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let base = std::env::temp_dir().join(format!(
            "islora-autostart-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&base).unwrap();
        let path = base.join("config.toml");
        std::fs::write(&path, "config_version = \"2\"\n").unwrap();
        let contender = base.clone();
        let outcome = settings::locked_update_at(&path, |text, _| {
            autostart_transaction(
                text,
                &mut |_, _| Err(std::io::Error::other("injected")),
                false,
                || Ok(Some("previous".into())),
                || false,
                |_| true,
                |previous| {
                    assert_eq!(previous, Some("previous"));
                    let error = std::thread::spawn(move || {
                        crate::platform::config_fs::WriterLock::acquire(&contender)
                            .err()
                            .unwrap()
                    })
                    .join()
                    .unwrap();
                    assert!(matches!(
                        error,
                        crate::platform::config_fs::ConfigFsError::Locked
                    ));
                    true
                },
            )
        })
        .unwrap();
        assert_eq!(
            outcome,
            AutostartOutcome::SaveFailed(settings::SaveFailure {
                restored: true,
                conflict: false,
                refused: None,
            })
        );
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn calendar_save_note_distinguishes_conflict() {
        for (mode, expected) in [
            (
                config_store::RefusedMode::ReadOnly,
                "Takvim adresi kaydedilmedi: ayar dosyas\u{131} daha yeni bir Islora s\u{fc}r\u{fc}m\u{fc}ne ait.",
            ),
            (
                config_store::RefusedMode::Recovery,
                "Takvim adresi kaydedilmedi: ayar dosyas\u{131} onar\u{131}m bekliyor.",
            ),
            (
                config_store::RefusedMode::NotReady,
                "Takvim adresi kaydedilmedi: ayar dosyas\u{131} \u{15f}u anda haz\u{131}r de\u{11f}il. 'Takvimi ve ayarlar\u{131} yenile' ile yeniden deneyin.",
            ),
        ] {
            let text = calendar_save_note(Language::Turkish, &config_store::mode_refused(mode));
            assert_eq!(text, expected);
            assert!(!text.contains("config.toml"));
            assert!(!text.bytes().any(|b| b.is_ascii_digit()));
        }
        let conflict = std::io::Error::other(crate::platform::config_fs::PrimaryChanged);
        assert_eq!(
            calendar_save_note(Language::Turkish, &conflict),
            "Takvim adresi kaydedilemedi; config.toml ba\u{15f}ka bir program taraf\u{131}ndan de\u{11f}i\u{15f}tirildi"
        );
        let ordinary = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert_eq!(
            calendar_save_note(Language::Turkish, &ordinary),
            "Takvim adresi kaydedilemedi; dosya eri\u{15f}imini kontrol edin"
        );
    }

    #[test]
    fn autostart_each_refusal_is_silent() {
        for mode in [
            config_store::RefusedMode::ReadOnly,
            config_store::RefusedMode::Recovery,
            config_store::RefusedMode::NotReady,
        ] {
            let result = Ok(AutostartOutcome::SaveFailed(settings::SaveFailure {
                restored: true,
                conflict: false,
                refused: Some(mode),
            }));
            assert!(autostart_refusal_is_silent(&result));
        }
        assert!(!autostart_refusal_is_silent(&Ok(
            AutostartOutcome::NoChange
        )));
    }

    #[test]
    fn autostart_failed_save_reports_failed_restore() {
        let mut save =
            |_: &str, _: &str| Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        let outcome = autostart_transaction(
            "",
            &mut save,
            false,
            || Ok(Some("previous".into())),
            || false,
            |_| true,
            |previous| {
                assert_eq!(previous, Some("previous"));
                false
            },
        )
        .unwrap();
        assert_eq!(
            outcome,
            AutostartOutcome::SaveFailed(settings::SaveFailure {
                restored: false,
                conflict: false,
                refused: None,
            })
        );
    }

    #[test]
    fn presentation_fallback_is_scoped_to_validated_legacy_input() {
        use island_core::presentation::{IndicatorStyle, MediaLayout, PresentationPreferences};
        let legacy = "ui_density = \"minimal\"";
        assert_eq!(
            presentation_for_config(legacy),
            PresentationPreferences {
                indicator_style: IndicatorStyle::Ring,
                media_layout: MediaLayout::Compact
            }
        );
        for version in ["2", "3"] {
            let text = format!(
                "config_version = \"{version}\"\nui_density = \"detailed\"\nindicator_style = \"ring\"\n"
            );
            assert_eq!(
                presentation_for_config(&text),
                PresentationPreferences {
                    indicator_style: IndicatorStyle::Ring,
                    media_layout: MediaLayout::Standard
                }
            );
        }
        let invalid = "ui_density = \"minimal\"\nui_density = \"detailed\"";
        assert_eq!(
            presentation_for_config(invalid),
            PresentationPreferences::default()
        );
        let current = "config_version = \"2\"\nui_density = \"detailed\"\nindicator_style = \"ring\"\nmedia_layout = \"compact\"\n";
        let reset = island_core::settings::reset_feature(
            current,
            island_core::settings::Feature::MusicPlayer,
        );
        assert_eq!(
            presentation_for_config(&reset),
            PresentationPreferences {
                indicator_style: IndicatorStyle::Ring,
                media_layout: MediaLayout::Standard
            }
        );
    }

    #[test]
    fn presentation_survives_errors_unrelated_to_presentation() {
        use island_core::presentation::{IndicatorStyle, MediaLayout, PresentationPreferences};
        let current = "config_version = \"2\"\nstray line\nui_density = \"detailed\"\nindicator_style = \"ring\"\n";
        assert_eq!(
            presentation_for_config(current),
            PresentationPreferences {
                indicator_style: IndicatorStyle::Ring,
                media_layout: MediaLayout::Standard
            }
        );
        let future = "[section]\nconfig_version = \"3\"\nui_density = \"minimal\"\nindicator_style = \"context\"\n";
        assert_eq!(
            presentation_for_config(future),
            PresentationPreferences {
                indicator_style: IndicatorStyle::Context,
                media_layout: MediaLayout::Standard
            }
        );
        for legacy in [
            "stray line\nui_density = \"minimal\"\n",
            "[section]\nconfig_version = \"1\"\nui_density = \"minimal\"\n",
        ] {
            assert_eq!(
                presentation_for_config(legacy),
                PresentationPreferences {
                    indicator_style: IndicatorStyle::Ring,
                    media_layout: MediaLayout::Compact
                }
            );
        }
        let explicit = "stray line\nui_density = \"minimal\"\nmedia_layout = \"informative\"\n";
        assert_eq!(
            presentation_for_config(explicit),
            PresentationPreferences {
                indicator_style: IndicatorStyle::Ring,
                media_layout: MediaLayout::Informative
            }
        );
        let invalid = "config_version = \"2\"\nindicator_style = \"unknown\"\n";
        assert_eq!(
            presentation_for_config(invalid),
            PresentationPreferences::default()
        );
    }

    #[test]
    fn oversized_presentation_config_uses_defaults() {
        let text = format!(
            "config_version = \"2\"\nindicator_style = \"ring\"\n#{}",
            "x".repeat(island_core::migration::MAX_CONFIG_BYTES)
        );
        assert_eq!(
            presentation_for_config(&text),
            island_core::presentation::PresentationPreferences::default()
        );
    }

    #[test]
    fn presentation_classification_ignores_unsupported_lines() {
        use island_core::presentation::{IndicatorStyle, MediaLayout, PresentationPreferences};
        for text in [
            "stray\nmedia_layout = \"compact\"\nmedia_layout = \"informative\"\n",
            "stray\nconfig_version = \"bad\"\nui_density = \"minimal\"\n",
            "stray\nindicator_style = \"ring\" trailing\n",
        ] {
            assert_eq!(
                presentation_for_config(text),
                PresentationPreferences::default(),
                "{text:?}"
            );
        }
        assert_eq!(
            presentation_for_config("config_version = \"01\"\nui_density = \"minimal\"\n"),
            PresentationPreferences {
                indicator_style: IndicatorStyle::Ring,
                media_layout: MediaLayout::Compact
            }
        );
    }

    #[test]
    fn default_autostart_is_skipped_when_the_configuration_cannot_be_written() {
        assert!(applies_default_autostart("config_version = \"2\"\n"));
        assert!(applies_default_autostart(
            "config_version = \"2\"\nstray line\n"
        ));
        assert!(applies_default_autostart("ui_density = \"minimal\"\n"));
        for text in [
            "config_version = \"3\"\n",
            "config_version = \"bad\"\n",
            "config_version = \"2\"\nmedia_layout = \"compact\"\nmedia_layout = \"compact\"\n",
            "config_version = \"2\"\nindicator_style = \"ring\" trailing\n",
            "config_version = \"2\"\nautostart = \"off\"\n",
            "config_version = \"2\"\nautostart = \"on\"\n",
        ] {
            assert!(!applies_default_autostart(text), "{text:?}");
        }
        let max = island_core::migration::MAX_CONFIG_BYTES;
        let header = "config_version = \"2\"\n";
        let addition = "autostart = \"on\"\n".len();
        let padded = |len: usize| format!("{header}#{}\n", "x".repeat(len - header.len() - 2));
        let fits = padded(max - addition);
        assert_eq!(fits.len() + addition, max);
        assert!(applies_default_autostart(&fits));
        let overflows = padded(max - addition + 1);
        assert!(overflows.len() <= max);
        assert!(!applies_default_autostart(&overflows));
    }

    #[test]
    fn shared_start_mode_change_restores_state_when_saving_fails() {
        let mut island = Island::new();
        let previous = island.start_mode();
        let requested = if previous == StartMode::Focus {
            StartMode::Timer
        } else {
            StartMode::Focus
        };
        assert_eq!(
            change_start_mode(&mut island, requested, |_| Err(std::io::Error::other(
                "save failed"
            ))),
            Some(Err(settings::SaveFailure {
                restored: true,
                conflict: false,
                refused: None,
            }))
        );
        assert_eq!(island.start_mode(), previous);
        assert_eq!(
            change_start_mode(&mut island, requested, |value| {
                assert_eq!(value, requested.setting());
                Ok(())
            }),
            Some(Ok(()))
        );
        assert_eq!(island.start_mode(), requested);
        assert_eq!(
            change_start_mode(&mut island, requested, |_| panic!(
                "unchanged mode should not be saved"
            )),
            None
        );
    }

    #[test]
    fn wave_switch_and_energy_saver_hide_bars_without_losing_the_choice() {
        assert_eq!(selected_wave_motion(true, false, false), WaveMotion::Always);
        assert_eq!(selected_wave_motion(true, true, false), WaveMotion::Hidden);
        assert_eq!(
            selected_wave_motion(false, false, false),
            WaveMotion::Hidden
        );
        assert_eq!(selected_wave_motion(false, true, false), WaveMotion::Hidden);
        // The load measurement can still ask for a stationary visible wave.
        assert_eq!(selected_wave_motion(true, false, true), WaveMotion::Still);
    }

    fn test_notice(id: u32, app: &str) -> Notice {
        Notice {
            id,
            app_id: app.into(),
            app: app.into(),
            title: format!("Title {id}"),
            body: format!("Body {id}"),
            logo: None,
        }
    }

    #[test]
    fn external_notification_follows_island_hold_and_advances_after_expiry() {
        let mut island = Island::new();
        let mut queue = NotificationQueue::default();
        let mut active = None;
        queue.add_at(test_notice(1, "chat"), 0, false);
        queue.add_at(test_notice(2, "mail"), 0, false);

        assert!(sync_external_notification(
            &mut island,
            &mut queue,
            &mut active,
            0
        ));
        assert_eq!(active.as_ref().map(|n| n.id), Some(1));
        island.frame(0);
        island.set_hovered(true, 1_000);

        island.frame(10_000);
        assert!(!sync_external_notification(
            &mut island,
            &mut queue,
            &mut active,
            10_000
        ));
        assert_eq!(active.as_ref().map(|n| n.id), Some(1));

        island.set_hovered(false, 10_000);
        island.frame(12_999);
        assert!(!sync_external_notification(
            &mut island,
            &mut queue,
            &mut active,
            12_999
        ));
        assert_eq!(active.as_ref().map(|n| n.id), Some(1));

        island.frame(13_000);
        assert!(sync_external_notification(
            &mut island,
            &mut queue,
            &mut active,
            13_000
        ));
        assert_eq!(active.as_ref().map(|n| n.id), Some(2));
    }

    #[test]
    fn external_notifications_wait_in_queue_while_suppressed_and_show_after() {
        let mut island = Island::new();
        let mut queue = NotificationQueue::default();
        let mut active = None;
        island.set_suppressed(Suppression::Fullscreen, true, 0);
        queue.add_at(test_notice(1, "chat"), 0, true);
        queue.add_at(test_notice(2, "chat"), 500, true);

        island.frame(1_000);
        assert!(!sync_external_notification(
            &mut island,
            &mut queue,
            &mut active,
            1_000
        ));
        assert!(active.is_none());
        assert!(!island.contains(Kind::ExternalNotification));

        // Hidden time does not make the grouped notices stale.
        island.set_suppressed(Suppression::Fullscreen, false, 120_000);
        island.frame(120_000);
        assert!(sync_external_notification(
            &mut island,
            &mut queue,
            &mut active,
            120_000
        ));
        assert_eq!(active.as_ref().map(|n| n.id), Some(2));
        let shown = island.frame(120_000).activity.unwrap();
        assert_eq!(shown.title, "chat (2) · Title 2");
        assert_eq!(shown.expires_at, Some(120_000 + 6_000));
    }

    #[test]
    fn clearing_external_notification_advances_when_visible_and_waits_when_suppressed() {
        let mut island = Island::new();
        let mut queue = NotificationQueue::default();
        let mut active = None;
        queue.add_at(test_notice(1, "chat"), 0, false);
        queue.add_at(test_notice(2, "mail"), 0, false);
        queue.add_at(test_notice(3, "calendar"), 0, false);

        assert!(sync_external_notification(
            &mut island,
            &mut queue,
            &mut active,
            0
        ));
        assert_eq!(active.as_ref().map(|n| n.id), Some(1));

        clear_external_notification(&mut island, &mut active);
        assert!(sync_external_notification(
            &mut island,
            &mut queue,
            &mut active,
            100
        ));
        assert_eq!(active.as_ref().map(|n| n.id), Some(2));

        island.set_suppressed(Suppression::Fullscreen, true, 200);
        clear_external_notification(&mut island, &mut active);
        assert!(!sync_external_notification(
            &mut island,
            &mut queue,
            &mut active,
            200
        ));
        assert!(active.is_none());

        island.set_suppressed(Suppression::Fullscreen, false, 300);
        assert!(sync_external_notification(
            &mut island,
            &mut queue,
            &mut active,
            300
        ));
        assert_eq!(active.as_ref().map(|n| n.id), Some(3));
    }

    #[test]
    fn nothing_is_checked_without_the_settings_text_or_when_turned_off() {
        assert!(!automatic_checks_allowed(None));
        assert!(!automatic_checks_allowed(Some("update_check = \"off\"\n")));
        // The text a new install starts with says nothing, which means on.
        assert!(automatic_checks_allowed(Some("config_version = \"2\"\n")));
    }

    #[test]
    fn a_restarted_copy_takes_the_mutex_only_once_it_is_free() {
        let name = HSTRING::from(format!("Local\\IsloraTest-{}", std::process::id()));
        let name = PCWSTR(name.as_ptr());
        let now = Instant::now;
        let (first, taken) = claim_single_instance(name, now()).unwrap();
        assert!(!taken);
        // Held for the whole wait: a second copy never gets it.
        let start = now();
        let (other, taken) =
            claim_single_instance(name, start + Duration::from_millis(250)).unwrap();
        assert!(taken && start.elapsed() >= Duration::from_millis(250));
        unsafe { CloseHandle(other).unwrap() };
        // Let go while waiting: it is taken then, long before the deadline.
        let held = first.0 as isize;
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            unsafe { CloseHandle(HANDLE(held as *mut _)).unwrap() };
        });
        let start = now();
        let (own, taken) = claim_single_instance(name, start + Duration::from_secs(30)).unwrap();
        release.join().unwrap();
        assert!(!taken && start.elapsed() < Duration::from_secs(10));
        unsafe { CloseHandle(own).unwrap() };
    }

    #[test]
    fn album_artwork_color_change_is_persisted_or_rolled_back() {
        let _serial = crate::platform::config_fs::TEST_WRITER_SERIAL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let base = settings::tests::temp_base();
        let path = base.join("config.toml");
        std::fs::write(
            &path,
            "config_version = \"2\"\nalbum_artwork_color = \"off\"\n",
        )
        .unwrap();

        let art: Arc<[u8]> = Arc::from([7_u8, 8, 9]);
        let media = MediaSnapshot {
            new_position: false,
            shuffle: Some(false),
            repeat: None,
            title: "Song".into(),
            artist: "Band".into(),
            playing: true,
            position_ms: 0,
            duration_ms: 120_000,
            rate: 1.0,
            sampled_at: 0,
            can_seek: true,
            is_music: true,
            can_previous: true,
            can_next: true,
            artwork: Some(Arc::clone(&art)),
        };

        let mut enabled =
            island_core::settings::Settings::read(&std::fs::read_to_string(&path).unwrap())
                .music
                .album_artwork_color();
        assert!(!enabled);
        let mut accent_state = ArtworkAccentState::default();
        assert!(
            accent_state
                .update(enabled, Some(1), Some(&media))
                .is_none()
        );

        // Toggle on and persist cleanly.
        let prev = enabled;
        let next = !prev;
        let saved = settings::save_with_rollback(
            || {
                settings::locked_update_at(&path, |_, save| {
                    save("album_artwork_color", if next { "on" } else { "off" })
                })
            },
            || {
                enabled = prev;
                true
            },
        );
        assert!(saved.is_ok());
        enabled = next;
        let req = accent_state
            .update(enabled, Some(1), Some(&media))
            .expect("enabling should request accent");
        assert!(accent_state.complete(&req, Some([220, 60, 40])));
        assert_eq!(
            accent_state.current().map(|(_, rgb)| rgb),
            Some([220, 60, 40])
        );

        // Failed write rolls back both setting and accent target without issuing new work.
        let prev = enabled;
        let failed = settings::save_with_rollback(
            || {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "locked",
                ))
            },
            || {
                enabled = prev;
                true
            },
        );
        assert!(failed.is_err());
        assert!(enabled);
        assert_eq!(
            accent_state.current().map(|(_, rgb)| rgb),
            Some([220, 60, 40])
        );

        // External conflict + reload brings runtime state in sync with disk.
        std::fs::write(
            &path,
            "config_version = \"2\"\nalbum_artwork_color = \"off\"\n",
        )
        .unwrap();
        enabled = island_core::settings::Settings::read(&std::fs::read_to_string(&path).unwrap())
            .music
            .album_artwork_color();
        assert!(!enabled);
        assert!(
            accent_state
                .update(enabled, Some(1), Some(&media))
                .is_none()
        );
        assert_eq!(accent_state.current(), None);

        // Backup import restores "on" and re-syncs accent state.
        let backup_src = "config_version = \"2\"\nalbum_artwork_color = \"on\"\n";
        let exported = island_core::backup::export_json(backup_src);
        let parsed = island_core::backup::parse_and_verify(exported.as_bytes()).unwrap();
        let merged =
            island_core::backup::apply_merge(&std::fs::read_to_string(&path).unwrap(), &parsed);
        std::fs::write(&path, &merged).unwrap();
        enabled = island_core::settings::Settings::read(&std::fs::read_to_string(&path).unwrap())
            .music
            .album_artwork_color();
        assert!(enabled);
        let req2 = accent_state
            .update(enabled, Some(1), Some(&media))
            .expect("re-enabling via backup should request accent");
        assert!(accent_state.complete(&req2, Some([40, 200, 120])));
        assert_eq!(
            accent_state.current().map(|(_, rgb)| rgb),
            Some([40, 200, 120])
        );

        // Section reset clears album_artwork_color back to off and clears accent.
        let reset = island_core::settings::reset_feature(
            &std::fs::read_to_string(&path).unwrap(),
            island_core::settings::Feature::MusicPlayer,
        );
        std::fs::write(&path, &reset).unwrap();
        enabled = island_core::settings::Settings::read(&std::fs::read_to_string(&path).unwrap())
            .music
            .album_artwork_color();
        assert!(!enabled);
        assert!(
            accent_state
                .update(enabled, Some(1), Some(&media))
                .is_none()
        );
        assert_eq!(accent_state.current(), None);
    }
}

#[cfg(test)]
mod agent_tests {
    use super::*;

    fn finished_agents(count: usize, link: AgentLink) -> AgentBoard {
        let mut board = AgentBoard::default();
        let records = |state, since| {
            (0..count)
                .map(|index| AgentRecord {
                    app: AgentApp::Claude,
                    id: index.to_string(),
                    state,
                    since_unix_ms: since,
                    project: "islora".into(),
                    name: "example".into(),
                    link: link.clone(),
                })
                .collect()
        };
        board.update(records(AgentState::Working, 0), 0, 0);
        board.update(records(AgentState::Ready, 10_000), 10_000, 10_000);
        board
    }

    #[test]
    fn a_quiet_copy_watches_only_invented_folders() {
        use std::ffi::OsStr;
        let folder = Some(OsStr::new("trial"));
        assert_eq!(
            agent_switches((true, true), true, folder, folder),
            (true, true)
        );
        assert_eq!(
            agent_switches((true, true), true, folder, None),
            (false, false)
        );
        assert_eq!(
            agent_switches((true, true), true, None, folder),
            (false, false)
        );
        assert_eq!(
            agent_switches((true, true), true, folder, Some(OsStr::new(""))),
            (false, false)
        );
        assert_eq!(
            agent_switches((true, false), false, None, None),
            (true, false)
        );
    }

    #[test]
    fn both_switches_off_need_no_watch() {
        assert_eq!(
            agent_switches((false, false), false, None, None),
            (false, false)
        );
    }

    #[test]
    fn one_ready_session_names_its_project() {
        let link = AgentLink::ClaudeSession("local_example".into());
        let mut board = finished_agents(1, link.clone());
        let (activity, target) =
            agent_notice(&mut board, 12_000, None, false, false, Language::English).unwrap();
        assert_eq!(activity.title, "Ready \u{b7} islora");
        assert_eq!(activity.detail, "Claude");
        assert_eq!(activity.icon, Some(Icon::Agent));
        assert_eq!(activity.agent_link, Some(link));
        assert_eq!(target, Some(AgentApp::Claude));
    }

    #[test]
    fn several_ready_sessions_share_one_notice() {
        for (language, title) in [
            (Language::English, "2 sessions ready"),
            (Language::Turkish, "2 oturum haz\u{131}r"),
        ] {
            let mut board = finished_agents(2, AgentLink::None);
            let (activity, target) =
                agent_notice(&mut board, 12_000, None, false, false, language).unwrap();
            assert_eq!(activity.title, title);
            assert_eq!(activity.agent_link, Some(AgentLink::None));
            assert_eq!(target, None);
            assert!(agent_notice(&mut board, 12_001, None, false, false, language).is_none());
        }
    }

    #[test]
    fn a_waiting_session_asks_for_the_user() {
        for (language, count, title) in [
            (Language::English, 1, "Needs you \u{b7} islora"),
            (Language::Turkish, 1, "Seni bekliyor \u{b7} islora"),
            (Language::English, 2, "2 sessions need you"),
            (Language::Turkish, 2, "2 oturum seni bekliyor"),
        ] {
            let mut board = AgentBoard::default();
            for (state, at) in [(AgentState::Working, 0), (AgentState::Waiting, 1_000)] {
                let records = (0..count)
                    .map(|index| AgentRecord {
                        app: AgentApp::Claude,
                        id: index.to_string(),
                        state,
                        since_unix_ms: at,
                        project: "islora".into(),
                        name: "example".into(),
                        link: AgentLink::None,
                    })
                    .collect();
                board.update(records, at, at);
            }
            let (activity, _) =
                agent_notice(&mut board, 3_000, None, false, false, language).unwrap();
            assert_eq!(activity.title, title);
        }
    }

    #[test]
    fn a_private_notice_has_no_project() {
        let mut board = finished_agents(1, AgentLink::None);
        let (activity, _) =
            agent_notice(&mut board, 12_000, None, true, false, Language::Turkish).unwrap();
        assert_eq!(activity.title, "Yan\u{131}t haz\u{131}r");
        assert_eq!(activity.detail, "Claude");
    }

    #[test]
    fn a_suppressed_notice_is_dropped() {
        let mut board = finished_agents(1, AgentLink::None);
        assert!(agent_notice(&mut board, 12_000, None, false, true, Language::English).is_none());
        assert!(agent_notice(&mut board, 12_001, None, false, false, Language::English).is_none());
        assert_eq!(board.view(12_001, false).unwrap().rows.len(), 1);
    }

    #[test]
    fn a_click_on_a_ready_row_dismisses_it() {
        let link = AgentLink::ClaudeSession("local_example".into());
        let mut board = finished_agents(1, link.clone());
        let view = board.view(12_000, false).unwrap();
        assert_eq!(
            agent_row_link(&mut board, &view.rows[0]),
            Some((AgentApp::Claude, link))
        );
        assert!(board.view(12_000, false).is_none());

        let mut board = finished_agents(1, AgentLink::None);
        let view = board.view(12_000, false).unwrap();
        assert_eq!(agent_row_link(&mut board, &view.rows[0]), None);
        assert_eq!(board.view(12_000, false), Some(view));
    }

    #[test]
    fn clearing_an_agent_notice_keeps_the_calendar_alert() {
        let mut island = Island::new();
        island.set_schedule(
            vec![Upcoming {
                start: 13_000,
                wall_start: 13,
                title: "Calendar event".into(),
                location: None,
                time: String::new(),
                when: String::new(),
            }],
            12_000,
        );
        let mut board = finished_agents(1, AgentLink::ClaudeSession("local_example".into()));
        let (notice, _) =
            agent_notice(&mut board, 12_000, None, false, false, Language::English).unwrap();
        island.upsert_at(notice, 12_000);
        assert!(shown_agent_notice(&island.frame(12_000)).is_some());

        let mut clear = true;
        let frame = island.frame(13_000);
        let frame = reconcile_agent_notice(&mut island, frame, &mut clear, 13_000);
        assert!(!clear);
        assert!(shown_agent_notice(&frame).is_none());
        assert_eq!(frame.activity.unwrap().title, "Calendar event");
        assert!(frame.chime);
    }

    #[test]
    fn clearing_a_covered_agent_notice_never_restores_it() {
        let mut island = Island::new();
        let mut board = finished_agents(1, AgentLink::None);
        let (notice, _) =
            agent_notice(&mut board, 12_000, None, false, false, Language::English).unwrap();
        island.upsert_at(notice, 12_000);
        assert!(matches!(
            shown_agent_notice(&island.frame(12_000)),
            Some(AgentNoticeTarget::Dismiss)
        ));
        island.upsert_at(Activity::new(Kind::Critical), 12_001);
        let mut clear = true;
        let frame = island.frame(12_001);
        let frame = reconcile_agent_notice(&mut island, frame, &mut clear, 12_001);
        assert_eq!(frame.activity.unwrap().kind, Kind::Critical);
        assert!(clear);
        island.remove(Kind::Critical);
        let frame = island.frame(12_002);
        let frame = reconcile_agent_notice(&mut island, frame, &mut clear, 12_002);
        assert!(!clear);
        assert!(!island.contains(Kind::Notification));
        assert!(shown_agent_notice(&frame).is_none());
    }

    #[test]
    fn the_same_agent_rows_follow_the_new_language() {
        let mut board = finished_agents(1, AgentLink::None);
        board.update(
            vec![AgentRecord {
                app: AgentApp::Claude,
                id: "0".into(),
                state: AgentState::Working,
                since_unix_ms: 11_000,
                project: String::new(),
                name: String::new(),
                link: AgentLink::None,
            }],
            12_000,
            12_000,
        );
        let view = board.view(12_000, false);
        let previous = island_core::i18n::current();
        let mut island = Island::new();
        let mut shown = None;
        for (language, title) in [
            (Language::English, "1 session working"),
            (
                Language::Turkish,
                "1 oturum \u{e7}al\u{131}\u{15f}\u{131}yor",
            ),
        ] {
            island_core::i18n::set(language);
            sync_agent_view(&mut island, &mut shown, view.clone(), language, 12_000);
            assert_eq!(island.frame(12_000).activity.unwrap().title, title);
        }
        island_core::i18n::set(previous);
    }

    #[test]
    fn focus_and_do_not_disturb_hold_back_a_ready_notice() {
        for (focus, dnd, enabled, held) in [
            (FocusStatus::Open, false, true, true),
            (FocusStatus::Idle, true, true, true),
            (FocusStatus::Open, true, false, false),
            (FocusStatus::Idle, false, true, false),
        ] {
            let mut board = finished_agents(1, AgentLink::None);
            let suppressed = holds_back_notice(enabled, focus, || dnd);
            assert_eq!(suppressed, held);
            assert_eq!(
                agent_notice(
                    &mut board,
                    12_000,
                    None,
                    false,
                    suppressed,
                    Language::English
                )
                .is_none(),
                held
            );
        }
    }

    #[test]
    fn an_agent_invoke_follows_the_session_and_ignores_a_row_that_left() {
        let mut ids = AgentUiaRows::default();
        let mut view = finished_agents(2, AgentLink::None)
            .view(12_000, false)
            .unwrap();
        view.rows[1].app = AgentApp::Codex;
        view.rows[1].id = view.rows[0].id.clone();
        ids.sync(Some(&view));
        let first = ids.id_of(&view.rows[0]).unwrap();
        let second = ids.id_of(&view.rows[1]).unwrap();
        assert_ne!(first, second);
        view.rows.swap(0, 1);
        ids.sync(Some(&view));
        assert_eq!(ids.row_index(&view, first), Some(1));
        assert_eq!(ids.row_index(&view, second), Some(0));
        view.rows.remove(1);
        ids.sync(Some(&view));
        assert_eq!(ids.row_index(&view, first), None);
        assert_eq!(ids.row_index(&view, second), Some(0));
        ids.sync(None);
        ids.sync(Some(&view));
        assert_eq!(ids.row_index(&view, second), None);
    }

    #[test]
    fn a_newly_expanded_agent_frame_has_accessible_rows() {
        let mut island = Island::new();
        let view = finished_agents(2, AgentLink::None)
            .view(12_000, false)
            .unwrap();
        island.set_agents(Some(view.clone()), 12_000);
        island.upsert_media(demo_track("Track", true, 12_000), 12_000);
        island.set_hovered(true, 12_000);
        let frame = island.frame(12_000);
        assert!(expanded_agents(&frame).is_none());
        island.click_secondary(12_000);
        assert_eq!(expanded_agents(&island.frame(12_000)), Some(&view));
        island.close_views();
        assert!(expanded_agents(&island.frame(12_000)).is_none());
    }

    #[test]
    fn the_shared_notice_opens_the_list() {
        for layout in TaskLayout::ALL {
            for music in [false, true] {
                for working in [false, true] {
                    let mut island = Island::new();
                    island.set_task_layout(layout);
                    let mut view = finished_agents(2, AgentLink::None)
                        .view(12_000, false)
                        .unwrap();
                    if working {
                        view.rows[0].state = AgentState::Working;
                        view.working = 1;
                    }
                    island.set_agents(Some(view.clone()), 12_000);
                    if music {
                        island.upsert_media(demo_track("Track", true, 12_000), 12_000);
                    }

                    let mut board = finished_agents(2, AgentLink::None);
                    let (notice, _) =
                        agent_notice(&mut board, 12_000, None, false, false, Language::English)
                            .unwrap();
                    island.upsert_at(notice, 12_000);
                    let frame = island.frame(12_000);
                    let mut pending =
                        matches!(shown_agent_notice(&frame), Some(AgentNoticeTarget::List));
                    assert!(pending);
                    let mut discard = true;
                    let frame = reconcile_agent_notice(&mut island, frame, &mut discard, 12_000);
                    let frame = open_pending_agent_list(
                        &mut island,
                        Some(&view),
                        &mut pending,
                        frame,
                        12_000,
                    );
                    assert!(!pending);
                    assert_eq!(
                        expanded_agents(&frame),
                        Some(&view),
                        "{layout:?}, music={music}, working={working}"
                    );
                    assert_eq!(frame.activity.unwrap().urgent_at, None);

                    island.close_views();
                    let frame = island.frame(12_001);
                    assert_ne!(frame.presentation, Presentation::Expanded);
                    let top = if music {
                        Some(Kind::Media)
                    } else {
                        working.then_some(Kind::Agents)
                    };
                    assert_eq!(frame.activity.map(|a| a.kind), top);
                }
            }
        }
    }

    #[test]
    fn a_shared_notice_cannot_open_a_vanished_or_suppressed_list_later() {
        for hidden in [false, true] {
            let mut island = Island::new();
            let view = finished_agents(2, AgentLink::None)
                .view(12_000, false)
                .unwrap();
            let mut pending = true;
            island.upsert_at(Activity::new(Kind::Critical), 12_000);
            if hidden {
                island.set_agents(Some(view.clone()), 12_000);
                island.set_suppressed(Suppression::Fullscreen, true, 12_000);
            }
            let frame = island.frame(12_000);
            let frame = open_pending_agent_list(
                &mut island,
                hidden.then_some(&view),
                &mut pending,
                frame,
                12_000,
            );
            assert!(!pending);
            assert!(expanded_agents(&frame).is_none());

            island.remove(Kind::Critical);
            island.set_suppressed(Suppression::Fullscreen, false, 12_001);
            island.set_agents(Some(view.clone()), 12_001);
            let frame = island.frame(12_001);
            let frame =
                open_pending_agent_list(&mut island, Some(&view), &mut pending, frame, 12_001);
            assert!(expanded_agents(&frame).is_none());
        }
    }
}
