//! Typed feature preferences. `None` means no valid explicit override.
use crate::config;
use crate::layout::{
    IslandStyle, LiquidLook, Material, ProgressStyle, StartMode, TIMER_PRESETS, TaskLayout,
    WavePattern, WaveShape, WaveStyle,
};
use crate::presentation::{IndicatorStyle, MediaLayout, PresentationPreferences};
use crate::update::Version;

/// Theme for the Settings window, separate from the Island's own material.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsTheme {
    #[default]
    System,
    Dark,
    Light,
}

impl SettingsTheme {
    pub const ALL: [Self; 3] = [Self::System, Self::Dark, Self::Light];

    pub fn setting(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "Sistem",
            Self::Dark => "Koyu",
            Self::Light => "Açık",
        }
    }
}

/// Source indicator for a single setting (Smart Override Indicators).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferenceSource {
    Default,
    Custom,
    Automatic,
}

impl PreferenceSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Varsayılan",
            Self::Custom => "Özel",
            Self::Automatic => "Otomatik",
        }
    }
}

pub fn preference_source(explicit: bool, constrained: bool) -> PreferenceSource {
    if constrained {
        PreferenceSource::Automatic
    } else if explicit {
        PreferenceSource::Custom
    } else {
        PreferenceSource::Default
    }
}

/// User-facing health state derived from the configuration engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HealthState {
    Healthy,
    Limited,
    ReadOnly,
    /// The file is fine but the settings store is not ready to write, for
    /// example while another process holds the writer lock. Reload retries.
    NotReady,
    RecoveryRequired,
}

impl HealthState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Healthy => "Sağlıklı",
            Self::Limited => "Kısıtlı",
            Self::ReadOnly => "Salt okunur",
            Self::NotReady => "Hazır değil",
            Self::RecoveryRequired => "Kurtarma gerekli",
        }
    }
}

