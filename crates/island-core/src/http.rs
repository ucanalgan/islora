//! The little web server a phone downloads from: reading its requests and
//! writing its answers. The sockets live in the app; everything that decides
//! what to answer is here, where it can be tested.
//!
//! Every address starts with a one-time token, so nobody else on the network
//! can guess their way to the files.

use std::fmt::Write;

use crate::files::{extension, format_size};
use crate::settings::Language;

/// The longest request head accepted. Phones send well under 2 KB.
pub const MAX_HEAD: usize = 8 * 1024;

pub const PAGE_HEADERS: [(&str, &str); 3] = [
    (
        "Content-Security-Policy",
        "default-src 'none'; style-src 'unsafe-inline'",
    ),
    ("Referrer-Policy", "no-referrer"),
    ("X-Content-Type-Options", "nosniff"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Head,
    Post,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    pub path: String,
    /// The raw value of a `Range` header, if there was one.
    pub range: Option<String>,
    pub if_range: Option<String>,
}

/// Reads the head of a request, up to the blank line.
pub fn parse_request(head: &str) -> Option<Request> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = match first.next()? {
        "GET" => Method::Get,
        "HEAD" => Method::Head,
        "POST" => Method::Post,
        _ => Method::Other,
    };
    let path = first.next()?.to_owned();
    if !first.next()?.starts_with("HTTP/1.") {
        return None;
    }
    let mut range = None;
    let mut if_range = None;
    for line in lines.take_while(|line| !line.is_empty()) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if name.eq_ignore_ascii_case("range") && range.is_none() {
            range = Some(value.trim().to_owned());
        } else if name.eq_ignore_ascii_case("if-range") && if_range.is_none() {
            if_range = Some(value.trim().to_owned());
        }
    }
    Some(Request {
        method,
        path,
        range,
        if_range,
    })
}

/// Where a request goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// The page listing what is offered.
    Page,
    /// One of the files, by its place in the list.
    File(usize),
    All,
    NotFound,
}

/// Files live at `/{token}/{index}/{name}`. The name is only there so that a
/// browser that ignores the download header still saves under the right name.
pub fn route(path: &str, token: &str, files: usize) -> Route {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let mut parts = path.strip_prefix('/').unwrap_or(path).split('/');
    if parts.next() != Some(token) {
        return Route::NotFound;
    }
    match parts.next() {
        None | Some("") => Route::Page,
        Some("all") if files > 1 => Route::All,
        Some(index) => match index.parse::<usize>() {
            Ok(index) if index < files => Route::File(index),
            _ => Route::NotFound,
        },
    }
}

pub fn etag(size: u64, modified: u64) -> String {
    format!("\"{size:x}-{modified:x}\"")
}

pub fn resumable<'a>(
    range: Option<&'a str>,
    if_range: Option<&str>,
    etag: &str,
) -> Option<&'a str> {
    match if_range {
        Some(value) if value != etag => None,
        _ => range,
    }
}

/// Part of a file asked for, as the first and last byte, both included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    Whole,
    Part {
        first: u64,
        last: u64,
    },
    /// Starts past the end, which gets 416.
    Unsatisfiable,
}

/// Reads a single range such as `bytes=0-1023`, `bytes=500-` or `bytes=-500`.
/// Several ranges at once are rare, and answering with the whole file is
/// allowed, so those get the whole file.
pub fn parse_range(value: Option<&str>, size: u64) -> Span {
    let Some(spec) = value.and_then(|value| value.trim().strip_prefix("bytes=")) else {
        return Span::Whole;
    };
    if spec.contains(',') {
        return Span::Whole;
    }
    let Some((start, end)) = spec.split_once('-') else {
        return Span::Whole;
    };
    let (start, end) = (start.trim(), end.trim());
    let span = match (start.parse::<u64>(), end.parse::<u64>()) {
        (Ok(first), Ok(last)) if first <= last => Some((first, last.min(size.saturating_sub(1)))),
        (Ok(first), Err(_)) if end.is_empty() => Some((first, size.saturating_sub(1))),
        (Err(_), Ok(suffix)) if start.is_empty() && suffix > 0 => {
            Some((size.saturating_sub(suffix), size.saturating_sub(1)))
        }
        _ => None,
    };
    match span {
        Some((first, _)) if first >= size => Span::Unsatisfiable,
        Some((first, last)) => Span::Part { first, last },
        None => Span::Whole,
    }
}

/// Encodes a name for a URL path or the `filename*` of a download header.
pub fn percent_encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

