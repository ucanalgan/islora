//! What the settings window shows and where, in DIPs. Nothing here draws, so the
//! layout and what each click means can be tested without a window.

pub use island_core::geometry::Rect;
use island_core::layout::{
    IslandStyle, Material, ProgressStyle, StartMode, TaskLayout, WavePattern, WaveShape, WaveStyle,
};

use island_core::presentation::{IndicatorStyle, MediaLayout, PresentationPreferences};

pub const WINDOW_WIDTH: f32 = 760.0;
pub const WINDOW_HEIGHT: f32 = 540.0;
pub const SIDEBAR_WIDTH: f32 = 190.0;

const LEFT: f32 = SIDEBAR_WIDTH + 28.0;
const WIDTH: f32 = WINDOW_WIDTH - LEFT - 28.0;
const TOP: f32 = 72.0;
const GAP: f32 = 10.0;
const ROW_HEIGHT: f32 = 46.0;
const CHOICE_HEIGHT: f32 = 44.0;
const BUTTON_HEIGHT: f32 = 40.0;
const STEP_SIZE: f32 = 32.0;
const CONFIG_STATUS_FIRST_Y: f32 = 468.0;
const CONFIG_STATUS_SECOND_Y: f32 = 486.0;
const VERSION_WITH_STATUS_Y: f32 = 506.0;

/// How far one press of a duration's buttons moves it, in minutes.
const PRESET_STEP: u64 = 5;
const LONGEST_PRESET: u64 = 720;

/// Where the small picture of the island goes on the appearance and layout pages.
pub const PREVIEW: Rect = Rect {
    x: LEFT,
    y: TOP,
    width: WIDTH,
    height: 96.0,
};
/// The box for the calendar address, which Windows draws itself.
pub const ADDRESS_FIELD: Rect = Rect {
    x: LEFT,
    y: TOP + 26.0,
    width: WIDTH,
    height: 40.0,
};

/// Every notice that can be turned off: its name in the settings file and its label.
pub const NOTICES: [(&str, &str); 20] = [
    ("volume", "Ses düzeyi"),
    ("brightness", "Parlaklık"),
    ("audio_output", "Ses çıkışı"),
    ("microphone", "Mikrofon"),
    ("microphone_use", "Mikrofon kullanımı"),
    ("camera", "Kamera"),
    ("internet", "İnternet"),
    ("wifi", "Wi-Fi"),
    ("vpn", "VPN"),
    ("airplane", "Uçak modu"),
    ("bluetooth_battery", "Bluetooth pili"),
    ("usb", "USB"),
    ("display", "Ekranlar"),
    ("screenshot", "Ekran görüntüsü"),
    ("clipboard", "Kopyalama"),
    ("track_change", "Şarkı değişimi"),
    ("battery_saver", "Enerji tasarrufu"),
    ("keyboard_language", "Klavye dili"),
    ("cpu", "İşlemci"),
    ("memory", "Bellek"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Appearance,
    Layout,
    Notices,
    Calendar,
    Durations,
    General,
}

impl Page {
    pub const ALL: [Page; 6] = [
        Page::Appearance,
        Page::Layout,
        Page::Notices,
        Page::Calendar,
        Page::Durations,
        Page::General,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Page::Appearance => "Görünüm",
            Page::Layout => "Düzen",
            Page::Notices => "Bildirimler",
            Page::Calendar => "Takvim",
            Page::Durations => "Süreler",
            Page::General => "Genel",
        }
    }

    /// Whether this page shows the small picture of the island.
    pub fn has_preview(self) -> bool {
        matches!(self, Page::Appearance | Page::Layout)
    }
}

/// What a click on a control asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open(Page),
    Material(Material),
    IndicatorStyle(IndicatorStyle),
    MediaLayout(MediaLayout),
    Style(IslandStyle),
    Layout(TaskLayout),
    Progress(ProgressStyle),
    MonitorStep { next: bool },
    SoundWave,
    ReducedMotion,
    VisibleIdle,
    QuickTimeout { next: bool },
    WaveStyle(WaveStyle),
    WaveShape(WaveShape),
    WavePattern(WavePattern),
    Notice(usize),
    WindowsNotifications,
    FocusHidesNotifications,
    ClearMutedApps,
    Preset { index: usize, longer: bool },
    Mode(StartMode),
    SaveCalendar,
    Autostart,
    Demo,
    Reload,
    EditFile,
    Quit,
}

