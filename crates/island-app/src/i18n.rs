//! Lightweight, zero-dependency bilingual UI helper (English default, Turkish optional).

use std::sync::atomic::{AtomicU8, Ordering};

use island_core::settings::Language;

static ACTIVE: AtomicU8 = AtomicU8::new(0); // 0 = English, 1 = Turkish

pub fn current() -> Language {
    match ACTIVE.load(Ordering::Relaxed) {
        1 => Language::Turkish,
        _ => Language::English,
    }
}

pub fn set(language: Language) {
    let code = match language {
        Language::English => 0,
        Language::Turkish => 1,
    };
    ACTIVE.store(code, Ordering::Relaxed);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_english_and_switches_cleanly() {
        assert_eq!(tf(Language::English, "Settings", "Ayarlar"), "Settings");
        assert_eq!(tf(Language::Turkish, "Settings", "Ayarlar"), "Ayarlar");
        set(Language::Turkish);
        assert_eq!(current(), Language::Turkish);
        assert_eq!(t("Settings", "Ayarlar"), "Ayarlar");
        set(Language::English);
        assert_eq!(current(), Language::English);
        assert_eq!(t("Settings", "Ayarlar"), "Settings");
    }
}
