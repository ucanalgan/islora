//! System indicators, and the logic for which events deserve one.

use crate::i18n::{self, t};
use crate::settings::Language;
use std::sync::Arc;

use crate::activity::{Activity, Icon, IndicatorContext, Kind, Millis};

/// A level stays briefly, since it usually changes in a burst of steps.
const LEVEL_MS: Millis = 1_800;
const NOTICE_MS: Millis = 2_800;
/// A confirmation of something the user just did needs only a glance.
const BRIEF_MS: Millis = 1_200;
/// Long enough to reach it with the pointer and open it.
pub const SCREENSHOT_MS: Millis = 6_000;
/// Warns once on the way down past each of these percentages.
const BATTERY_WARNINGS: [u8; 2] = [20, 10];
/// Energy Saver dims the screen when it turns on and brightens it again when
/// it turns off, in one step or several and sometimes a moment later. Changes
/// of brightness that soon after belong to it and would cover its own notice,
/// so they stay quiet. Each step keeps the quiet a little longer, up to a limit.
const SAVER_DIMMING_MS: Millis = 4_000;
const SAVER_STEP_MS: Millis = 1_500;
const SAVER_LONGEST_MS: Millis = 10_000;

/// Where Windows says that it saves power. Windows 10's Battery Saver has its
/// own report, and Windows 11's Energy Saver another, which changes alone when
/// the computer is plugged in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaverSource {
    Battery,
    Energy,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Indicator {
    Volume {
        percent: u8,
        muted: bool,
    },
    Brightness {
        percent: u8,
    },
    CapsLock {
        on: bool,
    },
    NumLock {
        on: bool,
    },
    PluggedIn {
        percent: u8,
    },
    Unplugged {
        percent: u8,
    },
    /// Power changed before Windows supplied a battery percentage.
    PowerSource {
        on_battery: bool,
    },
    LowBattery {
        percent: u8,
    },
    BluetoothConnected {
        name: String,
    },
    BluetoothDisconnected {
        name: String,
    },
    BluetoothBattery {
        name: String,
        percent: u8,
    },
    /// AirPods connected. Each level is a percentage, `None` when not known.
    AirPods {
        name: String,
        left: Option<u8>,
        right: Option<u8>,
        case: Option<u8>,
    },
    /// Worn AirPods that ran low: only the earbuds that did have a level.
    AirPodsLow {
        left: Option<u8>,
        right: Option<u8>,
    },
    AudioOutput {
        name: String,
    },
    Microphone {
        muted: bool,
    },
    MicrophoneInUse {
        app: String,
    },
    Internet {
        online: bool,
        network: Option<String>,
    },
    Wifi {
        name: String,
    },
    Vpn {
        connected: bool,
        name: String,
    },
    AirplaneMode {
        on: bool,
    },
    Usb {
        added: bool,
        name: String,
    },
    Display {
        added: bool,
        count: u32,
    },
    /// `image` is the encoded file, when it could be read in time.
    Screenshot {
        path: String,
        image: Option<Arc<[u8]>>,
    },
    /// A screen clip that went only to the clipboard, without a file.
    ScreenClip,
    /// `what` says the kind of content, never the content itself.
    Copied {
        what: &'static str,
    },
    BatterySaver {
        on: bool,
    },
    KeyboardLanguage {
        code: String,
    },
    Cpu {
        percent: u8,
    },
    Memory {
        percent: u8,
    },
}