/// What the keyboard is on: a control, or the box for the calendar address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Control(Action),
    Address,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Tab { selected: bool },
    Choice { selected: bool },
    Switch { on: bool },
    Button,
    Step,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub action: Action,
    pub look: Look,
    pub bounds: Rect,
    pub label: String,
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
    pub material: Material,
    pub preferences: PresentationPreferences,
    pub style: IslandStyle,
    pub layout: TaskLayout,
    pub progress: ProgressStyle,
    pub monitor_label: String,
    pub sound_wave: bool,
    pub reduced_motion: bool,
    pub visible_idle: bool,
    pub quick_timeout: u64,
    pub battery_saver: bool,
    pub wave_style: WaveStyle,
    pub wave_shape: WaveShape,
    pub wave_pattern: WavePattern,
    pub notices_off: Vec<String>,
    pub windows_notifications: bool,
    pub focus_hides_notifications: bool,
    pub muted_app_count: usize,
    pub presets: [u64; 4],
    pub mode: StartMode,
    pub autostart: bool,
    pub demo_running: bool,
    /// The answer to the last attempt to save the calendar address.
    pub calendar_note: Option<&'static str>,
    /// Access denial or worker failure for Windows notifications, if any.
    pub notification_note: Option<&'static str>,
    /// Action waiting for a second click/press to confirm a destructive reset.
    pub confirm_action: Option<Action>,
    /// What is wrong with the settings file and what to do, two lines; None while settings work normally.
    pub config_status: Option<(&'static str, &'static str)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub controls: Vec<Control>,
    pub labels: Vec<Label>,
}

impl View {
    pub fn action_at(&self, x: f32, y: f32) -> Option<Action> {
        self.controls
            .iter()
            .find(|control| control.bounds.contains(x, y))
            .map(|control| control.action)
    }

    pub fn bounds_of(&self, action: Action) -> Option<Rect> {
        self.controls
            .iter()
            .find(|control| control.action == action)
            .map(|control| control.bounds)
    }

