//! Pair one phone browser with an explicitly opened local receive session.

use crate::http::{Method, Request, html_page};
use crate::i18n::tf;
use crate::settings::Language;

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
            browser: format!("/{browser}/status"),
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
                    Reply::Redirect(self.browser.clone())
                }
                Method::Get | Method::Head | Method::Post => Reply::Busy,
                Method::Other => Reply::MethodNotAllowed,
            };
        }
        if request.path == self.browser {
            return match (request.method, self.status) {
                (_, Status::Waiting) => Reply::NotFound,
                (Method::Get | Method::Head, Status::Pending) => Reply::Pending,
                (Method::Get | Method::Head, Status::Connected) => Reply::Connected,
                _ => Reply::MethodNotAllowed,
            };
        }
        Reply::NotFound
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
            String::new(),
        ),
        _ => return None,
    };
    Some(html_page(
        title(lang),
        &format!("<p>{message}</p>{action}"),
        lang,
    ))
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
        pairing.approve();
        let mut request = |line| pairing.reply(&parse_request(line).unwrap());
        assert_eq!(request("GET /private/status HTTP/1.1"), Reply::Connected);
        assert_eq!(request("GET /invite/status HTTP/1.1"), Reply::NotFound);
        assert_eq!(
            request("POST /private/status HTTP/1.1"),
            Reply::MethodNotAllowed
        );
        assert_eq!(request("POST /private/upload HTTP/1.1"), Reply::NotFound);
    }
}
