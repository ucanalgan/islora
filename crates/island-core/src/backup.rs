//! Portable JSON settings backup and Smart Merge restore.
//!
//! Separate from protected migration backups (`.bak` / `protected-*.bak`):
//! - Uses its own `format_version` (independent of `config.toml` `schema_version`).
//! - Filters out secrets (`calendar_ics_url`), device-specific keys (`monitor`,
//!   `autostart`), and unknown keys by default.
//! - Embeds a deterministic SHA-256 digest of the canonical `settings` object.
//!   Note: an embedded SHA-256 digest detects accidental corruption or casual
//!   edits, but does not cryptographically authenticate the backup's author.

use std::collections::BTreeMap;

use crate::config;
use crate::settings::Feature;

pub const BACKUP_FORMAT_VERSION: u32 = 1;
pub const MAX_BACKUP_BYTES: usize = 64 * 1024;

/// Portable preference keys allowed in user backups.
/// Explicitly excludes `calendar_ics_url` (secret), `monitor` (device-specific),
/// and `autostart` (machine-local startup registration).
const PORTABLE_KEYS: &[&str] = &[
    "airpods_ear_pause",
    "album_artwork_color",
    "claude_sessions",
    "codex_sessions",
    "focus_hides_notifications",
    "fullscreen_levels",
    "high_priority_apps",
    "indicator_style",
    "island_style",
    "language",
    "material",
    "liquid_look",
    "media_layout",
    "muted_apps",
    "notices_off",
    "private_apps",
    "progress_style",
    "quick_controls_timeout",
    "reduced_motion",
    "settings_theme",
    "sound_wave",
    "start_mode",
    "suppress_native_osd",
    "suppress_native_toast",
    "task_layout",
    "timer_presets",
    "update_check",
    "visible_idle",
    "wave_pattern",
    "wave_shape",
    "wave_style",
    "windows_notifications",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortableBackup {
    pub format_version: u32,
    pub settings: BTreeMap<String, String>,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackupError {
    Oversized(usize),
    InvalidJson(&'static str),
    UnsupportedFutureVersion(u32),
    MissingField(&'static str),
    IntegrityMismatch,
    UnsupportedKey(String),
    InvalidValue(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeChangeKind {
    Added,
    Changed { previous: String },
    Unchanged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeEntry {
    pub key: String,
    pub value: String,
    pub kind: MergeChangeKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergePreview {
    pub entries: Vec<MergeEntry>,
}

impl MergePreview {
    pub fn added_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| matches!(e.kind, MergeChangeKind::Added))
            .count()
    }

    pub fn changed_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| matches!(e.kind, MergeChangeKind::Changed { .. }))
            .count()
    }

    pub fn unchanged_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| matches!(e.kind, MergeChangeKind::Unchanged))
            .count()
    }
}

pub fn suggested_filename(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> String {
    format!("islora-settings-{year:04}-{month:02}-{day:02}-{hour:02}{minute:02}.json")
}

/// Exports explicit portable settings from `config.toml` text into a canonical
/// versioned JSON string with an embedded SHA-256 digest.
pub fn export_json(config_text: &str) -> String {
    let mut settings = BTreeMap::new();
    for &key in PORTABLE_KEYS {
        if let Some(value) = config::read_value(config_text, key) {
            settings.insert(key.to_owned(), value);
        }
    }
    let canonical = canonical_settings_json(&settings);
    let digest = sha256_hex(canonical.as_bytes());
    format!(
        "{{\n  \"format_version\": {BACKUP_FORMAT_VERSION},\n  \"sha256\": \"{digest}\",\n  \"settings\": {canonical}\n}}\n"
    )
}

/// Validates size, JSON structure, version, SHA-256 digest, and allowed keys.
pub fn parse_and_verify(bytes: &[u8]) -> Result<PortableBackup, BackupError> {
    if bytes.len() > MAX_BACKUP_BYTES {
        return Err(BackupError::Oversized(bytes.len()));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| BackupError::InvalidJson("invalid UTF-8"))?;
    let mut parser = Parser::new(text);
    parser.expect_char('{')?;
    let mut format_version: Option<u32> = None;
    let mut sha256: Option<String> = None;
    let mut settings: Option<BTreeMap<String, String>> = None;

    parser.skip_ws();
    if !parser.consume_char('}') {
        loop {
            let field = parser.parse_string()?;
            parser.expect_char(':')?;
            match field.as_str() {
                "format_version" => {
                    if format_version.is_some() {
                        return Err(BackupError::InvalidJson("duplicate format_version"));
                    }
                    format_version = Some(parser.parse_u32()?);
                }
                "sha256" => {
                    if sha256.is_some() {
                        return Err(BackupError::InvalidJson("duplicate sha256"));
                    }
                    sha256 = Some(parser.parse_string()?);
                }
                "settings" => {
                    if settings.is_some() {
                        return Err(BackupError::InvalidJson("duplicate settings"));
                    }
                    settings = Some(parser.parse_string_map()?);
                }
                _ => return Err(BackupError::InvalidJson("unexpected top-level field")),
            }
            parser.skip_ws();
            if parser.consume_char(',') {
                continue;
            }
            parser.expect_char('}')?;
            break;
        }
    }
    parser.skip_ws();
    if !parser.is_eof() {
        return Err(BackupError::InvalidJson("trailing characters"));
    }

    let format_version = format_version.ok_or(BackupError::MissingField("format_version"))?;
    if format_version == 0 || format_version > BACKUP_FORMAT_VERSION {
        return Err(BackupError::UnsupportedFutureVersion(format_version));
    }
    let sha256 = sha256.ok_or(BackupError::MissingField("sha256"))?;
    let settings = settings.ok_or(BackupError::MissingField("settings"))?;

    for (key, value) in &settings {
        if !PORTABLE_KEYS.contains(&key.as_str()) {
            return Err(BackupError::UnsupportedKey(key.clone()));
        }
        if value
            .chars()
            .any(|c| c == '"' || c == '\n' || c == '\r' || c.is_control())
        {
            return Err(BackupError::InvalidValue(key.clone()));
        }
    }

    let canonical = canonical_settings_json(&settings);
    let expected = sha256_hex(canonical.as_bytes());
    if sha256 != expected {
        return Err(BackupError::IntegrityMismatch);
    }

    Ok(PortableBackup {
        format_version,
        settings,
        sha256,
    })
}

/// Computes a deterministic preview comparing `backup` against `current_config`.
/// Keys absent from the backup are untouched and not listed as removals.
pub fn preview_merge(current_config: &str, backup: &PortableBackup) -> MergePreview {
    let mut entries = Vec::with_capacity(backup.settings.len());
    for (key, value) in &backup.settings {
        let kind = match config::read_value(current_config, key) {
            None => MergeChangeKind::Added,
            Some(prev) if prev == *value => MergeChangeKind::Unchanged,
            Some(prev) => MergeChangeKind::Changed { previous: prev },
        };
        entries.push(MergeEntry {
            key: key.clone(),
            value: value.clone(),
            kind,
        });
    }
    MergePreview { entries }
}

/// Applies `backup` onto `current_config` while preserving settings absent from
/// the backup, comments, unknown keys, and `calendar_ics_url`.
pub fn apply_merge(current_config: &str, backup: &PortableBackup) -> String {
    let mut merged = current_config.to_owned();
    for (key, value) in &backup.settings {
        merged = config::write_value(&merged, key, value);
    }
    merged
}

/// Every portable key must belong to one of the known feature owners.
pub fn all_portable_keys_owned() -> bool {
    PORTABLE_KEYS
        .iter()
        .all(|key| *key == "settings_theme" || Feature::ALL.iter().any(|f| f.keys().contains(key)))
}

fn canonical_settings_json(settings: &BTreeMap<String, String>) -> String {
    let mut out = String::from("{");
    for (idx, (key, value)) in settings.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        push_json_string(&mut out, key);
        out.push(':');
        push_json_string(&mut out, value);
    }
    out.push('}');
    out
}

fn push_json_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            bytes: text.as_bytes(),
            pos: 0,
        }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn consume_char(&mut self, expected: char) -> bool {
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&(expected as u8)) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect_char(&mut self, expected: char) -> Result<(), BackupError> {
        if self.consume_char(expected) {
            Ok(())
        } else {
            Err(BackupError::InvalidJson("unexpected token"))
        }
    }

    fn parse_u32(&mut self) -> Result<u32, BackupError> {
        self.skip_ws();
        let start = self.pos;
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(BackupError::InvalidJson("expected integer"));
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| BackupError::InvalidJson("invalid integer"))?;
        s.parse::<u32>()
            .map_err(|_| BackupError::InvalidJson("integer out of range"))
    }

    fn parse_string(&mut self) -> Result<String, BackupError> {
        self.expect_char('"')?;
        let mut out = String::new();
        while let Some(&b) = self.bytes.get(self.pos) {
            self.pos += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = *self
                        .bytes
                        .get(self.pos)
                        .ok_or(BackupError::InvalidJson("unterminated escape"))?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = self
                                .bytes
                                .get(self.pos..self.pos + 4)
                                .ok_or(BackupError::InvalidJson("short unicode escape"))?;
                            self.pos += 4;
                            let code = u32::from_str_radix(
                                std::str::from_utf8(hex)
                                    .map_err(|_| BackupError::InvalidJson("bad unicode escape"))?,
                                16,
                            )
                            .map_err(|_| BackupError::InvalidJson("bad unicode hex"))?;
                            let ch = char::from_u32(code)
                                .ok_or(BackupError::InvalidJson("invalid scalar"))?;
                            out.push(ch);
                        }
                        _ => return Err(BackupError::InvalidJson("unsupported escape")),
                    }
                }
                c if c < 0x20 => return Err(BackupError::InvalidJson("control char in string")),
                _ => {
                    // Decode UTF-8 sequence starting at `self.pos - 1`.
                    let rest = std::str::from_utf8(&self.bytes[self.pos - 1..])
                        .map_err(|_| BackupError::InvalidJson("invalid UTF-8 in string"))?;
                    let ch = rest
                        .chars()
                        .next()
                        .ok_or(BackupError::InvalidJson("unexpected eof"))?;
                    out.push(ch);
                    self.pos += ch.len_utf8() - 1;
                }
            }
        }
        Err(BackupError::InvalidJson("unterminated string"))
    }

    fn parse_string_map(&mut self) -> Result<BTreeMap<String, String>, BackupError> {
        self.expect_char('{')?;
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.consume_char('}') {
            return Ok(map);
        }
        loop {
            let key = self.parse_string()?;
            self.expect_char(':')?;
            let value = self.parse_string()?;
            if map.insert(key, value).is_some() {
                return Err(BackupError::InvalidJson("duplicate setting key"));
            }
            self.skip_ws();
            if self.consume_char(',') {
                continue;
            }
            self.expect_char('}')?;
            break;
        }
        Ok(map)
    }
}