impl Indicator {
    /// The name that turns it off in the settings, for those that can be.
    pub fn setting(&self) -> Option<&'static str> {
        match self {
            Indicator::Volume { .. } => Some("volume"),
            Indicator::Brightness { .. } => Some("brightness"),
            Indicator::BluetoothBattery { .. } => Some("bluetooth_battery"),
            Indicator::AirPods { .. } | Indicator::AirPodsLow { .. } => Some("airpods"),
            Indicator::AudioOutput { .. } => Some("audio_output"),
            Indicator::Microphone { .. } => Some("microphone"),
            Indicator::MicrophoneInUse { .. } => Some("microphone_use"),
            Indicator::Internet { .. } => Some("internet"),
            Indicator::Wifi { .. } => Some("wifi"),
            Indicator::Vpn { .. } => Some("vpn"),
            Indicator::AirplaneMode { .. } => Some("airplane"),
            Indicator::Usb { .. } => Some("usb"),
            Indicator::Display { .. } => Some("display"),
            Indicator::Screenshot { .. } | Indicator::ScreenClip => Some("screenshot"),
            Indicator::Copied { .. } => Some("clipboard"),
            Indicator::BatterySaver { .. } => Some("battery_saver"),
            Indicator::KeyboardLanguage { .. } => Some("keyboard_language"),
            Indicator::Cpu { .. } => Some("cpu"),
            Indicator::Memory { .. } => Some("memory"),
            _ => None,
        }
    }

    /// Whether it confirms something small, which an open view can do without.
    pub fn is_brief(&self) -> bool {
        matches!(
            self,
            Indicator::Copied { .. } | Indicator::KeyboardLanguage { .. }
        )
    }

    /// Networks come and go while a laptop wakes up, which is not news.
    pub fn is_about_network(&self) -> bool {
        matches!(
            self,
            Indicator::Internet { .. } | Indicator::Wifi { .. } | Indicator::Vpn { .. }
        )
    }

    pub fn into_activity(self, now: Millis) -> Activity {
        let context = match &self {
            Indicator::Volume { muted, .. } => Some(IndicatorContext {
                subtitle: None,
                chips: vec![
                    if *muted {
                        t("Muted", "Sessiz")
                    } else {
                        t("Sound on", "Ses açık")
                    }
                    .into(),
                ],
            }),
            Indicator::PluggedIn { .. } => Some(IndicatorContext {
                subtitle: Some(t("External power", "Harici güç").into()),
                chips: vec![t("Plugged in", "Güç bağlı").into()],
            }),
            Indicator::Unplugged { .. } => Some(IndicatorContext {
                subtitle: Some(t("Battery power", "Pil gücü").into()),
                chips: vec![t("On battery", "Pilde").into()],
            }),
            Indicator::LowBattery { .. } => Some(IndicatorContext {
                subtitle: Some(t("Low battery level", "Pil seviyesi düşük").into()),
                chips: Vec::new(),
            }),
            Indicator::Cpu { .. } => Some(IndicatorContext {
                subtitle: Some(t("High usage", "Yüksek kullanım").into()),
                chips: vec![t("CPU", "İşlemci").into()],
            }),
            Indicator::Memory { .. } => Some(IndicatorContext {
                subtitle: Some(t("High usage", "Yüksek kullanım").into()),
                chips: vec![t("Memory", "Bellek").into()],
            }),
            _ => None,
        };
        let mut activity = match self {
            Indicator::Screenshot { path, image } => Activity {
                preview: image,
                file: Some(path),
                expires_at: Some(now + SCREENSHOT_MS),
                ..notice(
                    Icon::Camera,
                    t("Screenshot", "Ekran görüntüsü"),
                    t("Click to open", "Açmak için tıkla"),
                    now,
                )
            },
            Indicator::ScreenClip => Activity {
                expires_at: Some(now + SCREENSHOT_MS),
                ..notice(
                    Icon::Camera,
                    t("Screen clip", "Ekran alıntısı"),
                    t("Copied to clipboard", "Panoya kopyalandı"),
                    now,
                )
            },
            Indicator::Copied { what } => {
                brief(Icon::Clipboard, t("Copied", "Kopyalandı"), what, now)
            }
            Indicator::BatterySaver { on } => notice(
                Icon::Battery,
                t("Energy saver", "Enerji tasarrufu"),
                switch_text(on),
                now,
            ),
            Indicator::KeyboardLanguage { code } => {
                brief(Icon::Keyboard, t("Keyboard", "Klavye"), code, now)
            }
            Indicator::BluetoothBattery { name, percent } => notice(
                Icon::Bluetooth,
                t("Connected", "Bağlandı"),
                format!("{name} · {}", i18n::percent(percent)),
                now,
            ),
            Indicator::AirPods {
                name,
                left,
                right,
                case,
            } => notice(
                Icon::Bluetooth,
                &name,
                airpods_levels([
                    (t("Left", "Sol"), left),
                    (t("Right", "Sağ"), right),
                    (t("Case", "Kutu"), case),
                ]),
                now,
            ),
            Indicator::AirPodsLow { left, right } => notice(
                Icon::BatteryLow,
                t("AirPods battery low", "AirPods pili azaldı"),
                airpods_levels([(t("Left", "Sol"), left), (t("Right", "Sağ"), right)]),
                now,
            ),
            Indicator::AudioOutput { name } => {
                notice(Icon::Speaker, t("Audio output", "Ses çıkışı"), name, now)
            }
            Indicator::Microphone { muted: true } => notice(
                Icon::MicrophoneOff,
                t("Microphone", "Mikrofon"),
                t("Muted", "Sessize alındı"),
                now,
            ),
            Indicator::Microphone { muted: false } => notice(
                Icon::Microphone,
                t("Microphone", "Mikrofon"),
                t("Unmuted", "Açıldı"),
                now,
            ),
            Indicator::MicrophoneInUse { app } => notice(
                Icon::Microphone,
                t("Microphone in use", "Mikrofon kullanımda"),
                app,
                now,
            ),
            Indicator::Internet { online: false, .. } => notice(
                Icon::InternetOff,
                t("Internet disconnected", "İnternet kesildi"),
                t("No connection", "Bağlantı yok"),
                now,
            ),
            Indicator::Internet {
                online: true,
                network,
            } => {
                let detail =
                    network.unwrap_or_else(|| t("Connected", "Bağlantı kuruldu").to_owned());
                notice(
                    Icon::Internet,
                    t("Internet connected", "İnternet geldi"),
                    detail,
                    now,
                )
            }
            Indicator::Wifi { name } => notice(Icon::Wifi, "Wi-Fi", name, now),
            Indicator::Vpn {
                connected: true,
                name,
            } => notice(Icon::Vpn, t("VPN connected", "VPN bağlandı"), name, now),
            Indicator::Vpn {
                connected: false,
                name,
            } => notice(Icon::Vpn, t("VPN disconnected", "VPN kesildi"), name, now),
            Indicator::AirplaneMode { on } => notice(
                Icon::Airplane,
                t("Airplane mode", "Uçak modu"),
                switch_text(on),
                now,
            ),
            Indicator::Usb { added: true, name } => {
                notice(Icon::Usb, t("USB connected", "USB takıldı"), name, now)
            }
            Indicator::Usb { added: false, name } => {
                notice(Icon::Usb, t("USB removed", "USB çıkarıldı"), name, now)
            }
            Indicator::Display { added, count } => {
                let title = if added {
                    t("Display connected", "Ekran bağlandı")
                } else {
                    t("Display removed", "Ekran çıkarıldı")
                };
                notice(
                    Icon::Monitor,
                    title,
                    match i18n::current() {
                        Language::English if count == 1 => "1 display".to_owned(),
                        Language::English => format!("{count} displays"),
                        Language::Turkish => format!("{count} ekran"),
                    },
                    now,
                )
            }
            Indicator::Volume { percent, muted } => {
                let icon = if muted { Icon::Muted } else { Icon::Volume };
                let shown = if muted { 0 } else { percent };
                level(icon, t("Volume", "Ses"), shown, now)
            }
            Indicator::Brightness { percent } => {
                level(Icon::Brightness, t("Brightness", "Parlaklık"), percent, now)
            }
            Indicator::CapsLock { on } => notice(Icon::Keyboard, "Caps Lock", switch_text(on), now),
            Indicator::NumLock { on } => notice(Icon::Keyboard, "Num Lock", switch_text(on), now),
            Indicator::PluggedIn { percent } => Activity {
                indicator_percent: Some(percent.min(100)),
                ..notice(
                    Icon::Charging,
                    t("Plugged in", "Güç bağlı"),
                    i18n::percent(percent.min(100)),
                    now,
                )
            },
            Indicator::Unplugged { percent } => Activity {
                indicator_percent: Some(percent.min(100)),
                ..notice(
                    Icon::Battery,
                    t("On battery", "Pille çalışıyor"),
                    i18n::percent(percent.min(100)),
                    now,
                )
            },
            Indicator::PowerSource { on_battery } => {
                if on_battery {
                    notice(Icon::Battery, t("On battery", "Pille çalışıyor"), "", now)
                } else {
                    notice(Icon::Charging, t("Plugged in", "Güç bağlı"), "", now)
                }
            }
            Indicator::LowBattery { percent } => Activity {
                kind: Kind::Critical,
                expires_at: Some(now + 5_000),
                indicator_percent: Some(percent.min(100)),
                ..notice(
                    Icon::BatteryLow,
                    t("Low battery", "Pil azaldı"),
                    format!("{} {}", i18n::percent(percent.min(100)), t("left", "kaldı")),
                    now,
                )
            },
            Indicator::BluetoothConnected { name } => {
                notice(Icon::Bluetooth, t("Connected", "Bağlandı"), name, now)
            }
            Indicator::BluetoothDisconnected { name } => notice(
                Icon::Bluetooth,
                t("Disconnected", "Bağlantı kesildi"),
                name,
                now,
            ),
            Indicator::Cpu { percent } => {
                let percent = percent.min(100);
                Activity {
                    indicator_percent: Some(percent),
                    ..notice(Icon::Cpu, t("CPU", "İşlemci"), i18n::percent(percent), now)
                }
            }
            Indicator::Memory { percent } => {
                let percent = percent.min(100);
                Activity {
                    indicator_percent: Some(percent),
                    ..notice(
                        Icon::Memory,
                        t("Memory", "Bellek"),
                        i18n::percent(percent),
                        now,
                    )
                }
            }
        };
        activity.indicator_context = context;
        activity
    }
}