    /// What Tab walks through, in reading order: the pages, then the page.
    pub fn focus_order(&self, page: Page) -> Vec<Focus> {
        let mut order: Vec<Focus> = self
            .controls
            .iter()
            .map(|control| Focus::Control(control.action))
            .collect();
        if page == Page::Calendar {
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
        });
    }

    fn caption_in(&mut self, text: impl Into<String>, x: f32, y: f32, width: f32) {
        let bounds = Rect {
            x,
            y,
            width,
            height: 20.0,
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

    fn caption(&mut self, text: impl Into<String>, y: f32) {
        self.caption_in(text, LEFT, y, WIDTH);
    }

    /// Equal choices side by side within an arbitrary horizontal band.
    fn choices_in<const N: usize>(
        &mut self,
        x: f32,
        y: f32,
        total_width: f32,
        height: f32,
        items: [(Action, bool, &str); N],
    ) {
        let gap = 8.0;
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

    /// Two equal choices side by side.
    fn choices<const N: usize>(&mut self, y: f32, items: [(Action, bool, &str); N]) {
        let width = (WIDTH - GAP * (N - 1) as f32) / N as f32;
        for (index, (action, selected, label)) in items.into_iter().enumerate() {
            let x = LEFT + index as f32 * (width + GAP);
            let bounds = Rect {
                x,
                y,
                width,
                height: CHOICE_HEIGHT,
            };
            self.control(action, Look::Choice { selected }, bounds, label);
        }
    }
}

pub fn view(state: &SettingsState) -> View {
    let mut view = View::default();
    view.labels.push(Label {
        text: "Islora".to_owned(),
        bounds: Rect {
            x: 26.0,
            y: 22.0,
            width: SIDEBAR_WIDTH - 40.0,
            height: 32.0,
        },
        size: 20.0,
        bold: true,
        opacity: 1.0,
        centered: false,
    });
    for (index, page) in Page::ALL.into_iter().enumerate() {
        let bounds = Rect {
            x: 14.0,
            y: 66.0 + index as f32 * 42.0,
            width: SIDEBAR_WIDTH - 28.0,
            height: 38.0,
        };
        view.control(
            Action::Open(page),
            Look::Tab {
                selected: page == state.page,
            },
            bounds,
            page.label(),
        );
    }
    view.labels.push(Label {
        text: state.page.label().to_owned(),
        bounds: Rect {
            x: LEFT,
            y: 22.0,
            width: WIDTH,
            height: 36.0,
        },
        size: 24.0,
        bold: true,
        opacity: 1.0,
        centered: false,
    });
    match state.page {
        Page::Appearance => appearance(&mut view, state),
        Page::Layout => layout(&mut view, state),
        Page::Notices => notices(&mut view, state),
        Page::Calendar => calendar(&mut view, state),
        Page::Durations => durations(&mut view, state),
        Page::General => general(&mut view, state),
    }
    view
}

fn appearance(view: &mut View, state: &SettingsState) {
    view.caption(
        "Seçimlerin gerçek island'a da hemen uygulanır",
        PREVIEW.y + PREVIEW.height + 6.0,
    );
    let half = (WIDTH - GAP) / 2.0;
    let right_x = LEFT + half + GAP;
    view.caption_in("Tasarım", LEFT, 198.0, half);
    view.choices_in(
        LEFT,
        218.0,
        half,
        36.0,
        [
            (
                Action::Material(Material::Black),
                state.material == Material::Black,
                "Siyah",
            ),
            (
                Action::Material(Material::Glass),
                state.material == Material::Glass,
                "Cam",
            ),
        ],
    );
    view.caption_in("Biçim", right_x, 198.0, half);
    view.choices_in(
        right_x,
        218.0,
        half,
        36.0,
        [
            (
                Action::Style(IslandStyle::Island),
                state.style == IslandStyle::Island,
                "Island",
            ),
            (
                Action::Style(IslandStyle::Notch),
                state.style == IslandStyle::Notch,
                "Notch",
            ),
        ],
    );
    let row = Rect {
        x: LEFT,
        y: 262.0,
        width: WIDTH,
        height: 38.0,
    };
    view.control(
        Action::SoundWave,
        Look::Switch {
            on: state.sound_wave,
        },
        row,
        "Ses dalgası",
    );
    view.caption("Dekoratif müzik göstergesi; ses analizi yapmaz", 304.0);
    view.caption("Dalga şekli", 328.0);
    view.choices_in(
        LEFT,
        348.0,
        WIDTH,
        36.0,
        WaveShape::ALL.map(|shape| {
            (
                Action::WaveShape(shape),
                state.wave_shape == shape,
                shape.label(),
            )
        }),
    );
    view.caption_in("Dalga deseni", LEFT, 392.0, half);
    view.choices_in(
        LEFT,
        412.0,
        half,
        36.0,
        WavePattern::ALL.map(|pattern| {
            (
                Action::WavePattern(pattern),
                state.wave_pattern == pattern,
                pattern.label(),
            )
        }),
    );
    view.caption_in("Dalga hareketi", right_x, 392.0, half);
    view.choices_in(
        right_x,
        412.0,
        half,
        36.0,
        WaveStyle::ALL.map(|style| {
            (
                Action::WaveStyle(style),
                state.wave_style == style,
                style.label(),
            )
        }),
    );
    view.caption("Sistem göstergesi görünümü", 458.0);
    view.choices_in(
        LEFT,
        478.0,
        WIDTH,
        40.0,
        IndicatorStyle::ALL.map(|style| {
            (
                Action::IndicatorStyle(style),
                state.preferences.indicator_style == style,
                style.label(),
            )
        }),
    );
}

/// How a short task shares the island with music, and how a send shows.
fn layout(view: &mut View, state: &SettingsState) {
    view.caption(
        "Örnek: müzik çalarken telefona gönderilen bir dosya",
        PREVIEW.y + PREVIEW.height + 6.0,
    );
    view.caption(
        "Müzik ile Odak, zamanlayıcı veya gönderim birlikteyken",
        200.0,
    );
    view.choices(
        222.0,
        TaskLayout::ALL.map(|layout| {
            (
                Action::Layout(layout),
                state.layout == layout,
                layout.label(),
            )
        }),
    );
    view.caption(layout_note(state.layout), 272.0);
    view.caption("Telefona gönderirken açık görünümde ilerleme", 312.0);
    view.choices(
        334.0,
        ProgressStyle::ALL.map(|style| {
            (
                Action::Progress(style),
                state.progress == style,
                style.label(),
            )
        }),
    );
    view.caption("Kapalıyken ilerleme her zaman küçük bir halkadır", 384.0);
    view.caption("Island'ın görüneceği ekran", 412.0);
    let y = 438.0;
    view.control(
        Action::MonitorStep { next: false },
        Look::Step,
        Rect {
            x: LEFT,
            y,
            width: STEP_SIZE,
            height: STEP_SIZE,
        },
        "‹",
    );
    view.control(
        Action::MonitorStep { next: true },
        Look::Step,
        Rect {
            x: LEFT + WIDTH - STEP_SIZE,
            y,
            width: STEP_SIZE,
            height: STEP_SIZE,
        },
        "›",
    );
    view.labels.push(Label {
        text: state.monitor_label.clone(),
        bounds: Rect {
            x: LEFT + STEP_SIZE,
            y,
            width: WIDTH - STEP_SIZE * 2.0,
            height: STEP_SIZE,
        },
        size: 14.0,
        bold: true,
        opacity: 1.0,
        centered: true,
    });
    view.caption("Müzik görünümü", 475.0);
    view.choices(
        495.0,
        MediaLayout::ALL.map(|layout| {
            (
                Action::MediaLayout(layout),
                state.preferences.media_layout == layout,
                layout.label(),
            )
        }),
    );
}

/// One line on what the chosen layout does.
pub fn layout_note(layout: TaskLayout) -> &'static str {
    match layout {
        TaskLayout::Bubble => "Müzik pill'de kalır, iş yanındaki baloncukta görünür",
        TaskLayout::Shared => "Tek pill ikisini gösterir: solda müzik, sağda iş",
        TaskLayout::Front => "İş pill'i alır, müzik yandaki baloncuğa geçer",
    }
}

fn notices(view: &mut View, state: &SettingsState) {
    const COLUMNS: usize = 3;
    let width = (WIDTH - GAP * (COLUMNS - 1) as f32) / COLUMNS as f32;
    let rows = NOTICES.len().div_ceil(COLUMNS);
    for (index, (setting, label)) in NOTICES.into_iter().enumerate() {
        let column = index / rows;
        let row = index % rows;
        let bounds = Rect {
            x: LEFT + column as f32 * (width + GAP),
            y: TOP + row as f32 * 42.0,
            width,
            height: 36.0,
        };
        let on = !state.notices_off.iter().any(|name| name == setting);
        view.control(Action::Notice(index), Look::Switch { on }, bounds, label);
    }
    let notifications = Rect {
        x: LEFT,
        y: 380.0,
        width: WIDTH,
        height: 42.0,
    };
    view.control(
        Action::WindowsNotifications,
        Look::Switch {
            on: state.windows_notifications,
        },
        notifications,
        "Windows bildirimlerini göster",
    );
    let focus = Rect {
        x: LEFT,
        y: 426.0,
        width: WIDTH,
        height: 42.0,
    };
    view.control(
        Action::FocusHidesNotifications,
        Look::Switch {
            on: state.focus_hides_notifications,
        },
        focus,
        "Odak oturumunda gizle",
    );
    if state.muted_app_count > 0 {
        let clear = Rect {
            x: LEFT,
            y: 478.0,
            width: 210.0,
            height: 36.0,
        };
        let label = if state.confirm_action == Some(Action::ClearMutedApps) {
            format!("Sıfırlamayı onayla ({})", state.muted_app_count)
        } else {
            format!("Sessiz uygulamaları sıfırla ({})", state.muted_app_count)
        };
        view.control(Action::ClearMutedApps, Look::Button, clear, label);
    }
    view.caption(
        state.notification_note.unwrap_or(
            "Bildirimde sağ tık: uygulamayı sessize al · Erişim için Windows izni gerekir",
        ),
        518.0,
    );
}

fn calendar(view: &mut View, state: &SettingsState) {
    view.caption("Takvim adresi", TOP);
    view.caption(
        "Google Takvim'de: Ayarlar > takviminin adı > Takvimi entegre et >",
        TOP + 72.0,
    );
    view.caption(
        "iCal biçiminde gizli adres. Bu adres şifre gibidir, kimseyle paylaşma.",
        TOP + 92.0,
    );
    let button = Rect {
        x: LEFT,
        y: TOP + 126.0,
        width: 190.0,
        height: BUTTON_HEIGHT,
    };
    view.control(
        Action::SaveCalendar,
        Look::Button,
        button,
        "Kaydet ve yenile",
    );
    if let Some(note) = state.calendar_note {
        view.caption(note, TOP + 176.0);
    }
}

fn durations(view: &mut View, state: &SettingsState) {
    view.caption("Ana görünümdeki süre düğmeleri", TOP);
    let width = (WIDTH - GAP * 3.0) / 4.0;
    for (index, minutes) in state.presets.into_iter().enumerate() {
        let x = LEFT + index as f32 * (width + GAP);
        let y = TOP + 26.0;
        let shorter = Rect {
            x,
            y,
            width: STEP_SIZE,
            height: STEP_SIZE,
        };
        let longer = Rect {
            x: x + width - STEP_SIZE,
            y,
            width: STEP_SIZE,
            height: STEP_SIZE,
        };
        view.control(
            Action::Preset {
                index,
                longer: false,
            },
            Look::Step,
            shorter,
            "−",
        );
        view.control(
            Action::Preset {
                index,
                longer: true,
            },
            Look::Step,
            longer,
            "+",
        );
        view.labels.push(Label {
            text: format!("{minutes} dk"),
            bounds: Rect {
                x: x + STEP_SIZE,
                y,
                width: width - STEP_SIZE * 2.0,
                height: STEP_SIZE,
            },
            size: 14.0,
            bold: true,
            opacity: 1.0,
            centered: true,
        });
    }
    view.caption("Düğmeler ne başlatsın", TOP + 84.0);
    view.choices(
        TOP + 108.0,
        [
            (
                Action::Mode(StartMode::Focus),
                state.mode == StartMode::Focus,
                "Odak",
            ),
            (
                Action::Mode(StartMode::Timer),
                state.mode == StartMode::Timer,
                "Zamanlayıcı",
            ),
        ],
    );
    view.caption(
        "Odak, Windows Odak oturumu başlatır ve bildirimleri susturabilir",
        TOP + 160.0,
    );
}

fn general(view: &mut View, state: &SettingsState) {
    let row = Rect {
        x: LEFT,
        y: TOP,
        width: WIDTH,
        height: ROW_HEIGHT,
    };
    view.control(
        Action::Autostart,
        Look::Switch {
            on: state.autostart,
        },
        row,
        "Windows ile başlat",
    );
    let demo = if state.demo_running {
        "Demoyu durdur"
    } else {
        "Demoyu başlat"
    };
    let buttons = [
        (Action::Demo, demo),
        (Action::Reload, "Takvimi ve ayarları yenile"),
        (Action::EditFile, "Ayar dosyasını aç"),
        (Action::Quit, "Islora'dan çık"),
    ];
    for (index, (action, label)) in buttons.into_iter().enumerate() {
        let y = TOP + 66.0 + index as f32 * (BUTTON_HEIGHT + GAP);
        let bounds = Rect {
            x: LEFT,
            y,
            width: 240.0,
            height: BUTTON_HEIGHT,
        };
        view.control(action, Look::Button, bounds, label);
    }
    let half = (WIDTH - GAP) / 2.0;
    let motion = Rect {
        x: LEFT,
        y: 348.0,
        width: half,
        height: ROW_HEIGHT,
    };
    view.control(
        Action::ReducedMotion,
        Look::Switch {
            on: state.reduced_motion,
        },
        motion,
        "Hareketi azalt",
    );
    let idle = Rect {
        x: LEFT + half + GAP,
        y: 348.0,
        width: half,
        height: ROW_HEIGHT,
    };
    view.control(
        Action::VisibleIdle,
        Look::Switch {
            on: state.visible_idle,
        },
        idle,
        "Boşta görünür",
    );
    view.caption("Hızlı Kontroller otomatik kapansın", 405.0);
    let y = 432.0;
    view.control(
        Action::QuickTimeout { next: false },
        Look::Step,
        Rect {
            x: LEFT,
            y,
            width: STEP_SIZE,
            height: STEP_SIZE,
        },
        "−",
    );
    view.control(
        Action::QuickTimeout { next: true },
        Look::Step,
        Rect {
            x: LEFT + WIDTH - STEP_SIZE,
            y,
            width: STEP_SIZE,
            height: STEP_SIZE,
        },
        "+",
    );
    let timeout = if state.quick_timeout == 0 {
        "Kapalı".to_owned()
    } else {
        format!("{} sn", state.quick_timeout)
    };
    view.labels.push(Label {
        text: timeout,
        bounds: Rect {
            x: LEFT + STEP_SIZE,
            y,
            width: WIDTH - STEP_SIZE * 2.0,
            height: STEP_SIZE,
        },
        size: 14.0,
        bold: true,
        opacity: 1.0,
        centered: true,
    });
    let version_y = if let Some((what, todo)) = state.config_status {
        for (text, y, bold, opacity) in [
            (what, CONFIG_STATUS_FIRST_Y, true, 0.9),
            (todo, CONFIG_STATUS_SECOND_Y, false, 0.65),
        ] {
            view.labels.push(Label {
                text: text.to_owned(),
                bounds: Rect {
                    x: LEFT,
                    y,
                    width: WIDTH,
                    height: 18.0,
                },
                size: 12.5,
                bold,
                opacity,
                centered: false,
            });
        }
        VERSION_WITH_STATUS_Y
    } else {
        WINDOW_HEIGHT - 44.0
    };
    view.caption(format!("Islora {}", env!("CARGO_PKG_VERSION")), version_y);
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
        || (text.starts_with("https://") || text.starts_with("http://"))
            && !text.contains(|c: char| c == '"' || c.is_whitespace() || c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(page: Page) -> SettingsState {
        SettingsState {
            page,
            material: Material::Black,
            preferences: PresentationPreferences::default(),
            style: IslandStyle::Island,
            layout: TaskLayout::Bubble,
            progress: ProgressStyle::Ring,
            monitor_label: "Ekran 1 · Birincil".into(),
            sound_wave: true,
            reduced_motion: false,
            visible_idle: false,
            quick_timeout: 8,
            battery_saver: false,
            wave_style: WaveStyle::Normal,
            wave_shape: WaveShape::FluidWave,
            wave_pattern: WavePattern::Drift,
            notices_off: Vec::new(),
            windows_notifications: false,
            focus_hides_notifications: true,
            muted_app_count: 0,
            presets: [5, 15, 25, 45],
            mode: StartMode::Focus,
            autostart: false,
            demo_running: false,
            calendar_note: Some("Kaydedildi"),
            notification_note: None,
            confirm_action: None,
            config_status: None,
        }
    }

    fn overlaps(a: Rect, b: Rect) -> bool {
        a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
    }

    #[test]
    fn general_shows_config_status_lines() {
        let mut current = state(Page::General);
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
    fn general_without_config_status_is_unchanged() {
        let view = view(&state(Page::General));
        assert!(
            view.labels
                .iter()
                .all(|label| label.text != "Birinci satır" && label.text != "İkinci satır")
        );
        let version = view
            .labels
            .iter()
            .find(|label| label.text.starts_with("Islora "))
            .unwrap();
        assert_eq!(version.bounds.y, WINDOW_HEIGHT - 44.0);
    }

    #[test]
    fn config_status_keeps_focus_order() {
        let mut current = state(Page::General);
        let without = view(&current).focus_order(Page::General);
        current.config_status = Some(("Birinci satır", "İkinci satır"));
        assert_eq!(view(&current).focus_order(Page::General), without);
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
            let mut current = state(Page::General);
            let (what, todo) = status.lines();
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
    fn every_page_stays_inside_the_window_without_overlaps() {
        for page in Page::ALL {
            let view = view(&state(page));
            let mut rects: Vec<Rect> = view.controls.iter().map(|control| control.bounds).collect();
            rects.extend(view.labels.iter().map(|label| label.bounds));
            if page.has_preview() {
                rects.push(PREVIEW);
            }
            if page == Page::Calendar {
                rects.push(ADDRESS_FIELD);
            }
            for (index, rect) in rects.iter().enumerate() {
                assert!(
                    rect.x >= 0.0 && rect.x + rect.width <= WINDOW_WIDTH,
                    "{page:?} {rect:?}"
                );
                assert!(
                    rect.y >= 0.0 && rect.y + rect.height <= WINDOW_HEIGHT,
                    "{page:?} {rect:?}"
                );
                for other in &rects[index + 1..] {
                    assert!(!overlaps(*rect, *other), "{page:?} {rect:?} {other:?}");
                }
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
                        selected: to == from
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
        assert_eq!(first, Some(Focus::Control(Action::Open(Page::Appearance))));
        let order = view.focus_order(current.page);
        assert_eq!(
            order[Page::ALL.len()],
            Focus::Control(Action::Material(Material::Black))
        );
        let last = *order.last().unwrap();
        assert_eq!(view.step_focus(current.page, Some(last), true), first);
        assert_eq!(view.step_focus(current.page, first, false), Some(last));
        assert_eq!(view.step_focus(current.page, None, false), Some(last));
    }

    #[test]
    fn the_address_box_comes_before_its_save_button() {
        let current = state(Page::Calendar);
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
        assert_eq!(view.action_at(PREVIEW.x + 5.0, PREVIEW.y + 5.0), None);
        assert_eq!(view.action_at(-1.0, -1.0), None);
    }

    #[test]
    fn the_appearance_page_shows_what_is_in_effect() {
        let mut current = state(Page::Appearance);
        current.material = Material::Glass;
        current.style = IslandStyle::Notch;
        current.sound_wave = false;
        current.wave_style = WaveStyle::Calm;
        let view = view(&current);
        let look = |action| {
            view.controls
                .iter()
                .find(|control| control.action == action)
                .unwrap()
                .look
        };
        assert_eq!(
            look(Action::Material(Material::Glass)),
            Look::Choice { selected: true }
        );
        assert_eq!(
            look(Action::Material(Material::Black)),
            Look::Choice { selected: false }
        );
        assert_eq!(
            look(Action::Style(IslandStyle::Notch)),
            Look::Choice { selected: true }
        );
        assert_eq!(
            look(Action::Style(IslandStyle::Island)),
            Look::Choice { selected: false }
        );
        assert_eq!(look(Action::SoundWave), Look::Switch { on: false });
        assert_eq!(
            look(Action::WaveStyle(WaveStyle::Calm)),
            Look::Choice { selected: true }
        );
    }

    #[test]
    fn feature_appearance_choices_are_selectable_and_keyboard_reachable() {
        for page in [Page::Appearance, Page::Layout] {
            let current = state(page);
            let view = view(&current);
            let actions: Vec<Action> = match page {
                Page::Appearance => IndicatorStyle::ALL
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
    fn the_layout_page_offers_each_layout_by_name_and_the_progress_style() {
        let mut current = state(Page::Layout);
        current.layout = TaskLayout::Shared;
        current.progress = ProgressStyle::Fill;
        let view = view(&current);
        let choice = |action| {
            view.controls
                .iter()
                .find(|control| control.action == action)
                .unwrap()
        };
        for layout in TaskLayout::ALL {
            let control = choice(Action::Layout(layout));
            assert_eq!(control.label, layout.label());
            assert_eq!(
                control.look,
                Look::Choice {
                    selected: layout == TaskLayout::Shared
                }
            );
        }
        assert_eq!(
            choice(Action::Progress(ProgressStyle::Fill)).look,
            Look::Choice { selected: true }
        );
        assert!(
            view.labels
                .iter()
                .any(|label| label.text == layout_note(TaskLayout::Shared))
        );
        // The appearance page no longer has the progress choice.
        let appearance = super::view(&state(Page::Appearance));
        assert!(
            appearance
                .controls
                .iter()
                .all(|control| !matches!(control.action, Action::Progress(_)))
        );
    }

    #[test]
    fn a_turned_off_notice_shows_as_off() {
        let mut current = state(Page::Notices);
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
        assert!(!is_calendar_address("example.com/basic.ics"));
        assert!(!is_calendar_address("https://example.com/a b.ics"));
        assert!(!is_calendar_address("https://example.com/a\".ics"));
    }
}
