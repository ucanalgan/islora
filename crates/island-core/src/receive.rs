//! Pair one phone browser with an explicitly opened local receive session.

use crate::http::{Method, Request, html_page};
use crate::i18n::tf;
use crate::settings::Language;

pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_SESSION_BYTES: u64 = 10 * 1024 * 1024 * 1024;
pub const MAX_FILES: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Waiting,
    Pending,
    Connected,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    Page,
    Busy,
    Redirect(String),
    Pending,
    Connected,
    Upload,
    Script,
    NotFound,
    MethodNotAllowed,
}

pub struct Pairing {
    invitation: String,
    browser: String,
    status: Status,
}

impl Pairing {
    pub fn new(invitation: String, browser: String) -> Self {
        Self {
            invitation: format!("/{invitation}"),
            browser: format!("/{browser}/"),
            status: Status::Waiting,
        }
    }

    pub fn status(&self) -> Status {
        self.status
    }

    pub fn approve(&mut self) {
        if self.status == Status::Pending {
            self.status = Status::Connected;
        }
    }

    pub fn reply(&mut self, request: &Request) -> Reply {
        if request.path == self.invitation {
            return match request.method {
                Method::Get | Method::Head if self.status == Status::Waiting => Reply::Page,
                Method::Post if self.status == Status::Waiting => {
                    self.status = Status::Pending;
                    Reply::Redirect(format!("{}status", self.browser))
                }
                Method::Get | Method::Head | Method::Post => Reply::Busy,
                Method::Other => Reply::MethodNotAllowed,
            };
        }
        match (
            request.path.strip_prefix(&self.browser),
            request.method,
            self.status,
        ) {
            (Some("status"), Method::Get | Method::Head, Status::Pending) => Reply::Pending,
            (Some("status"), Method::Get | Method::Head, Status::Connected) => Reply::Connected,
            (Some("receive.js"), Method::Get | Method::Head, Status::Connected) => Reply::Script,
            (Some("upload"), Method::Post, Status::Connected) => Reply::Upload,
            (Some("status"), _, Status::Pending | Status::Connected)
            | (Some("upload" | "receive.js"), _, Status::Connected) => Reply::MethodNotAllowed,
            _ => Reply::NotFound,
        }
    }
}

pub fn title(lang: Language) -> &'static str {
    tf(lang, "Receive from phone", "Telefondan al")
}

pub fn page(lang: Language, reply: &Reply) -> Option<String> {
    let (message, action) = match reply {
        Reply::Page => (
            tf(
                lang,
                "Request a connection, then approve it on your computer.",
                "Bağlantı isteği gönder, ardından bilgisayarında onayla.",
            ),
            format!(
                "<form method=\"post\"><button type=\"submit\">{}</button></form>",
                tf(lang, "Request connection", "Bağlantı iste")
            ),
        ),
        Reply::Busy => (
            tf(
                lang,
                "This session is already in use. To connect again, start a new session on your computer.",
                "Bu oturum kullanımda. Yeniden bağlanmak için bilgisayarında yeni oturum başlat.",
            ),
            String::new(),
        ),
        Reply::Pending => (
            tf(
                lang,
                "Approve the connection on your computer.",
                "Bağlantıyı bilgisayarında onayla.",
            ),
            format!(
                "<a href=\"\">{}</a>",
                tf(lang, "Check connection", "Bağlantıyı kontrol et")
            ),
        ),
        Reply::Connected => (
            tf(lang, "Phone connected.", "Telefon bağlandı."),
            upload_form(lang),
        ),
        _ => return None,
    };
    Some(html_page(
        title(lang),
        &format!("<p>{message}</p>{action}"),
        lang,
    ))
}

fn upload_form(lang: Language) -> String {
    let photos = tf(lang, "Choose photos", "Fotoğraf seç");
    let files = tf(lang, "Choose files", "Dosya seç");
    let send = tf(lang, "Send", "Gönder");
    let sending = tf(lang, "Sending", "Gönderiliyor");
    let saved = tf(lang, "Saved as", "Kaydedilen ad");
    let failed = tf(
        lang,
        "Upload failed. Check the connection and retry.",
        "Yükleme başarısız. Bağlantıyı kontrol edip yeniden dene.",
    );
    let too_large = tf(
        lang,
        "Each file can be up to 2 GiB.",
        "Her dosya en çok 2 GiB olabilir.",
    );
    let retry = tf(
        lang,
        "Retry failed files",
        "Başarısız dosyaları yeniden dene",
    );
    format!(
        r#"<form id="upload" data-sending="{sending}" data-saved="{saved}" data-failed="{failed}" data-too-large="{too_large}" data-retry="{retry}" data-send="{send}" data-max-bytes="{MAX_FILE_BYTES}">
<p><label>{photos}<br><input type="file" id="photos" accept="image/*" multiple></label></p>
<p><label>{files}<br><input type="file" id="files" multiple></label></p>
<button disabled>{send}</button>
</form><ul id="results" aria-live="polite"></ul><script src="receive.js" defer></script>"#
    )
}

