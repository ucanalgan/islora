//! Pair one phone browser with an explicitly opened local receive session.

use crate::activity::Millis;
use crate::http::{Method, Request, html_page};
use crate::i18n::tf;
use crate::settings::Language;

pub const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024 * 1024;
pub const MAX_SESSION_BYTES: u64 = 200 * 1024 * 1024 * 1024;
pub const MAX_FILES: usize = 1000;
/// How long the code waits for a phone to be allowed.
pub const CODE_WAIT_MS: Millis = 10 * 60_000;
/// How long the session stays for more once everything chosen has come.
pub const REST_MS: Millis = 2 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Waiting,
    Pending,
    Connected,
}

/// What the phone says of the files it has yet to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// None, and the session can close.
    Done,
    /// None for now.
    Rest,
    /// The user is choosing some.
    More,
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
    Next(Next),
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
            (Some("done"), Method::Post, Status::Connected) => Reply::Next(Next::Done),
            (Some("rest"), Method::Post, Status::Connected) => Reply::Next(Next::Rest),
            (Some("more"), Method::Post, Status::Connected) => Reply::Next(Next::More),
            (Some("status"), _, Status::Pending | Status::Connected)
            | (Some("upload" | "receive.js" | "done" | "rest" | "more"), _, Status::Connected) => {
                Reply::MethodNotAllowed
            }
            _ => Reply::NotFound,
        }
    }
}

pub fn title(lang: Language) -> &'static str {
    tf(lang, "Receive from phone", "Telefondan al")
}

/// How many files have come, if any.
pub fn received(lang: Language, count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some(tf(lang, "1 file received", "1 dosya alındı").into()),
        _ => Some(format!(
            "{count} {}",
            tf(lang, "files received", "dosya alındı")
        )),
    }
}

pub fn page(lang: Language, reply: &Reply) -> Option<String> {
    let (heading, message, action) = match reply {
        Reply::Page => (
            tf(lang, "Send to your computer", "Bilgisayarına gönder"),
            tf(
                lang,
                "Photos and files go straight to your computer over this Wi-Fi.",
                "Fotoğraf ve dosyaların bu Wi-Fi üzerinden doğrudan bilgisayarına gider.",
            ),
            format!(
                "<form method=\"post\"><button class=\"main\" type=\"submit\">{}</button></form>\
<p class=\"hint\">{}</p>",
                tf(lang, "Connect", "Bağlan"),
                tf(
                    lang,
                    "Your computer will ask you to approve this phone.",
                    "Bilgisayarın bu telefonu onaylamanı isteyecek.",
                )
            ),
        ),
        Reply::Busy => (
            tf(lang, "Already in use", "Oturum kullanımda"),
            tf(
                lang,
                "To connect again, start a new session on your computer and scan the new code.",
                "Yeniden bağlanmak için bilgisayarında yeni oturum başlat ve yeni kodu okut.",
            ),
            String::new(),
        ),
        Reply::Pending => (
            tf(lang, "Approve on your computer", "Bilgisayarında onayla"),
            tf(
                lang,
                "Press Approve on the island at the top of your screen. This page goes on by itself.",
                "Ekranının üstündeki adada Onayla\u{2019}ya bas. Bu sayfa kendiliğinden devam eder.",
            ),
            format!(
                "<div class=\"spinner\" role=\"img\" aria-label=\"{}\"></div>\
<a class=\"quiet\" href=\"\">{}</a>",
                tf(lang, "Waiting", "Bekleniyor"),
                tf(lang, "Check now", "Şimdi kontrol et")
            ),
        ),
        Reply::Connected => (
            tf(lang, "What do you want to send?", "Ne göndermek istersin?"),
            tf(
                lang,
                "You can choose several at once and add more.",
                "Birden çok seçebilir, sonra yenilerini ekleyebilirsin.",
            ),
            upload_form(lang),
        ),
        _ => return None,
    };
    let badge = if *reply == Reply::Connected {
        format!(
            "<p class=\"badge\">{}</p>",
            tf(lang, "Connected", "Bağlandı")
        )
    } else {
        String::new()
    };
    Some(html_page(
        heading,
        &format!("<style>{STYLE}</style><p>{message}</p>{badge}{action}"),
        lang,
    ))
}