fn switch_text(on: bool) -> &'static str {
    if on {
        t("On", "Açık")
    } else {
        t("Off", "Kapalı")
    }
}

/// The levels that are known, like `Sol %80 · Sağ %90`. Empty when none is.
fn airpods_levels<const N: usize>(levels: [(&str, Option<u8>); N]) -> String {
    let known: Vec<String> = levels
        .into_iter()
        .filter_map(|(part, percent)| {
            percent.map(|percent| format!("{part} {}", i18n::percent(percent.min(100))))
        })
        .collect();
    known.join(" · ")
}

fn level(icon: Icon, title: &str, percent: u8, now: Millis) -> Activity {
    let percent = percent.min(100);
    Activity {
        level: Some(percent),
        expires_at: Some(now + LEVEL_MS),
        ..notice(icon, title, i18n::percent(percent), now)
    }
}

fn brief(icon: Icon, leading: &str, trailing: impl Into<String>, now: Millis) -> Activity {
    Activity {
        leading: leading.to_owned(),
        trailing: trailing.into(),
        brief: true,
        expires_at: Some(now + BRIEF_MS),
        icon: Some(icon),
        ..Activity::new(Kind::Alert)
    }
}

fn notice(icon: Icon, title: &str, detail: impl Into<String>, now: Millis) -> Activity {
    Activity {
        title: title.to_owned(),
        detail: detail.into(),
        expires_at: Some(now + NOTICE_MS),
        icon: Some(icon),
        ..Activity::new(Kind::Alert)
    }
}

/// Windows reports the current state as soon as an event source is registered,
/// and repeats values. Only real changes should reach the screen.
#[derive(Debug, Default)]
pub struct SystemTracker {
    on_battery: Option<bool>,
    battery: Option<u8>,
    brightness: Option<u8>,
    volume: Option<(u8, bool)>,
    microphone: Option<bool>,
    audio_output: Option<String>,
    monitors: Option<u32>,
    /// What each source last said, in the order of [`SaverSource`].
    savers: [Option<bool>; 2],
    /// Which sources ask for more than standard savings.
    strict_savers: [bool; 2],
    language: Option<String>,
    /// Until when a brightness change is Energy Saver's doing.
    brightness_quiet_until: Millis,
    /// When Energy Saver last turned on or off.
    saver_changed_at: Millis,
}

impl SystemTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn battery_saver_changed(&mut self, on: bool, now: Millis) -> Option<Indicator> {
        self.saver_changed(SaverSource::Battery, on, on, now)
    }

    /// Saving counts as on while either source says so. The first report of
    /// each is where it stands, not a change, and one change told by both
    /// sources is told once.
    pub fn saver_changed(
        &mut self,
        source: SaverSource,
        on: bool,
        strict: bool,
        now: Millis,
    ) -> Option<Indicator> {
        self.strict_savers[source as usize] = on && strict;
        let before = self.saver_on();
        let first = self.savers[source as usize].replace(on).is_none();
        let after = self.saver_on();
        if first || before == after {
            return None;
        }
        let on = after;
        self.saver_changed_at = now;
        self.brightness_quiet_until = now + SAVER_DIMMING_MS;
        Some(Indicator::BatterySaver { on })
    }

    pub fn saver_on(&self) -> bool {
        self.savers.contains(&Some(true))
    }

    pub fn strict_saver_on(&self) -> bool {
        self.strict_savers.contains(&true)
    }

    pub fn keyboard_language_changed(&mut self, code: String) -> Option<Indicator> {
        let previous = self.language.replace(code.clone())?;
        (previous != code).then_some(Indicator::KeyboardLanguage { code })
    }

    /// The microphone reports every level change too, which is not what counts.
    pub fn microphone_changed(&mut self, muted: bool) -> Option<Indicator> {
        let previous = self.microphone.replace(muted)?;
        (previous != muted).then_some(Indicator::Microphone { muted })
    }

    pub fn audio_output_changed(&mut self, name: String) -> Option<Indicator> {
        let previous = self.audio_output.replace(name.clone())?;
        (previous != name).then_some(Indicator::AudioOutput { name })
    }

    pub fn audio_output(&self) -> Option<&str> {
        self.audio_output.as_deref().filter(|name| !name.is_empty())
    }

    pub fn clear_audio_output(&mut self) {
        self.audio_output = None;
    }

    /// A new resolution reports the same way, with the same number of screens.
    pub fn monitors_changed(&mut self, count: u32) -> Option<Indicator> {
        let previous = self.monitors.replace(count)?;
        (previous != count).then_some(Indicator::Display {
            added: count > previous,
            count,
        })
    }

    pub fn power_source_changed(&mut self, on_battery: bool) -> Option<Indicator> {
        let previous = self.on_battery.replace(on_battery)?;
        if previous == on_battery {
            return None;
        }
        let Some(percent) = self.battery else {
            return Some(Indicator::PowerSource { on_battery });
        };
        Some(if on_battery {
            Indicator::Unplugged { percent }
        } else {
            Indicator::PluggedIn { percent }
        })
    }

    pub fn battery_changed(&mut self, percent: u8) -> Option<Indicator> {
        let previous = self.battery.replace(percent)?;
        if self.on_battery != Some(true) {
            return None;
        }
        BATTERY_WARNINGS
            .into_iter()
            .any(|limit| previous > limit && percent <= limit)
            .then_some(Indicator::LowBattery { percent })
    }

    pub fn brightness_changed(&mut self, percent: u8, now: Millis) -> Option<Indicator> {
        let previous = self.brightness.replace(percent)?;
        if previous == percent {
            return None;
        }
        if now < self.brightness_quiet_until {
            let longest = self.saver_changed_at + SAVER_LONGEST_MS;
            self.brightness_quiet_until = (now + SAVER_STEP_MS)
                .max(self.brightness_quiet_until)
                .min(longest);
            return None;
        }
        Some(Indicator::Brightness { percent })
    }

    /// Unlike the others, this source reports nothing at startup, so the very
    /// first event is already a change.
    pub fn volume_changed(&mut self, percent: u8, muted: bool) -> Option<Indicator> {
        let previous = self.volume.replace((percent, muted));
        (previous != Some((percent, muted))).then_some(Indicator::Volume { percent, muted })
    }
}

