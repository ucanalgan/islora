//! Deterministic local ranked search across all Settings sections.
//!
//! Ranking priority:
//! 1. Exact setting name match
//! 2. Partial setting name match
//! 3. Known aliases / keywords match
//! 4. Setting description match

use crate::i18n::tf;
use crate::settings::Language;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    #[default]
    Appearance,
    SystemIndicators,
    MusicPlayer,
    Activities,
    SystemNotifications,
    General,
    Updates,
}

impl Section {
    pub const ALL: [Self; 7] = [
        Self::Appearance,
        Self::SystemIndicators,
        Self::MusicPlayer,
        Self::Activities,
        Self::SystemNotifications,
        Self::General,
        Self::Updates,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::SystemIndicators => "indicators",
            Self::MusicPlayer => "music",
            Self::Activities => "activities",
            Self::SystemNotifications => "notifications",
            Self::General => "general",
            Self::Updates => "updates",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim() {
            // A page of its own up to 1.3.
            "quick_controls" => Some(Self::Activities),
            id => Self::ALL.into_iter().find(|s| s.id() == id),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Görünüm",
            Self::SystemIndicators => "Göstergeler",
            Self::MusicPlayer => "Müzik Çalar",
            Self::Activities => "Etkinlikler",
            Self::SystemNotifications => "Bildirimler",
            Self::General => "Genel",
            Self::Updates => "Güncelleme ve Yedek",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchEntry {
    pub key: &'static str,
    pub section: Section,
    pub name: &'static str,
    pub english_name: &'static str,
    pub aliases: &'static [&'static str],
    pub description: &'static str,
    pub english_description: &'static str,
}

impl SearchEntry {
    pub fn name_in(&self, language: Language) -> &'static str {
        tf(language, self.english_name, self.name)
    }

    pub fn description_in(&self, language: Language) -> &'static str {
        tf(language, self.english_description, self.description)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchRank {
    ExactName = 0,
    PartialName = 1,
    Alias = 2,
    Description = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub entry: &'static SearchEntry,
    pub rank: MatchRank,
}

pub const ENTRIES: &[SearchEntry] = &[
    SearchEntry {
        key: "material",
        section: Section::Appearance,
        name: "Tasarım",
        english_name: "Surface",
        aliases: &[
            "material", "siyah", "cam", "glass", "black", "yüzey", "liquid", "sıvı",
        ],
        description: "Adanın siyah, buzlu cam veya sıvı cam yüzey malzemesi",
        english_description: "Black, glass or liquid glass",
    },
    SearchEntry {
        key: "liquid_look",
        section: Section::Appearance,
        name: "D\u{fc}\u{11f}meler",
        english_name: "Buttons",
        aliases: &[
            "buttons",
            "colour",
            "vivid",
            "clear",
            "d\u{fc}\u{11f}me",
            "renk",
            "canl\u{131}",
            "berrak",
        ],
        description: "S\u{131}v\u{131} camda d\u{fc}\u{11f}melerin berrak veya canl\u{131} g\u{f6}r\u{fc}n\u{fc}m\u{fc}",
        english_description: "Clear or vivid buttons on liquid glass",
    },
    SearchEntry {
        key: "island_style",
        section: Section::Appearance,
        name: "Biçim",
        english_name: "Shape",
        aliases: &["island", "notch", "çentik", "şekil", "style"],
        description: "Yüzen Island veya üst kenara bitişik Notch görünümü",
        english_description: "A floating island, or a notch at the top edge",
    },
    SearchEntry {
        key: "reduced_motion",
        section: Section::Appearance,
        name: "Hareketi azalt",
        english_name: "Reduce motion",
        aliases: &["animasyon", "motion", "reduced", "durağan"],
        description: "Geçişleri kısaltır ve ses dalgasını durağan tutar",
        english_description: "Shorter transitions and a still sound wave",
    },
    SearchEntry {
        key: "visible_idle",
        section: Section::Appearance,
        name: "Boşta saat göster",
        english_name: "Show a clock when idle",
        aliases: &["boşta görünür", "idle", "saat", "visible", "bekleme"],
        description: "Etkinlik yokken kompakt saat hapını ekranda tutar",
        english_description: "The island stays on screen as a small clock",
    },
    SearchEntry {
        key: "settings_theme",
        section: Section::General,
        name: "Ayarlar teması",
        english_name: "Settings window theme",
        aliases: &["tema", "theme", "koyu", "açık", "sistem", "dark", "light"],
        description: "Ayarlar penceresi için Sistem, Koyu veya Açık tema",
        english_description: "System, dark or light",
    },
    SearchEntry {
        key: "indicator_style",
        section: Section::SystemIndicators,
        name: "Sistem göstergesi görünümü",
        english_name: "Indicator style",
        aliases: &[
            "halka",
            "kenar",
            "bağlam",
            "ring",
            "edge",
            "context",
            "gösterge",
        ],
        description: "Ses, parlaklık ve pil göstergelerinin görsel stili",
        english_description: "How volume, brightness and battery look",
    },
    SearchEntry {
        key: "suppress_native_osd",
        section: Section::SystemIndicators,
        name: "Windows OSD gizleme",
        english_name: "Hide Windows volume & brightness flyout",
        aliases: &[
            "osd",
            "flyout",
            "ses çubuğu",
            "parlaklık çubuğu",
            "suppress",
        ],
        description: "Doğrulanmış Windows 11 sürümlerinde korumalı yerel çubuk gizleme",
        english_description: "Works only on Windows 11 builds where it was checked",
    },
    SearchEntry {
        key: "fullscreen_levels",
        section: Section::SystemIndicators,
        name: "Tam ekranda ses ve parlaklığı adada göster",
        english_name: "Show volume and brightness in full screen",
        aliases: &["tam ekran", "fullscreen", "oyun", "game", "video", "film"],
        description: "Ada tam ekranda yalnızca bu ikisi için kısa süre görünür",
        english_description: "In full screen the island shows briefly for these two only",
    },
    SearchEntry {
        key: "media_layout",
        section: Section::MusicPlayer,
        name: "Müzik düzeni",
        english_name: "Music layout",
        aliases: &[
            "müzik",
            "müzik görünümü",
            "media",
            "kompakt",
            "standart",
            "detaylı",
            "şarkı",
        ],
        description: "Müzik oynatıcının kompakt, standart veya bilgi odaklı düzeni",
        english_description: "Compact, standard or informative",
    },
    SearchEntry {
        key: "album_artwork_color",
        section: Section::MusicPlayer,
        name: "Albüm kapağı rengi",
        english_name: "Album artwork color",
        aliases: &[
            "Album artwork color",
            "kapak",
            "renk",
            "artwork",
            "accent",
            "color",
            "album",
        ],
        description: "Ses dalgasını ve ilerleme çubuğunu kapaktaki renge uyarlar.",
        english_description: "Matches the sound wave and progress bar to the album artwork.",
    },
    SearchEntry {
        key: "sound_wave",
        section: Section::MusicPlayer,
        name: "Ses dalgası",
        english_name: "Sound wave",
        aliases: &["dalga", "wave", "ekolayzer", "müzik dalgası"],
        description: "Müzik çalarken görünen dekoratif hareket (ses analizi yapmaz)",
        english_description: "Decorative playback indicator; does not analyze audio",
    },
    SearchEntry {
        key: "wave_shape",
        section: Section::MusicPlayer,
        name: "Dalga şekli",
        english_name: "Wave shape",
        aliases: &[
            "klasik", "akıcı", "nokta", "spektrum", "fluid", "pulse", "spectrum",
        ],
        description: "Klasik Çubuklar, Akıcı Dalga, Nabız Noktaları veya Mikro Spektrum",
        english_description: "Classic Bars, Fluid Wave, Pulse Dots or Micro Spectrum",
    },
    SearchEntry {
        key: "wave_pattern",
        section: Section::MusicPlayer,
        name: "Dalga deseni",
        english_name: "Wave pattern",
        aliases: &["nefes", "akış", "dalga", "breathe", "drift", "ripple"],
        description: "Dalga öğelerinin Nefes, Akış veya Dalgalanma faz düzeni",
        english_description: "Breathe, Drift or Ripple",
    },
    SearchEntry {
        key: "wave_style",
        section: Section::MusicPlayer,
        name: "Dalga hareketi",
        english_name: "Wave motion",
        aliases: &["sakin", "normal", "canlı", "hız", "calm", "lively"],
        description: "Dalga hareketinin hız ve genlik yoğunluğu",
        english_description: "Calm, normal or lively",
    },
    SearchEntry {
        key: "airpods_ear_pause",
        section: Section::MusicPlayer,
        name: "Kulaklık çıkınca duraklat",
        english_name: "Pause when earbud removed",
        aliases: &[
            "airpods",
            "kulaklık",
            "duraklat",
            "ear",
            "otomatik duraklat",
        ],
        description: "AirPods kulaklığı çıkınca müziği duraklatır, takınca devam ettirir",
        english_description: "The music goes on when you put it back",
    },
    SearchEntry {
        key: "task_layout",
        section: Section::Activities,
        name: "Görev yerleşimi",
        english_name: "Activity layout",
        aliases: &[
            "baloncuk",
            "ortak",
            "ön",
            "bubble",
            "shared",
            "front",
            "müzik ile iş",
        ],
        description: "Müzik ile Odak, zamanlayıcı veya gönderim birlikteyken yerleşim",
        english_description: "Where a timer, focus session or send goes while music plays",
    },
    SearchEntry {
        key: "progress_style",
        section: Section::Activities,
        name: "İlerleme görünümü",
        english_name: "Sending progress",
        aliases: &[
            "halka",
            "kenar",
            "dolgu",
            "ring",
            "edge",
            "fill",
            "gönderim",
        ],
        description: "Telefona gönderirken açık görünümde ilerleme stili",
        english_description: "How the island shows a file on its way to your phone",
    },
    SearchEntry {
        key: "timer_presets",
        section: Section::Activities,
        name: "Zamanlayıcı süreleri",
        english_name: "Timer durations",
        aliases: &["süre", "dakika", "timer", "preset", "odak"],
        description: "Ana görünümde sunulan dört hızlı zamanlayıcı süresi",
        english_description: "The four durations in the home view",
    },
    SearchEntry {
        key: "start_mode",
        section: Section::Activities,
        name: "Başlangıç modu",
        english_name: "Start mode",
        aliases: &["odak", "zamanlayıcı", "focus", "timer"],
        description: "Hızlı başlatmada Odak oturumu veya Islora zamanlayıcısı",
        english_description: "Whether a duration starts a focus session or a timer",
    },
    SearchEntry {
        key: "calendar_ics_url",
        section: Section::Activities,
        name: "Takvim adresi",
        english_name: "Calendar address",
        aliases: &["takvim", "ics", "ical", "etkinlik", "calendar"],
        description: "Yaklaşan etkinlikleri okumak için özel iCal adresi",
        english_description: "Your private iCal link for upcoming events",
    },
    SearchEntry {
        key: "notices_off",
        section: Section::SystemIndicators,
        name: "Göstergeler",
        english_name: "Indicators",
        aliases: &[
            "sistem bildirimleri",
            "indicators",
            "pil",
            "ses",
            "parlaklık",
            "wifi",
            "cpu",
            "işlemci",
            "ram",
            "bellek",
            "kamera",
            "usb",
        ],
        description: "Hangi sistem göstergelerinin adada görüneceğini açıp kapatın",
        english_description: "Choose which system indicators show in the island",
    },
    SearchEntry {
        key: "windows_notifications",
        section: Section::SystemNotifications,
        name: "Windows bildirimleri",
        english_name: "Windows notifications",
        aliases: &["bildirim", "toast", "notification", "mesaj"],
        description: "Windows uygulama bildirimlerini adada göster",
        english_description: "Show them in the island",
    },
    SearchEntry {
        key: "suppress_native_toast",
        section: Section::SystemNotifications,
        name: "Windows bildirim kartlarını gizle",
        english_name: "Hide Windows' own banners",
        aliases: &[
            "toast",
            "banner",
            "bildirim",
            "gizle",
            "dnd",
            "hide native notification",
        ],
        description: "DND açmadan yalnızca Islora çalışırken Windows toast kartlarını gizle",
        english_description: "So nothing shows twice while Islora runs",
    },
    SearchEntry {
        key: "focus_hides_notifications",
        section: Section::SystemNotifications,
        name: "Odak / Rahats\u{131}z etmeyin a\u{e7}\u{131}kken gizle",
        english_name: "Hide during Focus and Do not disturb",
        aliases: &[
            "odak",
            "focus",
            "dnd",
            "rahats\u{131}z etmeyin",
            "Hide during Focus / Do not disturb",
        ],
        description: "Odak oturumu veya Rahats\u{131}z etmeyin a\u{e7}\u{131}kken ada bildirimlerini gizle",
        english_description: "Indicators such as volume and battery still show",
    },
    SearchEntry {
        key: "muted_apps",
        section: Section::SystemNotifications,
        name: "Sessiz uygulamalar",
        english_name: "Muted apps",
        aliases: &["sessiz", "mute", "sustur", "uygulama"],
        description: "Adada susturulan Windows uygulamalarını sıfırla",
        english_description: "Unmute the apps you muted in the island",
    },
    SearchEntry {
        key: "quick_controls_timeout",
        section: Section::Activities,
        name: "Hızlı Kontroller kapanma süresi",
        english_name: "Quick Controls: close after",
        aliases: &[
            "hızlı kontroller",
            "timeout",
            "süre",
            "otomatik kapanma",
            "gizlilik",
        ],
        description: "Hızlı Kontroller panelinin etkileşimsiz kapanma süresi",
        english_description: "How long they stay open without the pointer",
    },
    SearchEntry {
        key: "claude_sessions",
        section: Section::Activities,
        name: "Claude",
        english_name: "Claude",
        aliases: &[
            "ajan",
            "oturum",
            "codex",
            "session",
            "agent",
            "yapay zeka",
            "ai",
        ],
        description: "Claude Code oturumlarını adada göster",
        english_description: "Show Claude Code sessions in the island",
    },
    SearchEntry {
        key: "codex_sessions",
        section: Section::Activities,
        name: "Codex",
        english_name: "Codex",
        aliases: &[
            "ajan",
            "oturum",
            "claude",
            "session",
            "agent",
            "yapay zeka",
            "ai",
        ],
        description: "Codex oturumlarını adada göster",
        english_description: "Show Codex sessions in the island",
    },
    SearchEntry {
        key: "autostart",
        section: Section::General,
        name: "Windows ile başlat",
        english_name: "Start with Windows",
        aliases: &["otomatik başlat", "startup", "autostart", "açılış"],
        description: "Oturum açıldığında Islora'yı otomatik başlat",
        english_description: "Islora is ready as soon as you sign in",
    },
    SearchEntry {
        key: "language",
        section: Section::General,
        name: "Dil / Language",
        english_name: "Language",
        aliases: &[
            "dil", "language", "english", "türkçe", "turkish", "tr", "en",
        ],
        description: "Arayüz dilini seçin (English / Türkçe)",
        english_description: "The language of Islora (English / Türkçe)",
    },
    SearchEntry {
        key: "monitor",
        section: Section::General,
        name: "Ekran seçimi",
        english_name: "Display",
        aliases: &["monitör", "monitor", "ekran", "display"],
        description: "Adanın görüneceği monitörü seçin",
        english_description: "Choose the display the island is on",
    },
    SearchEntry {
        key: "update_check",
        section: Section::Updates,
        name: "Güncellemeler",
        english_name: "Updates",
        aliases: &[
            "güncelle",
            "güncelleme",
            "update",
            "sürüm",
            "version",
            "yeni sürüm",
        ],
        description: "Yeni sürümleri denetle, haber ver ve yükle",
        english_description: "Look for new versions, hear about them and install them",
    },
    SearchEntry {
        key: "backup_restore",
        section: Section::Updates,
        name: "Yedekleme ve Kurtarma",
        english_name: "Backup and recovery",
        aliases: &[
            "yedek",
            "backup",
            "restore",
            "json",
            "içe aktar",
            "dışa aktar",
            "sağlık",
            "sıfırla",
        ],
        description: "Ayarları JSON olarak dışa/içe aktarın ve yapılandırma sağlığını görün",
        english_description: "Export or import the settings, and see their health",
    },
];

pub fn search(query: &str) -> Vec<SearchHit> {
    let q = fold_turkish(query.trim());
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for entry in ENTRIES {
        if let Some(rank) = match_entry(entry, &q) {
            hits.push(SearchHit { entry, rank });
        }
    }
    hits.sort_by(|a, b| {
        a.rank
            .cmp(&b.rank)
            .then_with(|| a.entry.section.cmp(&b.entry.section))
            .then_with(|| a.entry.name.cmp(b.entry.name))
    });
    hits
}

fn match_entry(entry: &SearchEntry, q: &str) -> Option<MatchRank> {
    let names = [entry.name, entry.english_name].map(fold_turkish);
    if names.iter().any(|name| name == q) {
        return Some(MatchRank::ExactName);
    }
    if names.iter().any(|name| name.contains(q)) {
        return Some(MatchRank::PartialName);
    }
    if entry
        .aliases
        .iter()
        .any(|alias| fold_turkish(alias).contains(q))
        || fold_turkish(entry.key).contains(q)
    {
        return Some(MatchRank::Alias);
    }
    if [entry.description, entry.english_description]
        .iter()
        .any(|description| fold_turkish(description).contains(q))
    {
        return Some(MatchRank::Description);
    }
    None
}

fn fold_turkish(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            'İ' | 'I' | 'ı' => out.push('i'),
            'Ö' => out.push('ö'),
            'Ü' => out.push('ü'),
            'Ş' => out.push('ş'),
            'Ç' => out.push('ç'),
            'Ğ' => out.push('ğ'),
            other => {
                for lower in other.to_lowercase() {
                    out.push(lower);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_ranks_exact_over_partial_over_alias_over_description() {
        let hits = search("Biçim");
        assert_eq!(hits[0].entry.key, "island_style");
        assert_eq!(hits[0].rank, MatchRank::ExactName);

        let wave_hits = search("dalga");
        assert!(wave_hits.iter().all(|h| h.rank <= MatchRank::Description));
        assert!(
            wave_hits
                .windows(2)
                .all(|pair| pair[0].rank <= pair[1].rank)
        );
        assert_eq!(wave_hits[0].rank, MatchRank::PartialName);

        let alias_hits = search("json");
        assert_eq!(alias_hits[0].entry.key, "backup_restore");
        assert_eq!(alias_hits[0].rank, MatchRank::Alias);
    }

    #[test]
    fn search_finds_the_agent_sessions() {
        for query in [
            "ajan",
            "oturum",
            "claude",
            "codex",
            "session",
            "agent",
            "yapay zeka",
            "ai",
        ] {
            let hits = search(query);
            for key in ["claude_sessions", "codex_sessions"] {
                assert!(
                    hits.iter().any(|hit| {
                        hit.entry.key == key && hit.entry.section == Section::Activities
                    }),
                    "{query}: {key}"
                );
            }
        }
    }

    #[test]
    fn search_finds_liquid_look_in_both_languages() {
        for query in [
            "buttons",
            "colour",
            "vivid",
            "clear",
            "d\u{fc}\u{11f}me",
            "renk",
            "canl\u{131}",
            "berrak",
        ] {
            assert!(
                search(query).iter().any(|hit| {
                    hit.entry.key == "liquid_look" && hit.entry.section == Section::Appearance
                }),
                "{query}"
            );
        }
    }

    #[test]
    fn search_finds_liquid_material_in_both_languages() {
        for query in ["liquid", "s\u{131}v\u{131}"] {
            assert!(search(query).iter().any(|hit| hit.entry.key == "material"));
        }
    }

    #[test]
    fn search_finds_the_update_setting_in_both_languages() {
        for query in ["güncelle", "update", "sürüm"] {
            let hits = search(query);
            assert!(
                hits.iter().any(|hit| hit.entry.key == "update_check"),
                "{query}"
            );
        }
    }

    #[test]
    fn search_finds_album_artwork_color_in_both_languages() {
        for query in [
            "Albüm kapağı rengi",
            "Album artwork color",
            "kapak",
            "renk",
            "artwork",
            "accent",
            "color",
            "album",
        ] {
            assert!(
                search(query).iter().any(|hit| {
                    hit.entry.key == "album_artwork_color"
                        && hit.entry.section == Section::MusicPlayer
                }),
                "{query}"
            );
        }
    }

    #[test]
    fn search_is_turkish_case_insensitive_and_empty_query_returns_nothing() {
        assert!(search("   ").is_empty());
        let hits = search("İŞLEMCİ");
        assert_eq!(hits[0].entry.key, "notices_off");
        assert_eq!(hits[0].entry.section, Section::SystemIndicators);
    }

    #[test]
    fn search_finds_focus_and_do_not_disturb_in_both_languages() {
        let hits = search("Odak / Rahats\u{131}z etmeyin a\u{e7}\u{131}kken gizle");
        assert!(hits.iter().any(|hit| {
            hit.entry.key == "focus_hides_notifications" && hit.rank == MatchRank::ExactName
        }));

        for query in [
            "Odak",
            "Rahats\u{131}z etmeyin",
            "Focus",
            "Do not disturb",
            "Hide during Focus / Do not disturb",
        ] {
            assert!(
                search(query)
                    .iter()
                    .any(|hit| hit.entry.key == "focus_hides_notifications"),
                "missing the notification setting for {query}"
            );
        }
    }

    #[test]
    fn all_sections_round_trip_ids() {
        for section in Section::ALL {
            assert_eq!(Section::from_id(section.id()), Some(section));
        }
    }
}