/// On top of the style that every page of Islora has.
const STYLE: &str = "\
body{-webkit-text-size-adjust:100%}main{padding-bottom:210px}[hidden]{display:none!important}h1{font-size:26px;line-height:1.2}\
button,.pick{font:inherit;-webkit-tap-highlight-color:transparent;cursor:pointer}\
.main{width:100%;min-height:54px;border:0;border-radius:16px;background:#2fbf71;color:#04170c;font-size:17px;font-weight:600}\
.main:disabled{background:#232327;color:#8b8b93;cursor:default}\
.hint{margin:14px 0 0;text-align:center;font-size:14px}\
.quiet{display:block;text-align:center;background:none;color:#f2f2f4;border:1px solid #33333a}\
.badge{display:inline-flex;align-items:center;gap:8px;margin:0 0 20px;padding:6px 12px;border-radius:999px;background:#10271b;color:#6fe0a3;font-size:14px}\
.badge:before{content:'';width:8px;height:8px;border-radius:50%;background:#2fbf71}\
.spinner{width:44px;height:44px;margin:24px auto 36px;border-radius:50%;border:4px solid #26262b;border-top-color:#2fbf71;animation:turn 1s linear infinite}\
@keyframes turn{to{transform:rotate(360deg)}}\
.picks{display:grid;grid-template-columns:1fr 1fr;gap:12px;margin-bottom:20px}\
.pick{position:relative;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:10px;min-height:112px;padding:12px;box-sizing:border-box;border-radius:18px;background:#18181b;border:1px solid #2a2a30;font-weight:600;text-align:center}\
.pick svg{width:30px;height:30px;fill:none;stroke:#2fbf71;stroke-width:1.8;stroke-linecap:round;stroke-linejoin:round}\
.pick input{position:absolute;inset:0;width:100%;height:100%;opacity:0;cursor:pointer}\
.pick:active{background:#202024}.pick:focus-within,button:focus-visible{outline:3px solid #6fe0a3;outline-offset:2px}\
.busy .pick{opacity:.45}\
.thumb{flex:none;display:flex;align-items:center;justify-content:center;width:46px;height:46px;border-radius:10px;background:#232327;color:#9a9aa2;font-size:11px;font-weight:600;object-fit:cover;overflow:hidden}\
li span{display:block}li.done span{color:#6fe0a3}li.failed span{color:#ff9a8f}\
progress{display:none;width:100%;height:5px;margin-top:7px;border:0;border-radius:3px;overflow:hidden;appearance:none;-webkit-appearance:none;background:#2a2a30}\
progress::-webkit-progress-bar{background:#2a2a30}progress::-webkit-progress-value{background:#2fbf71}progress::-moz-progress-bar{background:#2fbf71}\
li.sending progress{display:block}\
.drop{flex:none;width:44px;height:44px;border:0;border-radius:50%;background:none;color:#9a9aa2;font-size:24px;line-height:1}\
.sending .drop,.done .drop,.busy .drop{display:none}\
.bar{position:fixed;left:0;right:0;bottom:0;padding:12px 20px calc(12px + env(safe-area-inset-bottom));background:#0b0b0d;border-top:1px solid #222}\
.bar>*{max-width:520px;margin-left:auto;margin-right:auto}.bar .main{display:block}\
#done{width:100%;min-height:48px;margin-top:10px;border-radius:16px;font-weight:600}\
#summary{margin:0 auto 10px;text-align:center;font-size:15px;color:#f2f2f4}#summary:empty{margin:0}\
@media(prefers-reduced-motion:reduce){.spinner{animation-duration:4s}}";

fn upload_form(lang: Language) -> String {
    let photos = tf(lang, "Photos and videos", "Fotoğraf ve video");
    let files = tf(lang, "Files", "Dosya");
    let labels = [
        ("send", tf(lang, "Send", "Gönder")),
        ("send-one", tf(lang, "Send 1 file", "1 dosyayı gönder")),
        ("send-many", tf(lang, "Send # files", "# dosyayı gönder")),
        ("sending", tf(lang, "Sending", "Gönderiliyor")),
        ("progress", tf(lang, "Sending # of #", "#/# gönderiliyor")),
        ("saved", tf(lang, "Saved", "Kaydedildi")),
        ("saved-as", tf(lang, "Saved as", "Kaydedilen ad:")),
        ("sent-one", tf(lang, "1 file sent", "1 dosya gönderildi")),
        ("sent-many", tf(lang, "# files sent", "# dosya gönderildi")),
        (
            "failed-one",
            tf(lang, "1 file could not be sent", "1 dosya gönderilemedi"),
        ),
        (
            "failed-many",
            tf(lang, "# files could not be sent", "# dosya gönderilemedi"),
        ),
        (
            "failed",
            tf(
                lang,
                "Not sent. Check the connection and try again.",
                "Gönderilemedi. Bağlantıyı kontrol edip yeniden dene.",
            ),
        ),
        (
            "too-large",
            tf(
                lang,
                "Too large. A file can have up to 100 GiB.",
                "Çok büyük. Bir dosya en çok 100 GiB olabilir.",
            ),
        ),
        ("retry", tf(lang, "Try again", "Yeniden dene")),
        ("remove", tf(lang, "Remove", "Kaldır")),
        ("closed", tf(lang, "All done", "Tamamlandı")),
        (
            "closed-hint",
            tf(
                lang,
                "The connection is closed. You can close this page.",
                "Bağlantı kapandı. Bu sayfayı kapatabilirsin.",
            ),
        ),
    ]
    .map(|(name, text)| format!(" data-{name}=\"{text}\""))
    .concat();
    let send = tf(lang, "Send", "Gönder");
    let done = tf(lang, "Done", "Bitti");
    format!(
        r#"<form id="upload"{labels} data-max-bytes="{MAX_FILE_BYTES}" data-rest-ms="{REST_MS}"><div class="picks">
<label class="pick"><svg viewBox="0 0 24 24" aria-hidden="true"><rect x="3" y="4" width="18" height="16" rx="3"/><circle cx="8.5" cy="9.5" r="1.5"/><path d="M3.5 17l5-4.5 3.5 3 3.5-4 5 5"/></svg>{photos}<input type="file" accept="image/*,video/*" multiple></label>
<label class="pick"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 3h8l5 5v11a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z"/><path d="M14 3v5h5"/></svg>{files}<input type="file" multiple></label>
</div><ul id="list"></ul><div class="bar"><p id="summary" role="status"></p><button class="main" disabled>{send}</button><button type="button" class="quiet" id="done" hidden>{done}</button></div></form><script src="receive.js" defer></script>"#
    )
}