/// What the network looks like at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetworkState {
    pub online: bool,
    /// The name of the Wi-Fi network in use.
    pub wifi: Option<String>,
    /// The name of the VPN connection in use.
    pub vpn: Option<String>,
}

/// Turns network states into what is worth saying. Losing and regaining the
/// connection also changes the Wi-Fi name, which would say the same thing twice.
#[derive(Debug, Default)]
pub struct NetworkTracker {
    known: Option<NetworkState>,
}

impl NetworkTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, state: NetworkState) -> Vec<Indicator> {
        let Some(known) = self.known.replace(state.clone()) else {
            return Vec::new();
        };
        let mut shown = Vec::new();
        match (known.online, state.online, state.wifi) {
            (true, false, _) => shown.push(Indicator::Internet {
                online: false,
                network: None,
            }),
            (false, true, network) => shown.push(Indicator::Internet {
                online: true,
                network,
            }),
            (true, true, Some(name)) if known.wifi.as_ref() != Some(&name) => {
                shown.push(Indicator::Wifi { name });
            }
            _ => {}
        }
        match (known.vpn, state.vpn) {
            (before, Some(name)) if before.as_ref() != Some(&name) => {
                shown.push(Indicator::Vpn {
                    connected: true,
                    name,
                });
            }
            (Some(name), None) => shown.push(Indicator::Vpn {
                connected: false,
                name,
            }),
            _ => {}
        }
        shown
    }
}

/// Whether a network adapter that is up is a VPN. Windows has no such flag, so
/// this goes by the kind of adapter and the words in its name, while leaving out
/// the tunnels it runs for itself. `kind` is the interface type from Windows.
pub fn is_vpn_adapter(kind: u32, name: &str) -> bool {
    const PPP: u32 = 23;
    const VIRTUAL: u32 = 53;
    const TUNNEL: u32 = 131;
    const SYSTEM_WORDS: [&str; 7] = [
        "teredo",
        "6to4",
        "isatap",
        "ip-https",
        "loopback",
        "bluetooth",
        "miniport",
    ];
    const VPN_WORDS: [&str; 8] = [
        "vpn",
        "tap-",
        "wireguard",
        "tailscale",
        "wintun",
        "zerotier",
        "nord",
        "warp",
    ];
    let name = name.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| name.contains(word));
    !says(&SYSTEM_WORDS) && (matches!(kind, PPP | VIRTUAL | TUNNEL) || says(&VPN_WORDS))
}

/// The two letters of a language from a locale name: `tr-TR` reads as `TR`.
pub fn language_code(locale: &str) -> Option<String> {
    let code = locale.split('-').next()?.to_uppercase();
    (!code.is_empty()).then_some(code)
}

/// Whether a file name is one of the images Windows saves screenshots as.
pub fn is_image_file(name: &str) -> bool {
    let name = name.to_lowercase();
    [".png", ".jpg", ".jpeg"]
        .iter()
        .any(|extension| name.ends_with(extension))
}

/// The drive letters in the mask Windows reports a new or removed volume with.
pub fn drive_letters(mask: u32) -> Vec<char> {
    (0..26)
        .filter(|bit| mask >> bit & 1 != 0)
        .map(|bit| char::from(b'A' + bit as u8))
        .collect()
}

/// The address in a Bluetooth device id, as it appears in the system's own
/// device names. The id ends in `-aa:bb:cc:dd:ee:ff`.
pub fn bluetooth_address(id: &str) -> Option<String> {
    let address = id.rsplit('-').next()?.replace(':', "").to_uppercase();
    (address.len() == 12 && address.chars().all(|digit| digit.is_ascii_hexdigit()))
        .then_some(address)
}

/// The readable name of an app from its entry in Windows' privacy records:
/// a path with `#` for `\`, or a package name such as `5319275A.WhatsApp_cv1g`.
pub fn capability_app_name(key: &str) -> String {
    let file = key.rsplit('#').next().unwrap_or(key);
    let name = if key.contains('#') {
        file.rsplit_once('.').map_or(file, |(stem, _)| stem)
    } else {
        let package = file.split('_').next().unwrap_or(file);
        package.rsplit('.').next().unwrap_or(package)
    };
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// Thresholds for CPU and RAM high-usage alerts (hysteresis prevents spam).
pub const LOAD_WARN_PERCENT: u8 = 90;
pub const LOAD_REARM_PERCENT: u8 = 80;

/// Computes CPU utilization (0..=100) from consecutive `GetSystemTimes` ticks.
/// On Windows, `kernel` includes `idle`.
pub fn cpu_percent(
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    idle: u64,
    kernel: u64,
    user: u64,
) -> Option<u8> {
    let d_idle = idle.saturating_sub(prev_idle) as u128;
    let d_kernel = kernel.saturating_sub(prev_kernel) as u128;
    let d_user = user.saturating_sub(prev_user) as u128;
    let total = d_kernel.saturating_add(d_user);
    if total == 0 {
        return None;
    }
    let busy = total.saturating_sub(d_idle);
    Some((((busy * 100) + (total / 2)) / total).min(100) as u8)
}

/// Computes RAM utilization (0..=100) from total and available physical bytes.
pub fn memory_percent(total_bytes: u64, avail_bytes: u64) -> Option<u8> {
    if total_bytes == 0 {
        return None;
    }
    let total = total_bytes as u128;
    let used = total_bytes.saturating_sub(avail_bytes) as u128;
    Some((((used * 100) + (total / 2)) / total).min(100) as u8)
}

/// Emits a one-shot alert when CPU or RAM crosses `LOAD_WARN_PERCENT`, and
/// re-arms once usage drops below `LOAD_REARM_PERCENT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadTracker {
    cpu_armed: bool,
    memory_armed: bool,
}

impl Default for LoadTracker {
    fn default() -> Self {
        Self {
            cpu_armed: true,
            memory_armed: true,
        }
    }
}