/// Tells the browser to save the file under its own name. The plain name is a
/// fallback for old browsers, with anything unusual replaced.
pub fn content_disposition(name: &str) -> String {
    let fallback: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_graphic() && character != '"' && character != '\\'
                || character == ' '
            {
                character
            } else {
                '_'
            }
        })
        .collect();
    format!(
        "attachment; filename=\"{fallback}\"; filename*=UTF-8''{}",
        percent_encode(name)
    )
}

pub fn content_type(name: &str) -> &'static str {
    match extension(name).as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn escape_html(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

pub struct Offered {
    pub name: String,
    pub size: u64,
    pub is_folder: bool,
}

/// The page the phone opens: each file with a button that downloads it.
pub fn page(token: &str, files: &[Offered], lang: Language) -> String {
    let (download, download_all, detail) = match lang {
        Language::English => (
            "Download",
            "Download all (ZIP)",
            "Islora is sending from this computer. The link is only available on this network for a short time.",
        ),
        Language::Turkish => (
            "\u{130}ndir",
            "T\u{fc}m\u{fc}n\u{fc} indir (ZIP)",
            "Islora bu bilgisayardan g\u{f6}nderiyor. Ba\u{11f}lant\u{131} yaln\u{131}zca bu a\u{11f}da ve k\u{131}sa bir s\u{fc}re a\u{e7}\u{131}k.",
        ),
    };
    let mut body = format!("<p>{detail}</p>");
    if files.len() > 1 {
        let total = files
            .iter()
            .map(|file| file.size)
            .fold(0, u64::saturating_add);
        let total = format_size(total, lang);
        let _ = write!(
            body,
            "<a class=\"all\" href=\"/{token}/all/Islora.zip\" download>{download_all}<span>{total}</span></a>"
        );
    }
    body.push_str("<ul>");
    for (index, file) in files.iter().enumerate() {
        let size = format_size(file.size, lang);
        let name = percent_encode(&file.name);
        let suffix = if file.is_folder { ".zip" } else { "" };
        let _ = write!(
            body,
            "<li><div><b>{}</b><span>{size}</span></div><a href=\"/{token}/{index}/{name}{suffix}\" download>{download}</a></li>",
            escape_html(&file.name),
        );
    }
    body.push_str("</ul>");
    let title = match (lang, files) {
        (Language::English, [only]) if only.is_folder => "Folder ready",
        (Language::English, [_]) => "File ready",
        (Language::English, _) => "Files ready",
        (Language::Turkish, [only]) if only.is_folder => "Klas\u{f6}r haz\u{131}r",
        (Language::Turkish, [_]) => "Dosya haz\u{131}r",
        (Language::Turkish, _) => "Dosyalar haz\u{131}r",
    };
    html_page(title, &body, lang)
}

pub fn gone_page(name: &str, lang: Language) -> String {
    let (title, detail) = match lang {
        Language::English => (
            "File unavailable",
            "is no longer available or cannot be read. Send it again.",
        ),
        Language::Turkish => (
            "Dosyaya ula\u{15f}\u{131}lam\u{131}yor",
            "art\u{131}k yerinde de\u{11f}il veya okunam\u{131}yor. Yeniden g\u{f6}nderin.",
        ),
    };
    let body = format!("<p>{} {detail}</p>", escape_html(name));
    html_page(title, &body, lang)
}

pub(crate) fn html_page(title: &str, body: &str, lang: Language) -> String {
    let language = lang.setting();
    format!(
        "<!doctype html><html lang=\"{language}\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>Islora</title><style>\
body{{margin:0;font:16px/1.4 system-ui,sans-serif;background:#0b0b0d;color:#f2f2f4}}\
main{{max-width:520px;margin:0 auto;padding:32px 20px}}\
h1{{font-size:22px;margin:0 0 4px}}p{{margin:0 0 24px;color:#9a9aa2}}\
ul{{list-style:none;margin:0;padding:0}}\
li{{display:flex;align-items:center;gap:12px;padding:14px 0;border-top:1px solid #222}}\
li div{{flex:1;min-width:0}}b{{display:block;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}}\
span{{color:#9a9aa2;font-size:14px}}\
a{{background:#2fbf71;color:#04170c;font-weight:600;text-decoration:none;padding:10px 18px;border-radius:999px}}\
.all{{display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:4px 12px;margin-bottom:14px}}\
.all span{{color:inherit}}\
</style></head><body><main><h1>{title}</h1>{body}</main></body></html>"
    )
}

/// The first lines of an answer, up to and including the blank line.
pub fn response_head(status: u16, headers: &[(&str, String)]) -> String {
    let reason = match status {
        200 => "OK",
        201 => "Created",
        206 => "Partial Content",
        303 => "See Other",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        410 => "Gone",
        413 => "Content Too Large",
        416 => "Range Not Satisfiable",
        500 => "Internal Server Error",
        _ => "Error",
    };
    let mut head = format!("HTTP/1.1 {status} {reason}\r\n");
    for (name, value) in headers {
        let value = value.replace(['\r', '\n'], "");
        let _ = write!(head, "{name}: {value}\r\n");
    }
    head.push_str("Connection: close\r\nCache-Control: no-store\r\n\r\n");
    head
}

/// A token for the address, from random bytes: 20 letters and digits, about
/// 100 bits, which nobody guesses within the few minutes it lives.
pub fn token(random: &[u8; 13]) -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut bits = 0_u32;
    let mut held = 0;
    let mut token = String::with_capacity(20);
    for &byte in random {
        bits = (bits << 8) | u32::from(byte);
        held += 8;
        while held >= 5 && token.len() < 20 {
            held -= 5;
            token.push(ALPHABET[((bits >> held) & 31) as usize] as char);
        }
    }
    token
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_follow_language() {
        let files = [
            Offered {
                name: "a.txt".into(),
                size: 1,
                is_folder: false,
            },
            Offered {
                name: "b.txt".into(),
                size: 2048,
                is_folder: false,
            },
        ];
        for (lang, single, multiple, button, detail, small_size, large_size) in [
            (
                Language::English,
                "File ready",
                "Files ready",
                "Download",
                "Islora is sending from this computer. The link is only available on this network for a short time.",
                "1 B",
                "2.0 KB",
            ),
            (
                Language::Turkish,
                "Dosya haz\u{131}r",
                "Dosyalar haz\u{131}r",
                "\u{130}ndir",
                "Islora bu bilgisayardan g\u{f6}nderiyor. Ba\u{11f}lant\u{131} yaln\u{131}zca bu a\u{11f}da ve k\u{131}sa bir s\u{fc}re a\u{e7}\u{131}k.",
                "1 bayt",
                "2,0 KB",
            ),
        ] {
            let single_page = page("tok", &files[..1], lang);
            let multiple_page = page("tok", &files, lang);
            assert!(single_page.contains(&format!("<html lang=\"{}\">", lang.setting())));
            assert!(single_page.contains(&format!("<h1>{single}</h1>")));
            assert!(multiple_page.contains(&format!("<h1>{multiple}</h1>")));
            assert!(multiple_page.contains(&format!("<p>{detail}</p>")));
            assert_eq!(
                multiple_page
                    .matches(&format!(" download>{button}</a>"))
                    .count(),
                2
            );
            assert!(multiple_page.contains(&format!("<span>{small_size}</span>")));
            assert!(multiple_page.contains(&format!("<span>{large_size}</span>")));
        }
    }

    #[test]
    fn multiple_offers_add_a_zip_button_above_the_list() {
        let files = [
            Offered {
                name: "A & B".into(),
                size: 1024,
                is_folder: true,
            },
            Offered {
                name: "notes.txt".into(),
                size: 1024,
                is_folder: false,
            },
        ];
        for (lang, title, download, all, total) in [
            (
                Language::English,
                "Folder ready",
                "Download",
                "Download all (ZIP)",
                "2.0 KB",
            ),
            (
                Language::Turkish,
                "Klas\u{f6}r haz\u{131}r",
                "\u{130}ndir",
                "T\u{fc}m\u{fc}n\u{fc} indir (ZIP)",
                "2,0 KB",
            ),
        ] {
            let folder = page("tok", &files[..1], lang);
            assert!(folder.contains(&format!("<h1>{title}</h1>")));
            assert!(folder.contains("A &amp; B"));
            assert!(folder.contains(&format!(
                "href=\"/tok/0/A%20%26%20B.zip\" download>{download}</a>"
            )));
            assert!(!folder.contains("/tok/all/"));
            assert!(!page("tok", &files[1..], lang).contains("/tok/all/"));

            let multiple = page("tok", &files, lang);
            let (before, list) = multiple.split_once("<ul>").expect("item list");
            assert!(before.contains("href=\"/tok/all/Islora.zip\""));
            assert!(before.contains(all));
            assert!(before.contains(total));
            assert!(list.contains("/tok/0/A%20%26%20B.zip"));
            assert!(list.contains("/tok/1/notes.txt"));
        }
    }

    #[test]
    fn the_zip_route_requires_multiple_offers_and_the_token() {
        for path in ["/tok/all", "/tok/all/anything"] {
            assert_eq!(route(path, "tok", 2), Route::All);
            assert_eq!(route(path, "tok", 1), Route::NotFound);
            assert_eq!(route(path, "other", 2), Route::NotFound);
        }
    }

    #[test]
    fn request_reads_both_range_headers_in_either_order() {
        for headers in [
            "RaNgE: bytes=5-\r\nIF-rAnGe:  \"a-b\" \r\n",
            "iF-RaNgE: \"a-b\"\r\nrAnGe: bytes=5-\r\n",
        ] {
            let head = format!("GET /tok/0/file HTTP/1.1\r\n{headers}\r\n");
            let request = parse_request(&head).expect("valid request");
            assert_eq!(request.range.as_deref(), Some("bytes=5-"));
            assert_eq!(request.if_range.as_deref(), Some("\"a-b\""));
        }
        let request = parse_request("GET /tok HTTP/1.1\r\n\r\n").expect("valid request");
        assert_eq!(request.if_range, None);
    }

    #[test]
    fn resuming_requires_an_exact_validator_when_one_is_sent() {
        let tag = etag(10, 11);
        let weak = format!("W/{tag}");
        for validator in [
            Some("\"a-c\""),
            Some(weak.as_str()),
            Some("Sat, 26 Dec 2026 00:00:00 GMT"),
            Some(""),
        ] {
            assert_eq!(resumable(Some("bytes=5-"), validator, &tag), None);
            assert_eq!(resumable(None, validator, &tag), None);
        }
        for validator in [None, Some(tag.as_str())] {
            assert_eq!(
                resumable(Some("bytes=5-"), validator, &tag),
                Some("bytes=5-")
            );
            assert_eq!(resumable(None, validator, &tag), None);
        }
    }

    #[test]
    fn etags_include_size_and_modification_time() {
        let tag = etag(10, 27);
        assert!(tag.starts_with('"') && tag.ends_with('"'));
        assert!(tag.contains('a') && tag.contains("1b"));
        assert_eq!(tag, etag(10, 27));
        assert_ne!(tag, etag(11, 27));
        assert_ne!(tag, etag(10, 28));
    }

    #[test]
    fn gone_page_escapes_the_name_and_asks_to_send_it_again() {
        for (lang, title, detail) in [
            (
                Language::English,
                "File unavailable",
                "is no longer available or cannot be read. Send it again.",
            ),
            (
                Language::Turkish,
                "Dosyaya ula\u{15f}\u{131}lam\u{131}yor",
                "art\u{131}k yerinde de\u{11f}il veya okunam\u{131}yor. Yeniden g\u{f6}nderin.",
            ),
        ] {
            let html = gone_page("<a>&.txt", lang);
            assert!(html.contains(&format!("<html lang=\"{}\">", lang.setting())));
            assert!(html.contains(&format!("<h1>{title}</h1>")));
            assert!(html.contains("&lt;a&gt;&amp;.txt"));
            assert!(html.contains(detail));
            assert!(!html.contains("<a>&.txt"));
        }
    }

    #[test]
    fn response_headers_cannot_create_new_lines_from_values() {
        let head = response_head(
            400,
            &[("Example", "first\rsecond\nthird\r\nInjected: value".into())],
        );
        assert_eq!(
            head,
            "HTTP/1.1 400 Bad Request\r\nExample: firstsecondthirdInjected: value\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n"
        );
        assert!(response_head(410, &[]).starts_with("HTTP/1.1 410 Gone\r\n"));
        assert_eq!(
            PAGE_HEADERS,
            [
                (
                    "Content-Security-Policy",
                    "default-src 'none'; style-src 'unsafe-inline'"
                ),
                ("Referrer-Policy", "no-referrer"),
                ("X-Content-Type-Options", "nosniff"),
            ]
        );
    }

    #[test]
    fn a_request_head_is_read() {
        let head =
            "GET /abc/0/a.jpg HTTP/1.1\r\nHost: 192.168.1.5:5000\r\nrange: bytes=0-1\r\n\r\n";
        let request = parse_request(head).expect("valid");
        assert_eq!(request.method, Method::Get);
        assert_eq!(request.path, "/abc/0/a.jpg");
        assert_eq!(request.range.as_deref(), Some("bytes=0-1"));
        assert_eq!(
            parse_request("HEAD / HTTP/1.0\r\n\r\n").map(|r| r.method),
            Some(Method::Head)
        );
        assert_eq!(parse_request("garbage"), None);
        assert_eq!(parse_request("GET / SPDY\r\n"), None);
    }

    #[test]
    fn only_the_token_opens_anything() {
        assert_eq!(route("/tok", "tok", 2), Route::Page);
        assert_eq!(route("/tok/", "tok", 2), Route::Page);
        assert_eq!(route("/tok/1/b.png", "tok", 2), Route::File(1));
        assert_eq!(route("/tok/1", "tok", 2), Route::File(1));
        assert_eq!(route("/tok/2/c", "tok", 2), Route::NotFound);
        assert_eq!(route("/tok/x/c", "tok", 2), Route::NotFound);
        assert_eq!(route("/other/0/a", "tok", 2), Route::NotFound);
        assert_eq!(route("/", "tok", 2), Route::NotFound);
        assert_eq!(route("/favicon.ico", "tok", 2), Route::NotFound);
        assert_eq!(route("/tok?x=1", "tok", 2), Route::Page);
    }

    #[test]
    fn ranges_are_read_as_phones_send_them() {
        assert_eq!(parse_range(None, 100), Span::Whole);
        assert_eq!(
            parse_range(Some("bytes=0-1"), 100),
            Span::Part { first: 0, last: 1 }
        );
        assert_eq!(
            parse_range(Some("bytes=10-"), 100),
            Span::Part {
                first: 10,
                last: 99
            }
        );
        assert_eq!(
            parse_range(Some("bytes=-30"), 100),
            Span::Part {
                first: 70,
                last: 99
            }
        );
        assert_eq!(
            parse_range(Some("bytes=90-500"), 100),
            Span::Part {
                first: 90,
                last: 99
            }
        );
        assert_eq!(parse_range(Some("bytes=100-"), 100), Span::Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=0-1,5-9"), 100), Span::Whole);
        assert_eq!(parse_range(Some("items=0-1"), 100), Span::Whole);
        assert_eq!(parse_range(Some("bytes=9-3"), 100), Span::Whole);
        assert_eq!(
            parse_range(Some("bytes=-500"), 100),
            Span::Part { first: 0, last: 99 }
        );
    }

    #[test]
    fn names_survive_the_trip() {
        assert_eq!(
            percent_encode("Tatil fotoğrafı.jpg"),
            "Tatil%20foto%C4%9Fraf%C4%B1.jpg"
        );
        assert_eq!(
            content_disposition("Rapor \"son\".pdf"),
            "attachment; filename=\"Rapor _son_.pdf\"; filename*=UTF-8''Rapor%20%22son%22.pdf"
        );
        assert_eq!(
            content_disposition("ağaç.png"),
            "attachment; filename=\"a_a_.png\"; filename*=UTF-8''a%C4%9Fa%C3%A7.png"
        );
        assert_eq!(content_type("IMG_1.HEIC"), "image/heic");
        assert_eq!(content_type("x.unknown"), "application/octet-stream");
    }

    #[test]
    fn the_page_escapes_names_and_links_each_file() {
        let files = [Offered {
            name: "<b>.txt".into(),
            size: 2048,
            is_folder: false,
        }];
        let page = page("tok", &files, Language::Turkish);
        assert!(page.contains("&lt;b&gt;.txt"));
        assert!(!page.contains("<b>.txt"));
        assert!(page.contains("href=\"/tok/0/%3Cb%3E.txt\""));
        assert!(page.contains("2,0 KB"));
        assert!(page.contains("Dosya haz\u{131}r"));
    }

    #[test]
    fn an_answer_ends_with_a_blank_line() {
        let head = response_head(206, &[("Content-Length", "2".to_owned())]);
        assert!(head.starts_with("HTTP/1.1 206 Partial Content\r\n"));
        assert!(head.contains("Content-Length: 2\r\n"));
        assert!(head.ends_with("\r\n\r\n"));
    }

    #[test]
    fn tokens_use_every_bit_and_only_safe_letters() {
        assert_eq!(token(&[0; 13]), "aaaaaaaaaaaaaaaaaaaa");
        assert_eq!(token(&[255; 13]), "77777777777777777777");
        let mixed = token(&[
            0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0, 1, 2, 3, 4, 5,
        ]);
        assert_eq!(mixed.len(), 20);
        assert!(
            mixed
                .chars()
                .all(|c| c.is_ascii_lowercase() || ('2'..='7').contains(&c))
        );
    }
}