/// Rectangle in screen pixels for Settings window state persistence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl WindowBounds {
    /// Clamps a saved window rectangle so it always remains visible and usable
    /// inside `work_area` after monitor removal, resolution, or DPI changes.
    pub fn clamp_to_work_area(
        self,
        work_area: WindowBounds,
        min_width: i32,
        min_height: i32,
    ) -> WindowBounds {
        let max_w = work_area.width.max(1);
        let max_h = work_area.height.max(1);
        let width = self.width.clamp(min_width.min(max_w), max_w);
        let height = self.height.clamp(min_height.min(max_h), max_h);
        let max_x = work_area.x + work_area.width - width;
        let max_y = work_area.y + work_area.height - height;
        let x = self.x.clamp(work_area.x, max_x.max(work_area.x));
        let y = self.y.clamp(work_area.y, max_y.max(work_area.y));
        WindowBounds {
            x,
            y,
            width,
            height,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    Turkish,
}

/// Pick the app language from the primary part of a locale name.
pub fn language_for_locale(locale: &str) -> Language {
    let primary = locale.trim().split(['-', '_']).next().unwrap_or_default();
    if primary.eq_ignore_ascii_case("tr") {
        Language::Turkish
    } else {
        Language::English
    }
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::Turkish];

    pub fn setting(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Turkish => "tr",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Turkish => "Türkçe",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "en" => Some(Self::English),
            "tr" => Some(Self::Turkish),
            _ => None,
        }
    }

    pub fn is_turkish(self) -> bool {
        self == Self::Turkish
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Appearance {
    pub island_style: Option<IslandStyle>,
    pub material: Option<Material>,
    pub liquid_look: Option<LiquidLook>,
    pub reduced_motion: Option<bool>,
    pub visible_idle: Option<bool>,
    pub settings_theme: Option<SettingsTheme>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemIndicators {
    pub indicator_style: Option<IndicatorStyle>,
    pub suppress_native_osd: Option<bool>,
    pub fullscreen_levels: Option<bool>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MusicPlayer {
    pub media_layout: Option<MediaLayout>,
    pub album_artwork_color: Option<bool>,
    pub sound_wave: Option<bool>,
    pub wave_style: Option<WaveStyle>,
    pub wave_shape: Option<WaveShape>,
    pub wave_pattern: Option<WavePattern>,
    pub airpods_ear_pause: Option<bool>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activities {
    pub task_layout: Option<TaskLayout>,
    pub progress_style: Option<ProgressStyle>,
    pub timer_presets: Option<[u64; TIMER_PRESETS.len()]>,
    pub start_mode: Option<StartMode>,
    pub claude_sessions: Option<bool>,
    pub codex_sessions: Option<bool>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemNotifications {
    pub notices_off: Option<Vec<String>>,
    pub windows_notifications: Option<bool>,
    pub suppress_native_toast: Option<bool>,
    pub focus_hides_notifications: Option<bool>,
    pub muted_apps: Option<Vec<String>>,
    pub high_priority_apps: Option<Vec<String>>,
    pub private_apps: Option<Vec<String>>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuickControls {
    pub timeout_seconds: Option<u64>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct General {
    pub autostart: Option<bool>,
    pub monitor: Option<String>,
    pub language: Option<Language>,
    pub update_check: Option<bool>,
    /// Unix seconds of the last finished automatic check.
    pub update_last_check: Option<u64>,
    /// The version the island has already announced.
    pub update_notified: Option<Version>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub appearance: Appearance,
    pub indicators: SystemIndicators,
    pub music: MusicPlayer,
    pub activities: Activities,
    pub notifications: SystemNotifications,
    pub quick_controls: QuickControls,
    pub general: General,
    // Legacy is a fallback, not an explicit feature override.
    legacy_presentation: PresentationPreferences,
}
fn boolean(text: &str, key: &str) -> Option<bool> {
    match config::read_value(text, key)?.as_str() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}
fn list(text: &str, key: &str) -> Option<Vec<String>> {
    // An empty list is a valid explicit choice.
    config::contains_setting(text, key).then(|| {
        config::read_value(text, key)
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    })
}
impl Settings {
    pub fn read(text: &str) -> Self {
        let liquid_look = config::read_value(text, "liquid_look");
        let settings_theme = config::read_value(text, "settings_theme");
        let indicator = config::read_value(text, "indicator_style");
        let media = config::read_value(text, "media_layout");
        let wave = config::read_value(text, "wave_style");
        let wave_shape = config::read_value(text, "wave_shape");
        let wave_pattern = config::read_value(text, "wave_pattern");
        let task = config::read_value(text, "task_layout");
        let progress = config::read_value(text, "progress_style");
        Self {
            appearance: Appearance {
                island_style: config::read_island_style(text),
                material: config::read_material(text),
                liquid_look: LiquidLook::ALL
                    .into_iter()
                    .find(|v| liquid_look.as_deref() == Some(v.setting())),
                reduced_motion: boolean(text, "reduced_motion"),
                visible_idle: boolean(text, "visible_idle"),
                settings_theme: SettingsTheme::ALL
                    .into_iter()
                    .find(|v| settings_theme.as_deref() == Some(v.setting())),
            },
            indicators: SystemIndicators {
                indicator_style: IndicatorStyle::ALL
                    .into_iter()
                    .find(|v| indicator.as_deref() == Some(v.setting())),
                suppress_native_osd: boolean(text, "suppress_native_osd"),
                fullscreen_levels: boolean(text, "fullscreen_levels"),
            },
            music: MusicPlayer {
                media_layout: MediaLayout::ALL
                    .into_iter()
                    .find(|v| media.as_deref() == Some(v.setting())),
                album_artwork_color: boolean(text, "album_artwork_color"),
                sound_wave: boolean(text, "sound_wave"),
                wave_style: WaveStyle::ALL
                    .into_iter()
                    .find(|v| wave.as_deref() == Some(v.setting())),
                wave_shape: WaveShape::ALL
                    .into_iter()
                    .find(|v| wave_shape.as_deref() == Some(v.setting())),
                wave_pattern: WavePattern::ALL
                    .into_iter()
                    .find(|v| wave_pattern.as_deref() == Some(v.setting())),
                airpods_ear_pause: boolean(text, "airpods_ear_pause"),
            },
            activities: Activities {
                task_layout: TaskLayout::ALL
                    .into_iter()
                    .find(|v| task.as_deref() == Some(v.setting())),
                progress_style: ProgressStyle::ALL
                    .into_iter()
                    .find(|v| progress.as_deref() == Some(v.setting())),
                timer_presets: config::read_presets(text),
                start_mode: config::read_start_mode(text),
                claude_sessions: boolean(text, "claude_sessions"),
                codex_sessions: boolean(text, "codex_sessions"),
            },
            notifications: SystemNotifications {
                notices_off: list(text, "notices_off"),
                windows_notifications: boolean(text, "windows_notifications"),
                suppress_native_toast: boolean(text, "suppress_native_toast"),
                focus_hides_notifications: boolean(text, "focus_hides_notifications"),
                muted_apps: list(text, "muted_apps"),
                high_priority_apps: list(text, "high_priority_apps"),
                private_apps: list(text, "private_apps"),
            },
            quick_controls: QuickControls {
                timeout_seconds: config::read_value(text, "quick_controls_timeout")
                    .and_then(|v| v.parse().ok())
                    .filter(|v| config::QUICK_TIMEOUTS.contains(v)),
            },
            general: General {
                autostart: config::read_autostart(text),
                monitor: config::read_value(text, "monitor"),
                language: config::read_value(text, "language")
                    .as_deref()
                    .and_then(Language::parse),
                update_check: boolean(text, "update_check"),
                update_last_check: config::read_value(text, "update_last_check")
                    .and_then(|v| v.parse().ok()),
                update_notified: config::read_value(text, "update_notified")
                    .as_deref()
                    .and_then(Version::parse),
            },
            legacy_presentation: config::read_presentation_preferences(&config::remove_settings(
                text,
                &["indicator_style", "media_layout"],
            )),
        }
    }
    pub fn presentation(&self) -> PresentationPreferences {
        PresentationPreferences {
            indicator_style: self
                .indicators
                .indicator_style
                .unwrap_or(self.legacy_presentation.indicator_style),
            media_layout: self
                .music
                .media_layout
                .unwrap_or(self.legacy_presentation.media_layout),
        }
    }
}

impl Appearance {
    pub fn island_style(&self) -> IslandStyle {
        self.island_style.unwrap_or_default()
    }
    pub fn liquid_look(&self) -> LiquidLook {
        self.liquid_look.unwrap_or_default()
    }
    pub fn material(&self) -> Material {
        self.material.unwrap_or_default()
    }
    pub fn reduced_motion(&self) -> bool {
        self.reduced_motion.unwrap_or(false)
    }
    pub fn visible_idle(&self) -> bool {
        self.visible_idle.unwrap_or(false)
    }
    pub fn settings_theme(&self) -> SettingsTheme {
        self.settings_theme.unwrap_or_default()
    }
}
impl SystemIndicators {
    pub fn suppress_native_osd(&self) -> bool {
        self.suppress_native_osd.unwrap_or(true)
    }
    pub fn fullscreen_levels(&self) -> bool {
        self.fullscreen_levels.unwrap_or(true)
    }
}
impl MusicPlayer {
    pub fn album_artwork_color(&self) -> bool {
        self.album_artwork_color.unwrap_or(false)
    }
    pub fn sound_wave(&self) -> bool {
        self.sound_wave.unwrap_or(true)
    }
    pub fn wave_style(&self) -> WaveStyle {
        self.wave_style.unwrap_or_default()
    }
    pub fn wave_shape(&self) -> WaveShape {
        self.wave_shape.unwrap_or_default()
    }
    pub fn wave_pattern(&self) -> WavePattern {
        self.wave_pattern.unwrap_or_default()
    }
    /// Whether music pauses when an AirPods earbud comes out. On unless turned off.
    pub fn airpods_ear_pause(&self) -> bool {
        self.airpods_ear_pause.unwrap_or(true)
    }
}
impl Activities {
    pub fn task_layout(&self) -> TaskLayout {
        self.task_layout.unwrap_or_default()
    }
    pub fn progress_style(&self) -> ProgressStyle {
        self.progress_style.unwrap_or_default()
    }
    pub fn timer_presets(&self) -> [u64; TIMER_PRESETS.len()] {
        self.timer_presets.unwrap_or(TIMER_PRESETS)
    }
    pub fn start_mode(&self) -> StartMode {
        self.start_mode.unwrap_or_default()
    }
    pub fn claude_sessions(&self) -> bool {
        self.claude_sessions.unwrap_or(false)
    }
    pub fn codex_sessions(&self) -> bool {
        self.codex_sessions.unwrap_or(false)
    }
}
impl SystemNotifications {
    pub fn windows_notifications(&self) -> bool {
        self.windows_notifications.unwrap_or(true)
    }
    pub fn suppress_native_toast(&self) -> bool {
        self.suppress_native_toast.unwrap_or(true)
    }
    pub fn focus_hides_notifications(&self) -> bool {
        self.focus_hides_notifications.unwrap_or(true)
    }
}
impl QuickControls {
    pub fn timeout_seconds(&self) -> u64 {
        self.timeout_seconds
            .unwrap_or(crate::quick_controls::DEFAULT_INACTIVITY_MS / 1000)
    }
}
impl General {
    pub fn language(&self) -> Language {
        self.language_or(Language::default())
    }

    pub fn language_or(&self, system: Language) -> Language {
        self.language.unwrap_or(system)
    }

    pub fn update_check(&self) -> bool {
        self.update_check.unwrap_or(true)
    }
}
/// Why a preference is temporarily constrained. The preference itself remains unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Constraint {
    EnergySaver,
    ReducedMotion,
    TransparencyDisabled,
    WaveDisabled,
}

/// Availability is separate from the effective value: a temporary motion
/// constraint does not prevent the user from choosing a future wave style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Available,
    TemporarilyUnavailable(&'static str),
    ParentDisabled(&'static str),
    Unsupported(&'static str),
}

impl MusicPlayer {
    pub fn wave_style_availability(&self) -> Availability {
        if self.sound_wave() {
            Availability::Available
        } else {
            Availability::ParentDisabled("Enable Sound Wave to customize this setting.")
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaveBehavior {
    Hidden,
    Still,
    Animated,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effective<T> {
    pub value: T,
    pub constraint: Option<Constraint>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RuntimeContext {
    pub energy_saver: bool,
    pub reduced_motion: bool,
    pub force_wave_still: bool,
    pub transparency_disabled: bool,
}
impl Settings {
    pub fn wave(&self, context: RuntimeContext) -> Effective<WaveBehavior> {
        if !self.music.sound_wave.unwrap_or(true) {
            Effective {
                value: WaveBehavior::Hidden,
                constraint: Some(Constraint::WaveDisabled),
            }
        } else if context.force_wave_still
            || context.reduced_motion
            || self.appearance.reduced_motion.unwrap_or(false)
        {
            Effective {
                value: WaveBehavior::Still,
                constraint: Some(Constraint::ReducedMotion),
            }
        } else if context.energy_saver {
            Effective {
                value: WaveBehavior::Hidden,
                constraint: Some(Constraint::EnergySaver),
            }
        } else {
            Effective {
                value: WaveBehavior::Animated,
                constraint: None,
            }
        }
    }
    pub fn material(&self, context: RuntimeContext) -> Effective<Material> {
        let chosen = self.appearance.material.unwrap_or_default();
        let constraint = if chosen == Material::Black {
            None
        } else if context.energy_saver {
            Some(Constraint::EnergySaver)
        } else if context.transparency_disabled {
            Some(Constraint::TransparencyDisabled)
        } else {
            None
        };
        Effective {
            value: if constraint.is_some() {
                Material::Black
            } else {
                chosen
            },
            constraint,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Appearance,
    SystemIndicators,
    MusicPlayer,
    Activities,
    SystemNotifications,
    General,
    Updates,
}
impl Feature {
    pub const ALL: [Self; 7] = [
        Self::Appearance,
        Self::SystemIndicators,
        Self::MusicPlayer,
        Self::Activities,
        Self::SystemNotifications,
        Self::General,
        Self::Updates,
    ];
    pub fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Appearance => &[
                "island_style",
                "material",
                "liquid_look",
                "reduced_motion",
                "visible_idle",
            ],
            Self::SystemIndicators => &[
                "indicator_style",
                "suppress_native_osd",
                "fullscreen_levels",
                "notices_off",
            ],
            Self::MusicPlayer => &[
                "media_layout",
                "album_artwork_color",
                "sound_wave",
                "wave_style",
                "wave_shape",
                "wave_pattern",
                "airpods_ear_pause",
            ],
            Self::Activities => &[
                "task_layout",
                "progress_style",
                "timer_presets",
                "start_mode",
                "claude_sessions",
                "codex_sessions",
                "quick_controls_timeout",
            ],
            Self::SystemNotifications => &[
                "windows_notifications",
                "suppress_native_toast",
                "focus_hides_notifications",
                "muted_apps",
                "high_priority_apps",
                "private_apps",
            ],
            Self::General => &["autostart", "monitor", "language", "settings_theme"],
            Self::Updates => &["update_check"],
        }
    }
}
/// Remove this feature's overrides while retaining legacy compatibility, calendar
/// credentials, and unknown keys. Legacy density can still provide a fallback.
pub fn reset_feature(text: &str, feature: Feature) -> String {
    config::remove_settings(text, feature.keys())
}
pub fn reset_all(text: &str) -> String {
    Feature::ALL
        .into_iter()
        .fold(text.to_owned(), |s, feature| reset_feature(&s, feature))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_default_matches_primary_locale() {
        for locale in ["tr-TR", "tr", "TR_tr", " tr-TR "] {
            assert_eq!(language_for_locale(locale), Language::Turkish, "{locale:?}");
        }
        for locale in ["en-US", "", "de-DE", "trx"] {
            assert_eq!(language_for_locale(locale), Language::English, "{locale:?}");
        }
    }

    #[test]
    fn language_default_yields_to_saved_choice_until_reset() {
        let system = Language::Turkish;
        assert_eq!(Settings::read("").general.language_or(system), system);

        let saved = "language = \"en\"\n";
        let general = Settings::read(saved).general;
        assert_eq!(general.language_or(system), Language::English);

        let reset = reset_feature(saved, Feature::General);
        assert!(config::read_value(&reset, "language").is_none());
        assert_eq!(Settings::read(&reset).general.language_or(system), system);
    }

    #[test]
    fn update_check_is_on_unless_turned_off() {
        let general = |text: &str| Settings::read(text).general;
        assert!(general("").update_check());
        assert!(general("update_check = \"maybe\"\n").update_check());
        assert!(!general("update_check = \"off\"\n").update_check());

        let saved = "update_check = \"off\"\nupdate_last_check = \"1700000000\"\n\
                     update_notified = \"1.2.3\"\n";
        assert_eq!(general(saved).update_last_check, Some(1_700_000_000));
        assert_eq!(general(saved).update_notified, Version::parse("1.2.3"));

        let reset = reset_feature(saved, Feature::Updates);
        assert!(general(&reset).update_check());
        assert_eq!(general(&reset).update_last_check, Some(1_700_000_000));
        assert_eq!(general(&reset).update_notified, Version::parse("1.2.3"));
    }

    #[test]
    fn native_osd_suppression_is_on_unless_turned_off() {
        let suppress = |text: &str| Settings::read(text).indicators.suppress_native_osd();
        let disabled = "indicator_style = \"ring\"\nsuppress_native_osd = \"off\"\n";

        assert!(suppress(""));
        assert!(suppress("ui_density = \"minimal\"\n"));
        assert!(!suppress(disabled));
        let reset = reset_feature(disabled, Feature::SystemIndicators);
        assert!(suppress(&reset));
        assert!(suppress(&reset_all(disabled)));
    }

    #[test]
    fn album_artwork_color_defaults_off() {
        for (text, expected, enabled) in [
            ("", None, false),
            ("album_artwork_color = \"on\"", Some(true), true),
            ("album_artwork_color = \"off\"", Some(false), false),
            ("album_artwork_color = \"maybe\"", None, false),
        ] {
            let music = Settings::read(text).music;
            assert_eq!(music.album_artwork_color, expected, "{text}");
            assert_eq!(music.album_artwork_color(), enabled, "{text}");
        }
    }

    #[test]
    fn music_reset_clears_album_artwork_color() {
        let text = "# header\nalbum_artwork_color = \"on\"\nsound_wave = \"off\"\n\
                    material = \"glass\"\ncalendar_ics_url = \"https://example.test/calendar\"\n\
                    unknown = \"keep\"\n";
        let music_reset = reset_feature(text, Feature::MusicPlayer);
        let all_reset = reset_all(text);

        for reset in [&music_reset, &all_reset] {
            assert!(!config::contains_setting(reset, "album_artwork_color"));
            assert!(!config::contains_setting(reset, "sound_wave"));
            assert_eq!(
                config::read_value(reset, "calendar_ics_url").as_deref(),
                Some("https://example.test/calendar")
            );
            assert_eq!(
                config::read_value(reset, "unknown").as_deref(),
                Some("keep")
            );
            assert!(reset.contains("# header"));
        }
        assert_eq!(
            config::read_value(&music_reset, "material").as_deref(),
            Some("glass")
        );
        assert!(!config::contains_setting(&all_reset, "material"));
    }

    #[test]
    fn the_ear_pause_is_on_unless_turned_off() {
        let ear = |text: &str| Settings::read(text).music.airpods_ear_pause();
        assert!(ear(""));
        assert!(ear("airpods_ear_pause = \"on\""));
        assert!(!ear("airpods_ear_pause = \"off\""));
        assert!(ear("airpods_ear_pause = \"maybe\""));
        let reset = reset_feature(
            "airpods_ear_pause = \"off\"
unknown = \"keep\"
",
            Feature::MusicPlayer,
        );
        assert_eq!(
            reset,
            "unknown = \"keep\"
"
        );
    }
    #[test]
    fn disabled_wave_stays_hidden_under_all_motion_constraints() {
        let settings = Settings::read("sound_wave = \"off\"\nwave_style = \"lively\"");
        for context in [
            RuntimeContext::default(),
            RuntimeContext {
                reduced_motion: true,
                energy_saver: true,
                ..Default::default()
            },
            RuntimeContext {
                force_wave_still: true,
                ..Default::default()
            },
        ] {
            assert_eq!(settings.wave(context).value, WaveBehavior::Hidden);
        }
        assert_eq!(settings.music.wave_style(), WaveStyle::Lively);
        let mut enabled = settings.clone();
        enabled.music.sound_wave = Some(true);
        assert_eq!(
            enabled.wave(RuntimeContext::default()).value,
            WaveBehavior::Animated
        );
        assert_eq!(settings.music.sound_wave, Some(false));
    }
    #[test]
    fn disabled_wave_retains_its_independent_style() {
        let settings = Settings::read(
            "sound_wave = \"off\"\nwave_style = \"lively\"\nmedia_layout = \"compact\"\n",
        );
        assert_eq!(settings.music.wave_style(), WaveStyle::Lively);
        assert!(matches!(
            settings.music.wave_style_availability(),
            Availability::ParentDisabled(_)
        ));
        let mut enabled = settings.clone();
        enabled.music.sound_wave = Some(true);
        assert_eq!(
            enabled.music.wave_style_availability(),
            Availability::Available
        );
        assert_eq!(enabled.music.wave_style(), WaveStyle::Lively);
        assert_eq!(enabled.music.media_layout, Some(MediaLayout::Compact));
    }

    #[test]
    fn windows_notifications_move_to_the_island_unless_turned_off() {
        let read = |text: &str| Settings::read(text).notifications;
        assert!(read("").windows_notifications());
        assert!(read("").suppress_native_toast());
        assert!(!read("windows_notifications = \"off\"\n").windows_notifications());
        assert!(!read("suppress_native_toast = \"off\"\n").suppress_native_toast());
    }

    #[test]
    fn sessions_are_off_unless_turned_on() {
        let read = |text| Settings::read(text).activities;
        let missing = read("config_version = \"2\"\n");
        assert!(!missing.claude_sessions());
        assert!(!missing.codex_sessions());
        let invalid = read("claude_sessions = \"yes\"\ncodex_sessions = \"true\"\n");
        assert!(!invalid.claude_sessions());
        assert!(!invalid.codex_sessions());
        let claude = read("claude_sessions = \"on\"\ncodex_sessions = \"off\"\n");
        assert!(claude.claude_sessions());
        assert!(!claude.codex_sessions());
        let codex = read("claude_sessions = \"off\"\ncodex_sessions = \"on\"\n");
        assert!(!codex.claude_sessions());
        assert!(codex.codex_sessions());
    }

    #[test]
    fn activities_reset_clears_both_session_keys() {
        let settings =
            "config_version = \"2\"\nclaude_sessions = \"on\"\ncodex_sessions = \"on\"\n";
        assert_eq!(
            reset_feature(settings, Feature::Activities),
            "config_version = \"2\"\n"
        );
    }

    #[test]
    fn activities_reset_takes_quick_controls_along_but_no_secrets() {
        let text = "# comment\nquick_controls_timeout = \"0\"\ntimer_presets = \"3, 7, 20, 30\"\ncalendar_ics_url = \"https://example.test/?secret=1\"\nunknown = \"keep\"\n";
        let reset = reset_feature(text, Feature::Activities);
        assert_eq!(Settings::read(text).quick_controls.timeout_seconds(), 0);
        assert_eq!(Settings::read(&reset).quick_controls.timeout_seconds(), 8);
        assert!(!reset.contains("timer_presets"));
        assert!(reset.contains("calendar_ics_url = \"https://example.test/?secret=1\""));
        assert!(reset.contains("# comment\n"));
        assert!(reset.contains("unknown = \"keep\""));
    }

    #[test]
    fn indicator_reset_preserves_music_and_legacy_fallback() {
        let text = "ui_density = \"minimal\"\nindicator_style = \"context\"\nmedia_layout = \"informative\"\nsound_wave = \"off\"\n";
        let result = reset_feature(text, Feature::SystemIndicators);
        let settings = Settings::read(&result);
        assert_eq!(settings.indicators.indicator_style, None);
        assert_eq!(
            settings.presentation().indicator_style,
            IndicatorStyle::Ring
        );
        assert_eq!(
            settings.presentation().media_layout,
            MediaLayout::Informative
        );
        assert_eq!(settings.music.sound_wave, Some(false));
        assert!(result.contains("ui_density = \"minimal\""));
    }
    #[test]
    fn overrides_and_legacy_are_independent() {
        let settings = Settings::read(
            "ui_density = \"detailed\"\nindicator_style = \"ring\"\nmedia_layout = \"bad\"\nquick_controls_timeout = \"999\"",
        );
        assert_eq!(
            settings.indicators.indicator_style,
            Some(IndicatorStyle::Ring)
        );
        assert_eq!(settings.music.media_layout, None);
        assert_eq!(
            settings.presentation().media_layout,
            MediaLayout::Informative
        );
        assert_eq!(settings.quick_controls.timeout_seconds, None);
        assert_eq!(
            Settings::read("").presentation(),
            PresentationPreferences::default()
        );
    }
    #[test]
    fn black_is_the_default_material() {
        assert_eq!(Material::default(), Material::Black);
        let settings = Settings::read("");
        assert_eq!(
            settings.material(RuntimeContext::default()),
            Effective {
                value: Material::Black,
                constraint: None,
            }
        );
    }

    #[test]
    fn liquid_material_is_temporarily_constrained() {
        let settings = Settings::read("material = \"liquid\"");
        for (context, value, constraint) in [
            (RuntimeContext::default(), Material::Liquid, None),
            (
                RuntimeContext {
                    energy_saver: true,
                    ..Default::default()
                },
                Material::Black,
                Some(Constraint::EnergySaver),
            ),
            (
                RuntimeContext {
                    transparency_disabled: true,
                    ..Default::default()
                },
                Material::Black,
                Some(Constraint::TransparencyDisabled),
            ),
        ] {
            assert_eq!(settings.material(context), Effective { value, constraint });
            assert_eq!(settings.appearance.material, Some(Material::Liquid));
        }
    }

    #[test]
    fn liquid_look_reads_choices_and_defaults_to_clear() {
        for (line, stored) in [
            ("", None),
            ("liquid_look = \"future\"\n", None),
            ("liquid_look = \"clear\"\n", Some(LiquidLook::Clear)),
            ("liquid_look = \"vivid\"\n", Some(LiquidLook::Vivid)),
        ] {
            let text = format!("{line}material = \"liquid\"\nsound_wave = \"off\"\n");
            let settings = Settings::read(&text);
            assert_eq!(settings.appearance.liquid_look, stored);
            assert_eq!(
                settings.appearance.liquid_look(),
                stored.unwrap_or(LiquidLook::Clear)
            );
            assert_eq!(settings.appearance.material(), Material::Liquid);
            assert!(!settings.music.sound_wave());
        }
    }

    #[test]
    fn appearance_and_full_reset_clear_liquid_look() {
        let text = "liquid_look = \"vivid\"\nmaterial = \"liquid\"\n";
        for reset in [reset_feature(text, Feature::Appearance), reset_all(text)] {
            assert!(!config::contains_setting(&reset, "liquid_look"));
            assert_eq!(
                Settings::read(&reset).appearance.liquid_look(),
                LiquidLook::Clear
            );
        }
    }

    #[test]
    fn appearance_reset_restores_black() {
        let text = reset_feature("material = \"liquid\"\n", Feature::Appearance);
        assert!(!config::contains_setting(&text, "material"));
        let settings = Settings::read(&text);
        assert_eq!(settings.appearance.material, None);
        assert_eq!(settings.appearance.material(), Material::Black);
    }

    #[test]
    fn constraints_do_not_change_preferences() {
        let settings = Settings::read("sound_wave = \"on\"\nmaterial = \"glass\"");
        let saver = RuntimeContext {
            energy_saver: true,
            ..Default::default()
        };
        assert_eq!(
            settings.wave(saver).constraint,
            Some(Constraint::EnergySaver)
        );
        assert_eq!(settings.material(saver).value, Material::Black);
        assert_eq!(
            settings.wave(RuntimeContext::default()).value,
            WaveBehavior::Animated
        );
        assert_eq!(
            settings.material(RuntimeContext::default()).value,
            Material::Glass
        );
        assert_eq!(settings.music.sound_wave, Some(true));
    }
    #[test]
    fn resets_keep_secrets_other_features_comments_and_duplicates_safe() {
        let text = "# header\r\ncalendar_ics_url = \"https://example/?token=secret#x\"\r\nui_density = \"detailed\"\r\nmedia_layout = \"compact\" # chosen\r\nmedia_layout = \"informative\"\r\nindicator_style = \"ring\"\r\nunknown = \"keep\"\r\n";
        let reset = reset_feature(text, Feature::MusicPlayer);
        let settings = Settings::read(&reset);
        assert_eq!(settings.music.media_layout, None);
        assert_eq!(
            settings.presentation().media_layout,
            MediaLayout::Informative
        );
        assert_eq!(
            settings.presentation().indicator_style,
            IndicatorStyle::Ring
        );
        assert!(reset.contains("# chosen"));
        assert!(reset.contains("token=secret#x"));
        assert!(reset.contains("unknown = \"keep\""));
        assert_eq!(
            config::read_value(&reset, "calendar_ics_url").unwrap(),
            "https://example/?token=secret#x"
        );
        let all = reset_all(text);
        let all_settings = Settings::read(&all);
        assert_eq!(all_settings.music.media_layout, None);
        assert_eq!(all_settings.indicators.indicator_style, None);
        assert_eq!(
            all_settings.presentation().media_layout,
            MediaLayout::Informative
        );
        assert!(all.contains("token=secret#x"));
    }

    #[test]
    fn settings_theme_round_trips_and_defaults_to_system() {
        assert_eq!(
            Settings::read("").appearance.settings_theme(),
            SettingsTheme::System
        );
        for theme in SettingsTheme::ALL {
            let text = format!("settings_theme = \"{}\"\n", theme.setting());
            assert_eq!(Settings::read(&text).appearance.settings_theme, Some(theme));
            assert_eq!(Settings::read(&text).appearance.settings_theme(), theme);
        }
        assert_eq!(
            Settings::read("settings_theme = \"neon\"")
                .appearance
                .settings_theme,
            None
        );
    }

    #[test]
    fn preference_source_prioritizes_runtime_constraint_over_override() {
        assert_eq!(preference_source(false, false), PreferenceSource::Default);
        assert_eq!(preference_source(true, false), PreferenceSource::Custom);
        assert_eq!(preference_source(false, true), PreferenceSource::Automatic);
        assert_eq!(preference_source(true, true), PreferenceSource::Automatic);
    }

    #[test]
    fn window_bounds_clamp_keeps_window_inside_work_area() {
        let work = WindowBounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let offscreen = WindowBounds {
            x: 3200,
            y: -200,
            width: 2400,
            height: 300,
        };
        let clamped = offscreen.clamp_to_work_area(work, 520, 420);
        assert_eq!(
            clamped,
            WindowBounds {
                x: 0,
                y: 0,
                width: 1920,
                height: 420,
            }
        );

        let tiny_work = WindowBounds {
            x: 100,
            y: 50,
            width: 400,
            height: 300,
        };
        let clamped_tiny = offscreen.clamp_to_work_area(tiny_work, 520, 420);
        assert_eq!(clamped_tiny, tiny_work);
    }

    #[test]
    fn levels_show_in_full_screen_unless_turned_off() {
        let shown = |text: &str| Settings::read(text).indicators.fullscreen_levels();
        let off = "fullscreen_levels = \"off\"\n";
        assert!(shown(""));
        assert!(!shown(off));
        assert!(shown(&reset_feature(off, Feature::SystemIndicators)));
    }
}
