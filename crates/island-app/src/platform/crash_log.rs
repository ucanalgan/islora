//! Panic hook that writes a small, privacy-safe crash record without
//! disclosing URLs, user profile paths, or configuration values.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_MESSAGE_CHARS: usize = 256;
const MAX_LOG_BYTES: u64 = 32 * 1024;

pub fn install() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_owned();
        let location = info
            .location()
            .map(|loc| format!("{}:{}:{}", basename(loc.file()), loc.line(), loc.column()))
            .unwrap_or_else(|| "unknown".to_owned());
        let raw_message = info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
            .unwrap_or("panic");
        let record =
            format_panic_record(env!("CARGO_PKG_VERSION"), &thread, &location, raw_message);
        let _ = append_record(&record);
        previous(info);
    }));
}

fn log_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| Some(std::env::temp_dir()))?;
    Some(base.join("Islora").join("crash.log"))
}

fn append_record(record: &str) -> std::io::Result<()> {
    let Some(path) = log_path() else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let truncate = fs::metadata(&path)
        .map(|meta| meta.len() >= MAX_LOG_BYTES)
        .unwrap_or(false);
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(!truncate)
        .truncate(truncate)
        .open(path)?;
    file.write_all(record.as_bytes())?;
    file.write_all(b"\n")
}

fn basename(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

pub fn format_panic_record(version: &str, thread: &str, location: &str, message: &str) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let clean = redact_sensitive(message);
    let truncated: String = clean.chars().take(MAX_MESSAGE_CHARS).collect();
    format!(
        "ts={ts} version={version} thread={} location={location} message={truncated}",
        redact_sensitive(thread)
    )
}

pub fn redact_sensitive(input: &str) -> String {
    let mut text = input.to_owned();
    for env_key in ["USERPROFILE", "USERNAME"] {
        if let Ok(secret) = std::env::var(env_key)
            && !secret.is_empty()
        {
            text = replace_case_insensitive(&text, &secret, "[redacted]");
        }
    }
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        let lower = word.to_ascii_lowercase();
        if lower.contains("http://")
            || lower.contains("https://")
            || lower.contains("file://")
            || lower.contains("webcal://")
        {
            out.push_str("[redacted-url]");
        } else if lower.contains(":\\users\\") || lower.contains(":/users/") {
            out.push_str("[redacted-path]");
        } else {
            out.push_str(word);
        }
    }
    out
}

fn replace_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    let lower_hay = haystack.to_ascii_lowercase();
    let lower_needle = needle.to_ascii_lowercase();
    if lower_needle.is_empty() {
        return haystack.to_owned();
    }
    let mut out = String::with_capacity(haystack.len());
    let mut cursor = 0;
    while let Some(pos) = lower_hay[cursor..].find(&lower_needle) {
        let end = cursor + pos;
        out.push_str(&haystack[cursor..end]);
        out.push_str(replacement);
        cursor = end + lower_needle.len();
    }
    out.push_str(&haystack[cursor..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_strips_urls_and_user_paths() {
        let input = "failed reading C:\\Users\\Alice\\AppData\\Roaming\\Islora\\config.toml from https://calendar.example/secret.ics and webcal://cal.example/tok";
        let clean = redact_sensitive(input);
        assert!(!clean.contains("Alice"));
        assert!(!clean.contains("secret.ics"));
        assert!(!clean.contains("cal.example"));
        assert!(clean.contains("[redacted-path]"));
        assert!(clean.contains("[redacted-url]"));
    }

    #[test]
    fn format_panic_record_is_bounded_and_privacy_safe() {
        let long = "x".repeat(500);
        let record = format_panic_record("0.6.0", "main", "app.rs:42:5", &long);
        assert!(record.contains("version=0.6.0"));
        assert!(record.contains("location=app.rs:42:5"));
        assert!(record.len() < 400);
    }
}