/// Only accept a single explicit body length and a percent-encoded basename.
pub fn upload_metadata(head: &str) -> Option<(u64, String)> {
    let mut length = None;
    let mut name = None;
    for line in head
        .split("\r\n")
        .skip(1)
        .take_while(|line| !line.is_empty())
    {
        let (header, value) = line.split_once(':')?;
        let value = value.trim();
        if header.eq_ignore_ascii_case("content-length") {
            if length.is_some() || value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            length = Some(value.parse().ok()?);
        } else if header.eq_ignore_ascii_case("x-islora-filename") {
            if name.is_some() {
                return None;
            }
            name = Some(decode_name(value)?);
        } else if header.eq_ignore_ascii_case("transfer-encoding") {
            return None;
        }
    }
    Some((length?, name?))
}

fn decode_name(encoded: &str) -> Option<String> {
    let mut bytes = encoded.bytes();
    let mut decoded = Vec::with_capacity(encoded.len());
    while let Some(byte) = bytes.next() {
        decoded.push(if byte == b'%' {
            let high = (bytes.next()? as char).to_digit(16)?;
            let low = (bytes.next()? as char).to_digit(16)?;
            (high * 16 + low) as u8
        } else {
            byte
        });
    }
    let name = String::from_utf8(decoded).ok()?;
    let stem = name
        .split('.')
        .next()?
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.encode_utf16().count() > 255
        || name
            .chars()
            .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
        || device
    {
        return None;
    }
    Some(name)
}

pub fn numbered_name(name: &str, number: usize) -> String {
    let (stem, extension) = match name.rfind('.') {
        Some(index) if index > 0 && name[index..].encode_utf16().count() <= 48 => {
            name.split_at(index)
        }
        _ => (name, ""),
    };
    let suffix = format!(" ({number})");
    let mut remaining = 255 - extension.encode_utf16().count() - suffix.len();
    let stem: String = stem
        .chars()
        .take_while(|letter| {
            let Some(next) = remaining.checked_sub(letter.len_utf16()) else {
                return false;
            };
            remaining = next;
            true
        })
        .collect();
    format!("{stem}{suffix}{extension}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::parse_request;

    #[test]
    fn only_one_browser_can_claim_the_session_and_desktop_must_approve_it() {
        let mut pairing = Pairing::new("invite".into(), "private".into());
        let mut request = |line| pairing.reply(&parse_request(line).unwrap());
        assert_eq!(request("GET /invite HTTP/1.1"), Reply::Page);
        assert_eq!(request("HEAD /invite HTTP/1.1"), Reply::Page);
        assert_eq!(request("GET /private/status HTTP/1.1"), Reply::NotFound);
        assert_eq!(
            request("POST /invite HTTP/1.1"),
            Reply::Redirect("/private/status".into())
        );
        assert_eq!(request("POST /invite HTTP/1.1"), Reply::Busy);
        assert_eq!(request("GET /invite HTTP/1.1"), Reply::Busy);
        assert_eq!(request("GET /private/status HTTP/1.1"), Reply::Pending);
        assert_eq!(request("POST /private/upload HTTP/1.1"), Reply::NotFound);
        pairing.approve();
        let mut request = |line| pairing.reply(&parse_request(line).unwrap());
        assert_eq!(request("GET /private/status HTTP/1.1"), Reply::Connected);
        assert_eq!(request("GET /invite/status HTTP/1.1"), Reply::NotFound);
        assert_eq!(
            request("POST /private/status HTTP/1.1"),
            Reply::MethodNotAllowed
        );
        assert_eq!(request("POST /private/upload HTTP/1.1"), Reply::Upload);
    }

    #[test]
    fn upload_headers_keep_unicode_and_reject_ambiguous_lengths_and_unsafe_names() {
        let parse =
            |headers: &str| upload_metadata(&format!("POST /upload HTTP/1.1\r\n{headers}\r\n"));
        assert_eq!(
            parse("Content-Length: 0\r\nX-Islora-Filename: foto%C4%9Fraf.jpg"),
            Some((0, "fotoğraf.jpg".into()))
        );
        assert!(parse("Content-Length: 2\r\nContent-Length: 2\r\nX-Islora-Filename: x").is_none());
        assert!(
            parse("Content-Length: 2\r\nTransfer-Encoding: chunked\r\nX-Islora-Filename: x")
                .is_none()
        );
        for name in [
            "..%2Ffile",
            "C%3Afile",
            "v%3Astream",
            "dir%5Cfile",
            "CON.txt",
            "COM%C2%B2.jpg",
            "%FF",
            "x.",
        ] {
            assert!(
                parse(&format!("Content-Length: 1\r\nX-Islora-Filename: {name}")).is_none(),
                "{name}"
            );
        }
        assert_eq!(numbered_name("fotoğraf.jpg", 2), "fotoğraf (2).jpg");
        assert_eq!(numbered_name(".hidden", 2), ".hidden (2)");
        assert!(
            numbered_name(&format!("{}.png", "😀".repeat(125)), 12)
                .encode_utf16()
                .count()
                <= 255
        );
    }
}
