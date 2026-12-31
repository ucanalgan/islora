//! Deterministic local ranked search across all Settings sections.
//!
//! Ranking priority:
//! 1. Exact setting name match
//! 2. Partial setting name match
//! 3. Known aliases / keywords match
//! 4. Setting description match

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
    pub aliases: &'static [&'static str],
    pub description: &'static str,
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
        aliases: &[
            "material", "siyah", "cam", "glass", "black", "yüzey", "liquid", "sıvı",
        ],
        description: "Adanın siyah, buzlu cam veya sıvı cam yüzey malzemesi",
    },
    SearchEntry {
        key: "liquid_look",
        section: Section::Appearance,
        name: "D\u{fc}\u{11f}meler",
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
    },
    SearchEntry {
        key: "island_style",
        section: Section::Appearance,
        name: "Biçim",
        aliases: &["island", "notch", "çentik", "şekil", "style"],
        description: "Yüzen Island veya üst kenara bitişik Notch görünümü",
    },
    SearchEntry {
        key: "reduced_motion",
        section: Section::Appearance,
        name: "Hareketi azalt",
        aliases: &["animasyon", "motion", "reduced", "durağan"],
        description: "Geçişleri kısaltır ve ses dalgasını durağan tutar",
    },
    SearchEntry {
        key: "visible_idle",
        section: Section::Appearance,
        name: "Boşta saat göster",
        aliases: &["boşta görünür", "idle", "saat", "visible", "bekleme"],
        description: "Etkinlik yokken kompakt saat hapını ekranda tutar",
    },
    SearchEntry {
        key: "settings_theme",
        section: Section::General,
        name: "Ayarlar teması",
        aliases: &["tema", "theme", "koyu", "açık", "sistem", "dark", "light"],
        description: "Ayarlar penceresi için Sistem, Koyu veya Açık tema",
    },
    SearchEntry {
        key: "indicator_style",
        section: Section::SystemIndicators,
        name: "Sistem göstergesi görünümü",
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
    },
    SearchEntry {
        key: "suppress_native_osd",
        section: Section::SystemIndicators,
        name: "Windows OSD gizleme",
        aliases: &[
            "osd",
            "flyout",
            "ses çubuğu",
            "parlaklık çubuğu",
            "suppress",
        ],
        description: "Doğrulanmış Windows 11 sürümlerinde korumalı yerel çubuk gizleme",
    },
    SearchEntry {
        key: "media_layout",
        section: Section::MusicPlayer,
        name: "Müzik düzeni",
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
    },
    SearchEntry {
        key: "album_artwork_color",
        section: Section::MusicPlayer,
        name: "Albüm kapağı rengi",
        aliases: &[
            "Album artwork color",
            "kapak",
            "renk",
            "artwork",
            "accent",
            "color",
            "album",
        ],
        description: "Albüm kapağındaki rengi müzik çalarda kullanır",
    },
    SearchEntry {
        key: "sound_wave",
        section: Section::MusicPlayer,
        name: "Ses dalgası",
        aliases: &["dalga", "wave", "ekolayzer", "müzik dalgası"],
        description: "Müzik çalarken görünen dekoratif hareket (ses analizi yapmaz)",
    },
    SearchEntry {
        key: "wave_shape",
        section: Section::MusicPlayer,
        name: "Dalga şekli",
        aliases: &[
            "klasik", "akıcı", "nokta", "spektrum", "fluid", "pulse", "spectrum",
        ],
        description: "Klasik Çubuklar, Akıcı Dalga, Nabız Noktaları veya Mikro Spektrum",
    },
    SearchEntry {
        key: "wave_pattern",
        section: Section::MusicPlayer,
        name: "Dalga deseni",
        aliases: &["nefes", "akış", "dalga", "breathe", "drift", "ripple"],
        description: "Dalga öğelerinin Nefes, Akış veya Dalgalanma faz düzeni",
    },
    SearchEntry {
        key: "wave_style",
        section: Section::MusicPlayer,
        name: "Dalga hareketi",
        aliases: &["sakin", "normal", "canlı", "hız", "calm", "lively"],
        description: "Dalga hareketinin hız ve genlik yoğunluğu",
    },
    SearchEntry {
        key: "airpods_ear_pause",
        section: Section::MusicPlayer,
        name: "Kulaklık çıkınca duraklat",
        aliases: &[
            "airpods",
            "kulaklık",
            "duraklat",
            "ear",
            "otomatik duraklat",
        ],
        description: "AirPods kulaklığı çıkınca müziği duraklatır, takınca devam ettirir",
    },
    SearchEntry {
        key: "task_layout",
        section: Section::Activities,
        name: "Görev yerleşimi",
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
    },
    SearchEntry {
        key: "progress_style",
        section: Section::Activities,
        name: "İlerleme görünümü",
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
    },
    SearchEntry {
        key: "timer_presets",
        section: Section::Activities,
        name: "Zamanlayıcı süreleri",
        aliases: &["süre", "dakika", "timer", "preset", "odak"],
        description: "Ana görünümde sunulan dört hızlı zamanlayıcı süresi",
    },
    SearchEntry {
        key: "start_mode",
        section: Section::Activities,
        name: "Başlangıç modu",
        aliases: &["odak", "zamanlayıcı", "focus", "timer"],
        description: "Hızlı başlatmada Odak oturumu veya Islora zamanlayıcısı",
    },
    SearchEntry {
        key: "calendar_ics_url",
        section: Section::Activities,
        name: "Takvim adresi",
        aliases: &["takvim", "ics", "ical", "etkinlik", "calendar"],
        description: "Yaklaşan etkinlikleri okumak için özel iCal adresi",
    },
    SearchEntry {
        key: "notices_off",
        section: Section::SystemIndicators,
        name: "Göstergeler",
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
    },
    SearchEntry {
        key: "windows_notifications",
        section: Section::SystemNotifications,
        name: "Windows bildirimleri",
        aliases: &["bildirim", "toast", "notification", "mesaj"],
        description: "Windows uygulama bildirimlerini adada göster",
    },
    SearchEntry {
        key: "suppress_native_toast",
        section: Section::SystemNotifications,
        name: "Windows bildirim kartlarını gizle",
        aliases: &[
            "toast",
            "banner",
            "bildirim",
            "gizle",
            "dnd",
            "hide native notification",
        ],
        description: "DND açmadan yalnızca Islora çalışırken Windows toast kartlarını gizle",
    },
    SearchEntry {
        key: "focus_hides_notifications",
        section: Section::SystemNotifications,
        name: "Odak / Rahats\u{131}z etmeyin a\u{e7}\u{131}kken gizle",
        aliases: &[
            "odak",
            "focus",
            "dnd",
            "rahats\u{131}z etmeyin",
            "Hide during Focus / Do not disturb",
        ],
        description: "Odak oturumu veya Rahats\u{131}z etmeyin a\u{e7}\u{131}kken ada bildirimlerini gizle",
    },
    SearchEntry {
        key: "muted_apps",
        section: Section::SystemNotifications,
        name: "Sessiz uygulamalar",
        aliases: &["sessiz", "mute", "sustur", "uygulama"],
        description: "Adada susturulan Windows uygulamalarını sıfırla",
    },
    SearchEntry {
        key: "quick_controls_timeout",
        section: Section::Activities,
        name: "Hızlı Kontroller kapanma süresi",
        aliases: &[
            "hızlı kontroller",
            "timeout",
            "süre",
            "otomatik kapanma",
            "gizlilik",
        ],
        description: "Hızlı Kontroller panelinin etkileşimsiz kapanma süresi",
    },
    SearchEntry {
        key: "claude_sessions",
        section: Section::Activities,
        name: "Claude",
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
    },
    SearchEntry {
        key: "codex_sessions",
        section: Section::Activities,
        name: "Codex",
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
    },
    SearchEntry {
        key: "autostart",
        section: Section::General,
        name: "Windows ile başlat",
        aliases: &["otomatik başlat", "startup", "autostart", "açılış"],
        description: "Oturum açıldığında Islora'yı otomatik başlat",
    },
    SearchEntry {
        key: "language",
        section: Section::General,
        name: "Dil / Language",
        aliases: &[
            "dil", "language", "english", "türkçe", "turkish", "tr", "en",
        ],
        description: "Arayüz dilini seçin (English / Türkçe)",
    },
    SearchEntry {
        key: "monitor",
        section: Section::General,
        name: "Ekran seçimi",
        aliases: &["monitör", "monitor", "ekran", "display"],
        description: "Adanın görüneceği monitörü seçin",
    },
    SearchEntry {
        key: "update_check",
        section: Section::Updates,
        name: "Güncellemeler",
        aliases: &[
            "güncelle",
            "güncelleme",
            "update",
            "sürüm",
            "version",
            "yeni sürüm",
        ],
        description: "Yeni sürümleri denetle, haber ver ve yükle",
    },
    SearchEntry {
        key: "backup_restore",
        section: Section::Updates,
        name: "Yedekleme ve Kurtarma",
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
    let name = fold_turkish(entry.name);
    if name == q {
        return Some(MatchRank::ExactName);
    }
    if name.contains(q) {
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
    if fold_turkish(entry.description).contains(q) {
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
