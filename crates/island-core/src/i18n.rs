//! The language of every text Islora makes, English unless Turkish is chosen.

#[cfg(not(test))]
use std::sync::atomic::{AtomicU8, Ordering};

use crate::settings::Language;

#[cfg(not(test))]
static ACTIVE: AtomicU8 = AtomicU8::new(0); // 0 = English, 1 = Turkish

// Tests run side by side, so each has a language of its own. They start in Turkish.
#[cfg(test)]
thread_local! {
    static ACTIVE: std::cell::Cell<Language> = const { std::cell::Cell::new(Language::Turkish) };
}

pub fn current() -> Language {
    #[cfg(test)]
    return ACTIVE.get();
    #[cfg(not(test))]
    match ACTIVE.load(Ordering::Relaxed) {
        1 => Language::Turkish,
        _ => Language::English,
    }
}

pub fn set(language: Language) {
    #[cfg(test)]
    ACTIVE.set(language);
    #[cfg(not(test))]
    ACTIVE.store(
        match language {
            Language::English => 0,
            Language::Turkish => 1,
        },
        Ordering::Relaxed,
    );
}

#[inline]
pub fn t(en: &'static str, tr: &'static str) -> &'static str {
    tf(current(), en, tr)
}

#[inline]
pub fn tf(language: Language, en: &'static str, tr: &'static str) -> &'static str {
    match language {
        Language::English => en,
        Language::Turkish => tr,
    }
}

/// `80%` in English and `%80` in Turkish.
pub fn percent(value: impl std::fmt::Display) -> String {
    percent_in(current(), value)
}

pub fn percent_in(language: Language, value: impl std::fmt::Display) -> String {
    match language {
        Language::English => format!("{value}%"),
        Language::Turkish => format!("%{value}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_follow_the_language() {
        set(Language::English);
        assert_eq!(t("Settings", "Ayarlar"), "Settings");
        assert_eq!(percent(80), "80%");
        set(Language::Turkish);
        assert_eq!(current(), Language::Turkish);
        assert_eq!(t("Settings", "Ayarlar"), "Ayarlar");
        assert_eq!(percent(80), "%80");
    }

    /// Nothing Turkish is left in the English texts, and each has a Turkish twin.
    #[test]
    fn every_notice_is_there_in_english() {
        use crate::Indicator::*;
        let notices = || {
            let name = || "Name".to_owned();
            vec![
                Screenshot {
                    path: name(),
                    image: None,
                },
                ScreenClip,
                Copied { what: "Text" },
                BatterySaver { on: true },
                BatterySaver { on: false },
                KeyboardLanguage { code: "EN".into() },
                BluetoothBattery {
                    name: name(),
                    percent: 80,
                },
                AirPods {
                    name: name(),
                    left: Some(80),
                    right: Some(90),
                    case: Some(70),
                },
                AirPodsLow {
                    left: Some(9),
                    right: Some(8),
                },
                AudioOutput { name: name() },
                Microphone { muted: true },
                Microphone { muted: false },
                MicrophoneInUse { app: name() },
                Internet {
                    online: false,
                    network: None,
                },
                Internet {
                    online: true,
                    network: None,
                },
                Wifi { name: name() },
                Vpn {
                    connected: true,
                    name: name(),
                },
                Vpn {
                    connected: false,
                    name: name(),
                },
                AirplaneMode { on: true },
                Usb {
                    added: true,
                    name: name(),
                },
                Usb {
                    added: false,
                    name: name(),
                },
                Display {
                    added: true,
                    count: 2,
                },
                Display {
                    added: false,
                    count: 1,
                },
                Volume {
                    percent: 40,
                    muted: false,
                },
                Volume {
                    percent: 40,
                    muted: true,
                },
                Brightness { percent: 40 },
                CapsLock { on: true },
                NumLock { on: false },
                PluggedIn { percent: 50 },
                Unplugged { percent: 50 },
                PowerSource { on_battery: true },
                PowerSource { on_battery: false },
                LowBattery { percent: 9 },
                BluetoothConnected { name: name() },
                BluetoothDisconnected { name: name() },
                Cpu { percent: 95 },
                Memory { percent: 95 },
            ]
        };
        // The same words in both languages.
        let shared = ["Caps Lock", "Num Lock", "Wi-Fi"];
        let texts = |language| {
            set(language);
            notices()
                .into_iter()
                .map(|notice| {
                    let shown = notice.into_activity(0);
                    let head = [shown.title, shown.leading].concat();
                    let context = shown.indicator_context.map_or_else(Vec::new, |context| {
                        context.subtitle.into_iter().chain(context.chips).collect()
                    });
                    (head, shown.detail, context)
                })
                .collect::<Vec<_>>()
        };
        let (english, turkish) = (texts(Language::English), texts(Language::Turkish));
        for (en, tr) in english.iter().zip(&turkish) {
            assert!(!en.0.is_empty() && !tr.0.is_empty());
            if en.0 != "Name" && !shared.contains(&en.0.as_str()) {
                assert_ne!(en.0, tr.0);
            }
            for text in [&en.0, &en.1].into_iter().chain(&en.2) {
                assert!(text.replace('·', "").is_ascii(), "{text}");
            }
            for (en, tr) in en.2.iter().zip(&tr.2) {
                assert_ne!(en, tr);
            }
        }
        assert_eq!(english[6].1, "Name · 80%");
        assert_eq!(turkish[6].1, "Name · %80");
        assert_eq!(english[7].1, "Left 80% · Right 90% · Case 70%");
        assert_eq!(english[32].1, "9% left");
    }

    #[test]
    fn timers_and_sessions_speak_english() {
        use crate::{FocusView, Island, timer::Timer};
        set(Language::English);
        let timer = Timer::start(60_000, 0);
        assert_eq!(timer.activity(0).detail, "Timer");
        assert_eq!(timer.focus_activity(0, false).detail, "Focus session");
        assert_eq!(timer.focus_activity(0, true).detail, "Break session");
        assert_eq!(timer.clock_activity(0, "Tea").detail, "Clock · Tea");
        assert_eq!(Timer::paused(5_000, 60_000).activity(0).detail, "Paused");

        let title = |island: &mut Island, now| island.frame(now).activity.unwrap().title;
        let mut island = Island::new();
        island.start_timer(1_000, 0);
        assert_eq!(title(&mut island, 1_000), "Time's up");
        let mut island = Island::new();
        island.set_clock_timer(Some((Timer::start(1_000, 0), "Tea".into())), 0);
        let done = island.frame(1_000).activity.unwrap();
        assert_eq!(done.detail, "Clock app · Tea");
        let mut island = Island::new();
        island.set_focus(
            FocusView::Running {
                ends_at: 1_000,
                total: 1_000,
                on_break: false,
            },
            0,
        );
        assert_eq!(title(&mut island, 1_000), "Focus ended");
    }
}