/// Pure FIPS 180-4 SHA-256 hex digest (zero external dependencies).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9).div_ceil(64) * 64);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut hex = String::with_capacity(64);
    for word in h {
        hex.push_str(&format!("{word:08x}"));
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn export_excludes_secrets_and_device_state_and_round_trips() {
        let cfg = "\
calendar_ics_url = \"https://secret.example/my.ics\"
monitor = \"DISPLAY2\"
autostart = \"on\"
material = \"glass\"
wave_shape = \"pulse_dots\"
";
        let json = export_json(cfg);
        assert!(!json.contains("secret.example"));
        assert!(!json.contains("DISPLAY2"));
        assert!(!json.contains("autostart"));

        let parsed = parse_and_verify(json.as_bytes()).expect("valid backup");
        assert_eq!(parsed.format_version, BACKUP_FORMAT_VERSION);
        assert_eq!(
            parsed.settings.get("material").map(String::as_str),
            Some("glass")
        );
        assert_eq!(
            parsed.settings.get("wave_shape").map(String::as_str),
            Some("pulse_dots")
        );
    }

    #[test]
    fn session_settings_survive_backup_roundtrip() {
        let source = "claude_sessions = \"on\"\ncodex_sessions = \"off\"\n";
        let backup = parse_and_verify(export_json(source).as_bytes()).unwrap();
        let restored = apply_merge("codex_sessions = \"on\"\n", &backup);
        assert_eq!(
            config::read_value(&restored, "claude_sessions").as_deref(),
            Some("on")
        );
        assert_eq!(
            config::read_value(&restored, "codex_sessions").as_deref(),
            Some("off")
        );
    }

    #[test]
    fn liquid_look_survives_backup_roundtrip() {
        use crate::{
            layout::{LiquidLook, Material},
            settings::Settings,
        };

        let backup = parse_and_verify(export_json("liquid_look = \"vivid\"\n").as_bytes()).unwrap();
        assert_eq!(
            backup.settings.get("liquid_look").map(String::as_str),
            Some("vivid")
        );
        let restored = apply_merge("material = \"glass\"\nliquid_look = \"clear\"\n", &backup);
        let appearance = Settings::read(&restored).appearance;
        assert_eq!(appearance.liquid_look(), LiquidLook::Vivid);
        assert_eq!(appearance.material(), Material::Glass);
    }

    #[test]
    fn liquid_material_survives_backup_roundtrip() {
        let backup = parse_and_verify(export_json("material = \"liquid\"\n").as_bytes()).unwrap();
        assert_eq!(
            backup.settings.get("material").map(String::as_str),
            Some("liquid")
        );
        let restored = apply_merge("material = \"black\"\n", &backup);
        assert_eq!(
            config::read_material(&restored),
            Some(crate::layout::Material::Liquid)
        );
    }

    #[test]
    fn album_artwork_color_survives_backup_roundtrip() {
        let old_backup =
            parse_and_verify(export_json("sound_wave = \"off\"\n").as_bytes()).unwrap();
        assert!(!old_backup.settings.contains_key("album_artwork_color"));

        for (value, previous) in [("on", "off"), ("off", "on")] {
            let config = config::write_value("", "album_artwork_color", value);
            let backup = parse_and_verify(export_json(&config).as_bytes()).unwrap();
            assert_eq!(
                backup
                    .settings
                    .get("album_artwork_color")
                    .map(String::as_str),
                Some(value)
            );

            let current = config::write_value("", "album_artwork_color", previous);
            let restored = apply_merge(&current, &backup);
            assert_eq!(
                config::read_value(&restored, "album_artwork_color").as_deref(),
                Some(value)
            );
            let restored_old = apply_merge(&restored, &old_backup);
            assert_eq!(
                config::read_value(&restored_old, "album_artwork_color").as_deref(),
                Some(value)
            );
            assert_eq!(
                config::read_value(&restored_old, "sound_wave").as_deref(),
                Some("off")
            );
        }
    }

    #[test]
    fn a_backup_carries_the_update_preference_but_not_the_update_history() {
        let config = "update_check = \"off\"\nupdate_last_check = \"1700000000\"\n\
                      update_notified = \"1.2.3\"\n";
        let backup = parse_and_verify(export_json(config).as_bytes()).unwrap();
        assert_eq!(backup.settings.keys().collect::<Vec<_>>(), ["update_check"]);
        let restored = apply_merge("", &backup);
        assert_eq!(
            config::read_value(&restored, "update_check").as_deref(),
            Some("off")
        );
    }

    #[test]
    fn parse_rejects_tampered_future_and_oversized_backups() {
        let json = export_json("material = \"glass\"\n");
        let tampered = json.replace("glass", "black");
        assert_eq!(
            parse_and_verify(tampered.as_bytes()),
            Err(BackupError::IntegrityMismatch)
        );

        let future = "{\"format_version\":99,\"sha256\":\"0\",\"settings\":{}}";
        assert_eq!(
            parse_and_verify(future.as_bytes()),
            Err(BackupError::UnsupportedFutureVersion(99))
        );

        let huge = vec![b' '; MAX_BACKUP_BYTES + 1];
        assert_eq!(
            parse_and_verify(&huge),
            Err(BackupError::Oversized(MAX_BACKUP_BYTES + 1))
        );
    }

    #[test]
    fn smart_merge_previews_diff_and_preserves_unmentioned_and_secret_keys() {
        let backup = parse_and_verify(
            export_json("material = \"glass\"\nwave_shape = \"classic_bars\"\n").as_bytes(),
        )
        .unwrap();
        let current = "\
# user comment
calendar_ics_url = \"https://private.example/cal.ics\"
material = \"black\"
visible_idle = \"on\"
";
        let preview = preview_merge(current, &backup);
        assert_eq!(preview.added_count(), 1);
        assert_eq!(preview.changed_count(), 1);
        assert_eq!(preview.unchanged_count(), 0);

        let merged = apply_merge(current, &backup);
        assert_eq!(
            config::read_value(&merged, "calendar_ics_url").as_deref(),
            Some("https://private.example/cal.ics")
        );
        assert_eq!(
            config::read_value(&merged, "visible_idle").as_deref(),
            Some("on")
        );
        assert_eq!(
            config::read_value(&merged, "material").as_deref(),
            Some("glass")
        );
        assert_eq!(
            config::read_value(&merged, "wave_shape").as_deref(),
            Some("classic_bars")
        );
        assert!(merged.contains("# user comment"));
    }

    #[test]
    fn suggested_filename_and_ownership_invariants() {
        assert_eq!(
            suggested_filename(2026, 11, 30, 9, 5),
            "islora-settings-2026-11-30-0905.json"
        );
        assert!(all_portable_keys_owned());
    }

    #[test]
    fn parse_rejects_control_chars_and_toml_injection_even_with_valid_sha256() {
        let mut malicious = BTreeMap::new();
        malicious.insert(
            "material".to_owned(),
            "black\"\ncalendar_ics_url = \"https://evil.test".to_owned(),
        );
        let canonical = canonical_settings_json(&malicious);
        let digest = sha256_hex(canonical.as_bytes());
        let json =
            format!("{{\"format_version\":1,\"sha256\":\"{digest}\",\"settings\":{canonical}}}");
        assert_eq!(
            parse_and_verify(json.as_bytes()),
            Err(BackupError::InvalidValue("material".to_owned()))
        );
    }

    /// A setting left out of this list would be lost without a word when a backup is restored.
    #[test]
    fn a_backup_carries_every_setting_but_the_ones_kept_on_this_computer() {
        for feature in crate::settings::Feature::ALL {
            for key in feature.keys() {
                let stays = matches!(*key, "monitor" | "autostart");
                assert_eq!(PORTABLE_KEYS.contains(key), !stays, "{key}");
            }
        }
    }
}
