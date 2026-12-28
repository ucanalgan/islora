//! The Wi-Fi pairing listener for receiving from a phone.

use std::io;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use island_core::http::{self, Method};
use island_core::receive::{self, Pairing, Reply, Status};
use island_core::settings::Language;
use island_core::transfer::WAIT_MS;

use super::sharing::{answer, connection_waits, random_bytes, read_head_with_deadline};

const REQUEST_LIMIT: Duration = Duration::from_secs(2);

pub struct Receiving {
    pub url: String,
    shared: Arc<Session>,
}

struct Session {
    pairing: Mutex<Pairing>,
    deadline: Instant,
    stop: AtomicBool,
}

impl Session {
    fn active(&self) -> bool {
        !self.stop.load(Ordering::Relaxed) && Instant::now() < self.deadline
    }
}

impl Receiving {
    pub fn start(address: Ipv4Addr, language: Language) -> io::Result<Self> {
        let listener = TcpListener::bind((address, 0))?;
        listener.set_nonblocking(true)?;
        let invitation = http::token(&random_bytes()?);
        let browser = http::token(&random_bytes()?);
        let url = format!("http://{}/{invitation}", listener.local_addr()?);
        let shared = Arc::new(Session {
            pairing: Mutex::new(Pairing::new(invitation, browser)),
            deadline: Instant::now() + Duration::from_millis(WAIT_MS),
            stop: AtomicBool::new(false),
        });
        let session = Arc::clone(&shared);
        thread::Builder::new()
            .name("phone-receive".into())
            .spawn(move || listen(listener, &session, language))?;
        Ok(Self { url, shared })
    }

    pub fn status(&self) -> Status {
        self.shared.pairing.lock().unwrap().status()
    }

    pub fn approve(&self) {
        let mut pairing = self.shared.pairing.lock().unwrap();
        if self.shared.active() {
            pairing.approve();
        }
    }
}

impl Drop for Receiving {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

fn listen(listener: TcpListener, session: &Session, language: Language) {
    while session.active() {
        if connection_waits(&listener)
            && session.active()
            && let Ok((mut stream, _)) = listener.accept()
        {
            let _ = serve(&mut stream, session, language);
        }
    }
}

fn serve(stream: &mut TcpStream, session: &Session, language: Language) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_write_timeout(Some(REQUEST_LIMIT))?;
    let deadline = (Instant::now() + REQUEST_LIMIT).min(session.deadline);
    let head = read_head_with_deadline(stream, deadline, &session.stop)?;
    let Some(request) = http::parse_request(&head) else {
        return answer(stream, 400, "text/plain", &[], Method::Get, b"");
    };
    let reply = {
        let mut pairing = session.pairing.lock().unwrap();
        if !session.active() {
            return Ok(());
        }
        pairing.reply(&request)
    };
    let method = request.method;
    match reply {
        Reply::NotFound => answer(stream, 404, "text/plain", &[], method, b""),
        Reply::MethodNotAllowed => answer(stream, 405, "text/plain", &[], method, b""),
        Reply::Redirect(path) => answer(
            stream,
            303,
            "text/plain",
            &[("Location", &path), ("Referrer-Policy", "no-referrer")],
            method,
            b"",
        ),
        _ => {
            let mut headers = http::PAGE_HEADERS;
            headers[0].1 = "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'";
            let mut headers = headers.to_vec();
            if reply == Reply::Pending {
                headers.push(("Refresh", "2"));
            }
            let page = receive::page(language, &reply).unwrap_or_default();
            answer(
                stream,
                200,
                "text/html; charset=utf-8",
                &headers,
                method,
                page.as_bytes(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn qr_url_opens_a_local_session_that_needs_desktop_approval() {
        let server = Receiving::start(Ipv4Addr::LOCALHOST, Language::English).unwrap();
        let (address, invitation) = server
            .url
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap();
        let address: std::net::SocketAddr = address.parse().unwrap();
        let request = |method: &str, path: &str| {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.set_read_timeout(Some(REQUEST_LIMIT)).unwrap();
            write!(
                stream,
                "{method} {path} HTTP/1.1\r\nHost: {address}\r\nContent-Length: 0\r\n\r\n"
            )
            .unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).unwrap();
            reply
        };
        let path = format!("/{invitation}");
        assert!(request("GET", &path).contains("Request connection"));
        assert_eq!(server.status(), Status::Waiting);
        let redirect = request("POST", &path);
        assert!(redirect.starts_with("HTTP/1.1 303"));
        let private = redirect
            .lines()
            .find_map(|line| line.strip_prefix("Location: "))
            .unwrap();
        assert!(request("GET", private).contains("Approve the connection"));
        assert_eq!(server.status(), Status::Pending);
        server.approve();
        assert!(request("GET", private).contains("Phone connected."));
        assert!(request("POST", &path).contains("already in use"));
        assert!(request("POST", "/upload").starts_with("HTTP/1.1 404"));

        drop(server);
        let deadline = Instant::now() + REQUEST_LIMIT;
        while TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_ok() {
            assert!(Instant::now() < deadline, "listener stayed open after stop");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