/// How much a request says will follow its head.
pub fn content_length(head: &str) -> Option<u64> {
    number(head, "content-length")
}

/// The size of a file the phone only asks about, before it sends a large one.
pub fn asked_size(head: &str) -> Option<u64> {
    number(head, "x-islora-size")
}

fn number(head: &str, name: &str) -> Option<u64> {
    head.split("\r\n")
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .find(|(header, _)| header.eq_ignore_ascii_case(name))
        .and_then(|(_, value)| value.trim().parse().ok())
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
    fn the_pages_have_every_label_in_both_languages() {
        for (lang, connect, several) in [
            (Language::English, ">Connect<", "Send # files"),
            (
                Language::Turkish,
                ">Ba\u{11f}lan<",
                "# dosyay\u{131} g\u{f6}nder",
            ),
        ] {
            assert!(page(lang, &Reply::Page).unwrap().contains(connect));
            assert!(page(lang, &Reply::Pending).unwrap().contains("spinner"));
            assert!(page(lang, &Reply::Busy).is_some());
            let form = page(lang, &Reply::Connected).unwrap();
            assert!(form.contains(several));
            assert_eq!(form.matches(" multiple>").count(), 2);
            assert_eq!(page(lang, &Reply::Upload), None);
        }
    }

    /// Writes the pages a phone sees to the folder in `ISLORA_PAGES`.
    #[test]
    #[ignore = "writes pages"]
    fn phone_pages() {
        let Some(folder) = std::env::var_os("ISLORA_PAGES").map(std::path::PathBuf::from) else {
            return;
        };
        for lang in [Language::English, Language::Turkish] {
            for (name, reply) in [
                ("start", Reply::Page),
                ("busy", Reply::Busy),
                ("pending", Reply::Pending),
                ("connected", Reply::Connected),
            ] {
                let file = folder.join(format!("{name}-{}.html", lang.setting()));
                std::fs::write(file, page(lang, &reply).unwrap()).unwrap();
            }
        }
    }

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

    #[test]
    fn the_page_names_the_largest_file() {
        let limit = format!("{} GiB", MAX_FILE_BYTES >> 30);
        for lang in [Language::English, Language::Turkish] {
            assert!(page(lang, &Reply::Connected).unwrap().contains(&limit));
        }
    }

    #[test]
    fn a_question_about_a_file_is_told_from_the_file() {
        let head = "POST /upload HTTP/1.1\r\nContent-Length: 0\r\nX-Islora-Size: 42\r\n\r\n";
        assert_eq!(asked_size(head), Some(42));
        assert_eq!(content_length(head), Some(0));
        assert_eq!(
            asked_size("POST /upload HTTP/1.1\r\nContent-Length: 42\r\n"),
            None
        );
    }

    #[test]
    fn only_the_allowed_phone_can_say_what_comes_next() {
        let mut pairing = Pairing::new("invite".into(), "private".into());
        pairing.reply(&parse_request("POST /invite HTTP/1.1").unwrap());
        let done = parse_request("POST /private/done HTTP/1.1").unwrap();
        assert_eq!(pairing.reply(&done), Reply::NotFound);
        pairing.approve();
        for (path, next) in [
            ("done", Next::Done),
            ("rest", Next::Rest),
            ("more", Next::More),
        ] {
            let mut ask = |line: String| pairing.reply(&parse_request(&line).unwrap());
            assert_eq!(
                ask(format!("POST /private/{path} HTTP/1.1")),
                Reply::Next(next)
            );
            assert_eq!(
                ask(format!("GET /private/{path} HTTP/1.1")),
                Reply::MethodNotAllowed
            );
            assert_eq!(ask(format!("POST /other/{path} HTTP/1.1")), Reply::NotFound);
        }
    }
}