impl LoadTracker {
    pub fn update(&mut self, cpu: Option<u8>, memory: Option<u8>) -> Vec<Indicator> {
        let mut out = Vec::new();
        if let Some(percent) = cpu {
            let percent = percent.min(100);
            if percent >= LOAD_WARN_PERCENT && self.cpu_armed {
                self.cpu_armed = false;
                out.push(Indicator::Cpu { percent });
            } else if percent < LOAD_REARM_PERCENT {
                self.cpu_armed = true;
            }
        }
        if let Some(percent) = memory {
            let percent = percent.min(100);
            if percent >= LOAD_WARN_PERCENT && self.memory_armed {
                self.memory_armed = false;
                out.push(Indicator::Memory { percent });
            } else if percent < LOAD_REARM_PERCENT {
                self.memory_armed = true;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_context_clears_when_the_device_is_no_longer_known() {
        let mut tracker = SystemTracker::new();
        assert_eq!(tracker.audio_output(), None);
        tracker.audio_output_changed("Speakers".into());
        assert_eq!(tracker.audio_output(), Some("Speakers"));
        tracker.clear_audio_output();
        assert_eq!(tracker.audio_output(), None);
        assert_eq!(tracker.audio_output_changed("New device".into()), None);
    }

    #[test]
    fn volume_context_describes_the_reported_mute_state() {
        for muted in [true, false] {
            let activity = Indicator::Volume { percent: 40, muted }.into_activity(0);
            let context = activity.indicator_context.unwrap();
            assert_eq!(context.subtitle, None);
            assert_eq!(context.chips, [if muted { "Sessiz" } else { "Ses açık" }]);
        }
    }

    #[test]
    fn a_power_change_without_a_battery_reading_does_not_invent_a_percentage() {
        let mut tracker = SystemTracker::new();
        assert_eq!(tracker.power_source_changed(false), None);
        let event = tracker.power_source_changed(true).unwrap();
        assert_eq!(event, Indicator::PowerSource { on_battery: true });
        let activity = event.into_activity(0);
        assert!(activity.detail.is_empty());
        assert_eq!(activity.level, None);
    }

    #[test]
    fn battery_percentages_are_clamped_without_changing_alert_priority() {
        for value in [0, 1, 25, 50, 75, 99, 100, 255] {
            let activity = Indicator::LowBattery { percent: value }.into_activity(0);
            assert_eq!(activity.indicator_percent, Some(value.min(100)));
            assert_eq!(activity.level, None);
            assert_eq!(activity.kind, Kind::Critical);
        }
    }

    fn network(online: bool, wifi: Option<&str>) -> NetworkState {
        NetworkState {
            online,
            wifi: wifi.map(str::to_owned),
            vpn: None,
        }
    }

    #[test]
    fn the_first_network_state_is_silent() {
        assert_eq!(
            NetworkTracker::new().update(network(false, None)),
            Vec::new()
        );
    }

    #[test]
    fn losing_and_regaining_the_connection_says_so_once() {
        let mut tracker = NetworkTracker::new();
        tracker.update(network(true, Some("Ev")));
        assert_eq!(
            tracker.update(network(false, None)),
            vec![Indicator::Internet {
                online: false,
                network: None
            }]
        );
        assert_eq!(
            tracker.update(network(true, Some("Ev"))),
            vec![Indicator::Internet {
                online: true,
                network: Some("Ev".into())
            }]
        );
    }

    #[test]
    fn moving_to_another_wifi_names_it() {
        let mut tracker = NetworkTracker::new();
        tracker.update(network(true, Some("Ev")));
        assert_eq!(
            tracker.update(network(true, Some("Okul"))),
            vec![Indicator::Wifi {
                name: "Okul".into()
            }]
        );
        assert_eq!(tracker.update(network(true, Some("Okul"))), Vec::new());
    }

    #[test]
    fn moving_to_a_cable_says_nothing() {
        let mut tracker = NetworkTracker::new();
        tracker.update(network(true, Some("Ev")));
        assert_eq!(tracker.update(network(true, None)), Vec::new());
    }

    #[test]
    fn a_vpn_is_reported_coming_and_going() {
        let mut tracker = NetworkTracker::new();
        tracker.update(network(true, None));
        let on = NetworkState {
            vpn: Some("WireGuard".into()),
            ..network(true, None)
        };
        assert_eq!(
            tracker.update(on),
            vec![Indicator::Vpn {
                connected: true,
                name: "WireGuard".into()
            }]
        );
        assert_eq!(
            tracker.update(network(true, None)),
            vec![Indicator::Vpn {
                connected: false,
                name: "WireGuard".into()
            }]
        );
    }

    #[test]
    fn a_screenshot_carries_its_image_on_a_normal_alert() {
        let image = Arc::<[u8]>::from(&b"png"[..]);
        let shot = Indicator::Screenshot {
            path: "a.png".into(),
            image: Some(image.clone()),
        };
        let activity = shot.into_activity(1_000);
        assert_eq!(activity.preview, Some(image));
        assert_eq!(activity.file.as_deref(), Some("a.png"));
        assert_eq!(activity.expires_at, Some(1_000 + SCREENSHOT_MS));
        assert!(!activity.brief);
    }

    #[test]
    fn a_screen_clip_is_a_screenshot_notice_without_a_file() {
        let activity = Indicator::ScreenClip.into_activity(1_000);
        assert_eq!(
            (activity.title.as_str(), activity.detail.as_str()),
            ("Ekran alıntısı", "Panoya kopyalandı")
        );
        assert_eq!(activity.file, None);
        assert!(!activity.brief);
        assert_eq!(Indicator::ScreenClip.setting(), Some("screenshot"));
    }

    #[test]
    fn a_copy_is_only_a_brief_confirmation() {
        let activity = Indicator::Copied { what: "Metin" }.into_activity(1_000);
        assert!(activity.brief);
        assert_eq!(activity.leading, "Kopyalandı");
        assert_eq!(activity.trailing, "Metin");
        assert_eq!(activity.expires_at, Some(1_000 + BRIEF_MS));
    }

    #[test]
    fn the_battery_saver_is_silent_at_first_then_reports_changes() {
        let mut tracker = SystemTracker::new();
        assert_eq!(tracker.battery_saver_changed(false, 0), None);
        assert_eq!(tracker.battery_saver_changed(false, 0), None);
        assert_eq!(
            tracker.battery_saver_changed(true, 0),
            Some(Indicator::BatterySaver { on: true })
        );
    }

    #[test]
    fn battery_saver_dimming_the_screen_does_not_cover_its_notice() {
        let mut tracker = SystemTracker::new();
        tracker.brightness_changed(80, 0);
        tracker.battery_saver_changed(false, 0);
        assert!(tracker.battery_saver_changed(true, 10_000).is_some());
        assert_eq!(tracker.brightness_changed(60, 10_200), None);
        assert_eq!(tracker.brightness_changed(50, 13_900), None);
        // Your own change, once the dimming is over, shows again.
        assert_eq!(
            tracker.brightness_changed(70, 15_500),
            Some(Indicator::Brightness { percent: 70 })
        );
    }

    #[test]
    fn energy_saver_alone_is_heard_and_quiets_its_dimming() {
        // As measured: plugged in, only Energy Saver changes, and the screen
        // dims 9 ms later.
        let mut tracker = SystemTracker::new();
        tracker.brightness_changed(90, 0);
        assert_eq!(
            tracker.saver_changed(SaverSource::Energy, false, false, 0),
            None
        );
        assert_eq!(
            tracker.saver_changed(SaverSource::Battery, false, false, 0),
            None
        );
        assert_eq!(
            tracker.saver_changed(SaverSource::Energy, true, true, 39_933),
            Some(Indicator::BatterySaver { on: true })
        );
        assert_eq!(tracker.brightness_changed(63, 39_942), None);
        assert_eq!(
            tracker.saver_changed(SaverSource::Energy, false, false, 57_793),
            Some(Indicator::BatterySaver { on: false })
        );
        assert_eq!(tracker.brightness_changed(90, 57_808), None);
    }

    #[test]
    fn standard_savings_tell_but_do_not_restrain() {
        let mut tracker = SystemTracker::new();
        assert_eq!(
            tracker.saver_changed(SaverSource::Energy, false, false, 0),
            None
        );
        assert_eq!(tracker.battery_saver_changed(false, 0), None);
        assert_eq!(
            tracker.saver_changed(SaverSource::Energy, true, false, 1_000),
            Some(Indicator::BatterySaver { on: true })
        );
        assert!(!tracker.strict_saver_on());
        assert_eq!(
            tracker.saver_changed(SaverSource::Energy, true, true, 2_000),
            None
        );
        assert!(tracker.strict_saver_on());
        assert_eq!(
            tracker.saver_changed(SaverSource::Energy, true, false, 3_000),
            None
        );
        assert!(!tracker.strict_saver_on());

        assert_eq!(tracker.battery_saver_changed(true, 4_000), None);
        assert!(tracker.strict_saver_on());
        assert_eq!(
            tracker.saver_changed(SaverSource::Energy, false, false, 5_000),
            None
        );
        assert!(tracker.strict_saver_on());
        assert_eq!(
            tracker.saver_changed(SaverSource::Energy, true, true, 6_000),
            None
        );
        assert_eq!(tracker.battery_saver_changed(false, 7_000), None);
        assert!(tracker.strict_saver_on());
        assert_eq!(
            tracker.saver_changed(SaverSource::Energy, false, false, 8_000),
            Some(Indicator::BatterySaver { on: false })
        );
        assert!(!tracker.strict_saver_on());
        assert_eq!(
            tracker.battery_saver_changed(true, 9_000),
            Some(Indicator::BatterySaver { on: true })
        );
        assert!(tracker.strict_saver_on());
    }

    #[test]
    fn one_change_told_by_both_sources_is_told_once() {
        let mut tracker = SystemTracker::new();
        tracker.saver_changed(SaverSource::Battery, false, false, 0);
        tracker.saver_changed(SaverSource::Energy, false, false, 0);
        assert!(
            tracker
                .saver_changed(SaverSource::Energy, true, true, 1_000)
                .is_some()
        );
        assert_eq!(
            tracker.saver_changed(SaverSource::Battery, true, true, 1_010),
            None
        );
        assert!(tracker.saver_on());
    }

    #[test]
    fn sources_that_disagree_at_first_say_nothing() {
        // Energy Saver already on while plugged in, which Battery Saver does not reflect.
        let mut tracker = SystemTracker::new();
        assert_eq!(
            tracker.saver_changed(SaverSource::Battery, false, false, 0),
            None
        );
        assert_eq!(
            tracker.saver_changed(SaverSource::Energy, true, true, 0),
            None
        );
        assert!(tracker.saver_on());
    }

    #[test]
    fn dimming_in_several_steps_stays_quiet_to_the_last() {
        let mut tracker = SystemTracker::new();
        tracker.brightness_changed(80, 0);
        tracker.battery_saver_changed(false, 0);
        tracker.battery_saver_changed(true, 10_000);
        for (step, at) in [(75, 11_000), (70, 13_500), (65, 14_900), (60, 16_300)] {
            assert_eq!(tracker.brightness_changed(step, at), None, "{at}");
        }
        // The quiet never lasts past its limit.
        assert_eq!(tracker.brightness_changed(55, 17_700), None);
        assert_eq!(
            tracker.brightness_changed(50, 20_000),
            Some(Indicator::Brightness { percent: 50 })
        );
    }

    #[test]
    fn turning_energy_saver_off_brightens_quietly_too() {
        let mut tracker = SystemTracker::new();
        tracker.brightness_changed(56, 0);
        tracker.battery_saver_changed(true, 0);
        assert!(tracker.battery_saver_changed(false, 5_000).is_some());
        assert_eq!(tracker.brightness_changed(80, 7_500), None);
    }

    #[test]
    fn only_a_new_language_counts_for_the_keyboard() {
        let mut tracker = SystemTracker::new();
        assert_eq!(tracker.keyboard_language_changed("TR".into()), None);
        assert_eq!(tracker.keyboard_language_changed("TR".into()), None);
        assert_eq!(
            tracker.keyboard_language_changed("EN".into()),
            Some(Indicator::KeyboardLanguage { code: "EN".into() })
        );
    }

    #[test]
    fn a_language_is_read_from_its_locale() {
        assert_eq!(language_code("tr-TR").as_deref(), Some("TR"));
        assert_eq!(language_code("en-US").as_deref(), Some("EN"));
        assert_eq!(language_code(""), None);
    }

    #[test]
    fn only_images_count_as_screenshots() {
        assert!(is_image_file("Ekran görüntüsü 2026-11-01.PNG"));
        assert!(is_image_file("foto.jpeg"));
        assert!(!is_image_file("desktop.ini"));
        assert!(!is_image_file("video.mp4"));
    }

    #[test]
    fn vpn_adapters_are_told_from_the_ones_windows_runs_itself() {
        assert!(is_vpn_adapter(23, "Okul VPN"));
        assert!(is_vpn_adapter(53, "WireGuard Tunnel"));
        assert!(is_vpn_adapter(6, "TAP-Windows Adapter V9"));
        assert!(is_vpn_adapter(131, "Tailscale Tunnel"));
        assert!(!is_vpn_adapter(6, "Hyper-V Virtual Ethernet Adapter"));
        assert!(!is_vpn_adapter(71, "Intel(R) Wi-Fi 6 AX201 160MHz"));
        assert!(!is_vpn_adapter(6, "WAN Miniport (IP)"));
        assert!(!is_vpn_adapter(131, "Teredo Tunneling Pseudo-Interface"));
        assert!(!is_vpn_adapter(
            131,
            "Microsoft IP-HTTPS Platform Interface"
        ));
    }

    #[test]
    fn a_drive_mask_gives_its_letters() {
        assert_eq!(drive_letters(0b101_0000), vec!['E', 'G']);
        assert_eq!(drive_letters(0), Vec::<char>::new());
    }

    #[test]
    fn a_bluetooth_address_is_read_from_the_device_id() {
        let id = "Bluetooth#Bluetooth12:34:56:78:9a:bc-aa:bb:cc:dd:ee:ff";
        assert_eq!(bluetooth_address(id).as_deref(), Some("AABBCCDDEEFF"));
        assert_eq!(bluetooth_address("baska bir sey"), None);
    }

    #[test]
    fn app_names_are_read_from_paths_and_packages() {
        assert_eq!(
            capability_app_name("C:#Program Files#Discord#Discord.exe"),
            "Discord"
        );
        assert_eq!(capability_app_name("C:#Users#someone#zoom.exe"), "Zoom");
        assert_eq!(
            capability_app_name("5319275A.WhatsApp_cv1g1gvanyjgm"),
            "WhatsApp"
        );
        assert_eq!(
            capability_app_name("Microsoft.WindowsCamera_8wekyb3d8bbwe"),
            "WindowsCamera"
        );
        assert_eq!(capability_app_name(""), "");
    }

    #[test]
    fn only_a_change_of_mute_counts_for_the_microphone() {
        let mut tracker = SystemTracker::new();
        assert_eq!(tracker.microphone_changed(false), None);
        assert_eq!(tracker.microphone_changed(false), None);
        assert_eq!(
            tracker.microphone_changed(true),
            Some(Indicator::Microphone { muted: true })
        );
    }

    #[test]
    fn a_new_output_device_is_named_once() {
        let mut tracker = SystemTracker::new();
        assert_eq!(tracker.audio_output_changed("Hoparlör".into()), None);
        assert_eq!(tracker.audio_output_changed("Hoparlör".into()), None);
        assert_eq!(
            tracker.audio_output_changed("Kulaklık".into()),
            Some(Indicator::AudioOutput {
                name: "Kulaklık".into()
            })
        );
    }

    #[test]
    fn only_a_change_in_the_number_of_screens_counts() {
        let mut tracker = SystemTracker::new();
        assert_eq!(tracker.monitors_changed(1), None);
        assert_eq!(tracker.monitors_changed(1), None);
        assert_eq!(
            tracker.monitors_changed(2),
            Some(Indicator::Display {
                added: true,
                count: 2
            })
        );
        assert_eq!(
            tracker.monitors_changed(1),
            Some(Indicator::Display {
                added: false,
                count: 1
            })
        );
    }

    #[test]
    fn notices_that_can_be_turned_off_have_a_name() {
        assert_eq!(
            Indicator::Volume {
                percent: 40,
                muted: false
            }
            .setting(),
            Some("volume")
        );
        assert_eq!(
            Indicator::Brightness { percent: 70 }.setting(),
            Some("brightness")
        );
        assert_eq!(
            Indicator::AirplaneMode { on: true }.setting(),
            Some("airplane")
        );
        assert_eq!(Indicator::CapsLock { on: true }.setting(), None);
        let connected = Indicator::AirPods {
            name: "AirPods".into(),
            left: None,
            right: None,
            case: None,
        };
        assert_eq!(connected.setting(), Some("airpods"));
        let low = Indicator::AirPodsLow {
            left: Some(20),
            right: None,
        };
        assert_eq!(low.setting(), Some("airpods"));
    }

    #[test]
    fn connected_airpods_say_every_level_they_know() {
        let full = Indicator::AirPods {
            name: "Umut'un AirPods".into(),
            left: Some(80),
            right: Some(90),
            case: Some(50),
        };
        let activity = full.into_activity(0);
        assert_eq!(activity.title, "Umut'un AirPods");
        assert_eq!(activity.detail, "Sol %80 · Sağ %90 · Kutu %50");
        assert_eq!(activity.icon, Some(Icon::Bluetooth));

        let partial = Indicator::AirPods {
            name: "AirPods".into(),
            left: None,
            right: Some(70),
            case: None,
        };
        assert_eq!(partial.into_activity(0).detail, "Sağ %70");

        let case_missing = Indicator::AirPods {
            name: "AirPods".into(),
            left: Some(100),
            right: Some(100),
            case: None,
        };
        assert_eq!(case_missing.into_activity(0).detail, "Sol %100 · Sağ %100");
    }

    #[test]
    fn connected_airpods_without_levels_still_show_their_name() {
        let activity = Indicator::AirPods {
            name: "AirPods".into(),
            left: None,
            right: None,
            case: None,
        }
        .into_activity(0);
        assert_eq!(activity.title, "AirPods");
        assert_eq!(activity.detail, "");
        assert_eq!(activity.expires_at, Some(NOTICE_MS));
    }

    #[test]
    fn low_airpods_name_the_earbuds_that_ran_low() {
        let one = Indicator::AirPodsLow {
            left: Some(20),
            right: None,
        }
        .into_activity(0);
        assert_eq!(one.title, "AirPods pili azaldı");
        assert_eq!(one.detail, "Sol %20");
        assert_eq!(one.icon, Some(Icon::BatteryLow));

        let both = Indicator::AirPodsLow {
            left: Some(10),
            right: Some(10),
        }
        .into_activity(0);
        assert_eq!(both.detail, "Sol %10 · Sağ %10");
    }

    #[test]
    fn the_first_report_of_each_source_is_silent() {
        let mut tracker = SystemTracker::new();
        assert_eq!(tracker.power_source_changed(true), None);
        assert_eq!(tracker.battery_changed(50), None);
        assert_eq!(tracker.brightness_changed(70, 0), None);
    }

    #[test]
    fn repeated_values_are_ignored() {
        let mut tracker = SystemTracker::new();
        tracker.brightness_changed(70, 0);
        assert_eq!(tracker.brightness_changed(70, 0), None);
        tracker.volume_changed(40, false);
        assert_eq!(tracker.volume_changed(40, false), None);
    }

    #[test]
    fn plugging_and_unplugging_report_the_battery_level() {
        let mut tracker = SystemTracker::new();
        tracker.power_source_changed(false);
        tracker.battery_changed(64);
        assert_eq!(
            tracker.power_source_changed(true),
            Some(Indicator::Unplugged { percent: 64 })
        );
        assert_eq!(
            tracker.power_source_changed(false),
            Some(Indicator::PluggedIn { percent: 64 })
        );
    }

    #[test]
    fn low_battery_warns_once_at_each_limit_on_the_way_down() {
        let mut tracker = SystemTracker::new();
        tracker.power_source_changed(true);
        tracker.battery_changed(22);
        assert_eq!(tracker.battery_changed(21), None);
        assert_eq!(
            tracker.battery_changed(20),
            Some(Indicator::LowBattery { percent: 20 })
        );
        assert_eq!(tracker.battery_changed(19), None);
        assert_eq!(tracker.battery_changed(11), None);
        assert_eq!(
            tracker.battery_changed(10),
            Some(Indicator::LowBattery { percent: 10 })
        );
        assert_eq!(tracker.battery_changed(9), None);
    }

    #[test]
    fn a_large_drop_past_a_limit_still_warns_once() {
        let mut tracker = SystemTracker::new();
        tracker.power_source_changed(true);
        tracker.battery_changed(30);
        assert_eq!(
            tracker.battery_changed(15),
            Some(Indicator::LowBattery { percent: 15 })
        );
    }

    #[test]
    fn low_battery_stays_quiet_while_charging() {
        let mut tracker = SystemTracker::new();
        tracker.power_source_changed(false);
        tracker.battery_changed(21);
        assert_eq!(tracker.battery_changed(20), None);
    }

    #[test]
    fn rising_past_a_limit_does_not_warn() {
        let mut tracker = SystemTracker::new();
        tracker.power_source_changed(true);
        tracker.battery_changed(19);
        assert_eq!(tracker.battery_changed(21), None);
    }

    #[test]
    fn the_first_volume_change_is_shown() {
        let mut tracker = SystemTracker::new();
        let shown = tracker.volume_changed(40, false);
        assert_eq!(
            shown,
            Some(Indicator::Volume {
                percent: 40,
                muted: false
            })
        );
    }

    #[test]
    fn muting_counts_as_a_change_even_at_the_same_volume() {
        let mut tracker = SystemTracker::new();
        tracker.volume_changed(40, false);
        let shown = tracker.volume_changed(40, true);
        assert_eq!(
            shown,
            Some(Indicator::Volume {
                percent: 40,
                muted: true
            })
        );
    }

    #[test]
    fn muted_volume_shows_as_empty() {
        let activity = Indicator::Volume {
            percent: 40,
            muted: true,
        }
        .into_activity(0);
        assert_eq!(activity.level, Some(0));
        assert_eq!(activity.icon, Some(Icon::Muted));
    }

    #[test]
    fn levels_leave_sooner_than_notices() {
        let start = 10_000;
        let level = Indicator::Brightness { percent: 50 }.into_activity(start);
        let notice = Indicator::CapsLock { on: true }.into_activity(start);
        assert_eq!(level.expires_at, Some(start + LEVEL_MS));
        assert_eq!(notice.expires_at, Some(start + NOTICE_MS));
    }

    #[test]
    fn low_battery_lasts_five_seconds_from_the_event() {
        let activity = Indicator::LowBattery { percent: 20 }.into_activity(1_000);
        assert_eq!(activity.expires_at, Some(6_000));
    }

    #[test]
    fn indicators_interrupt_as_alerts() {
        assert_eq!(
            Indicator::NumLock { on: false }.into_activity(0).kind,
            Kind::Alert
        );
    }

    #[test]
    fn cpu_and_memory_percent_handle_boundaries_safely() {
        assert_eq!(cpu_percent(100, 200, 100, 100, 200, 100), None);
        assert_eq!(cpu_percent(0, 0, 0, 100, 100, 0), Some(0));
        assert_eq!(cpu_percent(0, 0, 0, 0, 50, 50), Some(100));
        assert_eq!(cpu_percent(10, 50, 50, 35, 100, 100), Some(75));

        assert_eq!(memory_percent(0, 0), None);
        assert_eq!(memory_percent(1000, 1000), Some(0));
        assert_eq!(memory_percent(1000, 0), Some(100));
        assert_eq!(memory_percent(1000, 95), Some(91));
    }

    #[test]
    fn load_tracker_warns_at_threshold_and_rearms_below_hysteresis() {
        let mut tracker = LoadTracker::default();
        assert!(tracker.update(Some(89), Some(89)).is_empty());
        assert_eq!(
            tracker.update(Some(90), Some(91)),
            vec![
                Indicator::Cpu { percent: 90 },
                Indicator::Memory { percent: 91 },
            ]
        );
        // Staying high or dipping to 80% does not re-fire.
        assert!(tracker.update(Some(95), Some(80)).is_empty());
        // Dropping below 80% re-arms independently.
        assert!(tracker.update(Some(79), Some(85)).is_empty());
        assert_eq!(
            tracker.update(Some(92), Some(93)),
            vec![Indicator::Cpu { percent: 92 }]
        );
    }

    #[test]
    fn cpu_and_memory_indicators_have_settings_and_percentages() {
        let cpu = Indicator::Cpu { percent: 94 };
        assert_eq!(cpu.setting(), Some("cpu"));
        let cpu_act = cpu.into_activity(1_000);
        assert_eq!(cpu_act.title, "İşlemci");
        assert_eq!(cpu_act.detail, "%94");
        assert_eq!(cpu_act.indicator_percent, Some(94));
        assert_eq!(cpu_act.icon, Some(Icon::Cpu));

        let mem = Indicator::Memory { percent: 96 };
        assert_eq!(mem.setting(), Some("memory"));
        let mem_act = mem.into_activity(1_000);
        assert_eq!(mem_act.title, "Bellek");
        assert_eq!(mem_act.detail, "%96");
        assert_eq!(mem_act.indicator_percent, Some(96));
        assert_eq!(mem_act.icon, Some(Icon::Memory));
    }
}
