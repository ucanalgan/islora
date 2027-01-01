//! Receives one file at a time from the approved browser over Wi-Fi.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use island_core::http::{self, Method};
use island_core::i18n::tf;
use island_core::receive::{
    self, CODE_WAIT_MS, MAX_FILE_BYTES, MAX_FILES, MAX_SESSION_BYTES, Next, Pairing, REST_MS,
    Reply, Status,
};
use island_core::settings::Language;

use super::sharing::{
    Awake, RequestHead, answer, connection_waits, random_bytes, read_head_with_deadline,
};
use crate::platform::config_fs::{ConfigDir, Draft};

const REQUEST_LIMIT: Duration = Duration::from_secs(2);
const BODY_POLL: Duration = Duration::from_millis(250);
/// How long the phone may be silent in the middle of a file, as when its Wi-Fi
/// drops. While bytes come, a file may take as long as it needs.
const BODY_IDLE: Duration = Duration::from_secs(60);
const CODE_WAIT: Duration = Duration::from_millis(CODE_WAIT_MS);
/// How long an allowed phone may send nothing before a forgotten session closes.
const QUIET_LIMIT: Duration = Duration::from_secs(60 * 60);

pub struct Receiving {
    pub url: String,
    shared: Arc<Session>,
}

struct Session {
    state: Mutex<State>,
    folder: ConfigDir,
    stop: AtomicBool,
}

struct State {
    pairing: Pairing,
    /// When the session closes by itself: never while a file comes in.
    deadline: Option<Instant>,
    count: usize,
    bytes: u64,
    uploading: bool,
    /// The phone has nothing more to send.
    finished: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub status: Status,
    pub deadline: Option<Instant>,
    pub count: usize,
    pub uploading: bool,
    /// Whether the end of the session is no surprise, as everything has come.
    pub finished: bool,
}

impl State {
    fn is_over(&self) -> bool {
        self.deadline.is_some_and(|at| at <= Instant::now())
    }
}

impl Receiving {
    pub fn start(address: Ipv4Addr, language: Language, folder: ConfigDir) -> io::Result<Self> {
        let listener = TcpListener::bind((address, 0))?;
        listener.set_nonblocking(true)?;
        let invitation = http::token(&random_bytes()?);
        let browser = http::token(&random_bytes()?);
        let url = format!("http://{}/{invitation}", listener.local_addr()?);
        let shared = Arc::new(Session {
            state: Mutex::new(State {
                pairing: Pairing::new(invitation, browser),
                deadline: Some(Instant::now() + CODE_WAIT),
                count: 0,
                bytes: 0,
                uploading: false,
                finished: false,
            }),
            folder,
            stop: AtomicBool::new(false),
        });
        let session = Arc::clone(&shared);
        thread::Builder::new()
            .name("phone-receive".into())
            .spawn(move || listen(listener, &session, language))?;
        Ok(Self { url, shared })
    }

    pub fn snapshot(&self) -> Snapshot {
        let state = self.shared.state.lock().unwrap();
        Snapshot {
            status: state.pairing.status(),
            deadline: state.deadline,
            count: state.count,
            uploading: state.uploading,
            finished: state.finished,
        }
    }

    pub fn approve(&self) {
        let mut state = self.shared.state.lock().unwrap();
        if !state.is_over() && state.pairing.status() == Status::Pending {
            state.pairing.approve();
            state.deadline = Some(Instant::now() + QUIET_LIMIT);
        }
    }
}

impl Drop for Receiving {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

fn listen(listener: TcpListener, session: &Session, language: Language) {
    while !session.stop.load(Ordering::Relaxed) && !session.state.lock().unwrap().is_over() {
        if connection_waits(&listener)
            && !session.stop.load(Ordering::Relaxed)
            && let Ok((mut stream, _)) = listener.accept()
        {
            let _ = serve(&mut stream, session, language);
        }
    }
}

fn serve(stream: &mut TcpStream, session: &Session, language: Language) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_write_timeout(Some(REQUEST_LIMIT))?;
    let head_limit = Instant::now() + REQUEST_LIMIT;
    let session_end = session.state.lock().unwrap().deadline;
    let deadline = session_end.map_or(head_limit, |end| end.min(head_limit));
    let head = read_head_with_deadline(stream, deadline, &session.stop)?;
    let Some(request) = http::parse_request(&head.text) else {
        return answer(stream, 400, "text/plain", &[], Method::Get, b"");
    };
    let reply = {
        let mut state = session.state.lock().unwrap();
        if session.stop.load(Ordering::Relaxed) || state.is_over() {
            return Ok(());
        }
        state.pairing.reply(&request)
    };
    let method = request.method;
    match reply {
        Reply::NotFound => answer(stream, 404, "text/plain", &[], method, b""),
        Reply::MethodNotAllowed => answer(stream, 405, "text/plain", &[], method, b""),
        Reply::Upload => {
            if !upload(stream, session, &head, language)? {
                let_go_of_body(stream, session, &head);
            }
            Ok(())
        }
        Reply::Next(next) => {
            let wait = match next {
                Next::Done => Duration::ZERO,
                Next::Rest => Duration::from_millis(REST_MS),
                Next::More => QUIET_LIMIT,
            };
            let answered = answer(stream, 200, "text/plain", &[], method, b"");
            let mut state = session.state.lock().unwrap();
            state.finished = next != Next::More;
            state.deadline = Some(Instant::now() + wait);
            answered
        }
        Reply::Script => answer(
            stream,
            200,
            "text/javascript; charset=utf-8",
            &[("X-Content-Type-Options", "nosniff")],
            method,
            include_bytes!("phone_upload.js"),
        ),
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
            headers[0].1 = "default-src 'none'; script-src 'self'; connect-src 'self'; style-src 'unsafe-inline'; img-src blob:; form-action 'self'; frame-ancestors 'none'";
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

/// Takes what the phone still sends after its answer and lets it go. Closing
/// with bytes unread resets the connection, and the phone never sees the answer.
fn let_go_of_body(stream: &mut TcpStream, session: &Session, head: &RequestHead) {
    let length = receive::content_length(&head.text).unwrap_or(0);
    let mut remaining = length.saturating_sub(head.body_prefix.len() as u64);
    if stream.shutdown(Shutdown::Write).is_err()
        || stream.set_read_timeout(Some(BODY_POLL)).is_err()
    {
        return;
    }
    let mut buffer = vec![0; 128 * 1024];
    let mut idle_until = Instant::now() + REQUEST_LIMIT;
    while remaining > 0 && !session.stop.load(Ordering::Relaxed) {
        match stream.read(&mut buffer) {
            Ok(0) => return,
            Ok(read) => {
                remaining = remaining.saturating_sub(read as u64);
                idle_until = Instant::now() + REQUEST_LIMIT;
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) && Instant::now() < idle_until => {}
            Err(_) => return,
        }
    }
}

/// Returns whether the whole file was taken, rather than refused on the way.
fn upload(
    stream: &mut TcpStream,
    session: &Session,
    head: &RequestHead,
    lang: Language,
) -> io::Result<bool> {
    let respond = |stream: &mut TcpStream, status, message: &str| {
        answer(
            stream,
            status,
            "text/plain; charset=utf-8",
            &[],
            Method::Post,
            message.as_bytes(),
        )
        .map(|()| status == 201)
    };
    let Some((length, name)) = receive::upload_metadata(&head.text)
        .filter(|(length, _)| head.body_prefix.len() as u64 <= *length)
    else {
        return respond(
            stream,
            400,
            tf(
                lang,
                "This file name or upload is invalid.",
                "Bu dosya adı veya yükleme geçersiz.",
            ),
        );
    };
    let asked = receive::asked_size(&head.text);
    let size = asked.unwrap_or(length);
    let no_room = || {
        tf(
            lang,
            "There is not enough free space on the computer.",
            "Bilgisayarda yeterli boş alan yok.",
        )
    };
    {
        let mut state = session.state.lock().unwrap();
        if session.stop.load(Ordering::Relaxed) || state.is_over() {
            return Ok(true);
        }
        if size > MAX_FILE_BYTES
            || state.count >= MAX_FILES
            || state.bytes + size > MAX_SESSION_BYTES
        {
            drop(state);
            return respond(
                stream,
                413,
                tf(
                    lang,
                    "The file or session limit was reached.",
                    "Dosya veya oturum sınırına ulaşıldı.",
                ),
            );
        }
        if asked.is_some() {
            // Nothing follows a question. The place it takes is free again at once.
            drop(state);
            return match new_draft(session, size) {
                Err(error) if error.kind() == io::ErrorKind::StorageFull => {
                    respond(stream, 507, no_room())
                }
                _ => respond(stream, 200, ""),
            };
        }
        state.uploading = true;
        state.finished = false;
        state.deadline = None;
    }
    let awake = Awake::new();
    let result = store(stream, session, &head.body_prefix, length, &name);
    {
        let mut state = session.state.lock().unwrap();
        if result.is_ok() {
            state.count += 1;
            state.bytes += length;
        }
        state.uploading = false;
        state.deadline = Some(Instant::now() + QUIET_LIMIT);
    }
    drop(awake);
    match result {
        Ok(saved) => respond(stream, 201, &saved),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::TimedOut
                    | io::ErrorKind::Interrupted
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
            ) =>
        {
            respond(
                stream,
                408,
                tf(
                    lang,
                    "The upload was interrupted. You can retry this file.",
                    "Yükleme kesildi. Bu dosyayı yeniden gönderebilirsin.",
                ),
            )
        }
        Err(error) if error.kind() == io::ErrorKind::StorageFull => respond(stream, 507, no_room()),
        Err(_) => respond(
            stream,
            500,
            tf(
                lang,
                "The file could not be saved to the selected folder.",
                "Dosya seçilen klasöre kaydedilemedi.",
            ),
        ),
    }
}

/// A draft with room for the whole file, so that a full disk shows before the
/// phone has sent anything rather than at the end.
fn new_draft(session: &Session, length: u64) -> io::Result<Draft> {
    let name = format!(".islora-{}.part", http::token(&random_bytes()?));
    let draft = Draft::create_upload(&session.folder, &name)?;
    draft.reserve(length)?;
    Ok(draft)
}

fn store(
    stream: &mut TcpStream,
    session: &Session,
    prefix: &[u8],
    length: u64,
    name: &str,
) -> io::Result<String> {
    let check = || {
        if session.stop.load(Ordering::Relaxed) {
            Err(io::Error::from(io::ErrorKind::Interrupted))
        } else {
            Ok(())
        }
    };
    let mut draft = new_draft(session, length)?;
    let mut file = draft.upload_file();
    file.write_all(prefix)?;
    let mut remaining = length - prefix.len() as u64;
    let mut buffer = vec![0; 128 * 1024];
    let mut idle_until = Instant::now() + BODY_IDLE;
    stream.set_read_timeout(Some(BODY_POLL))?;
    while remaining > 0 {
        check()?;
        let limit = buffer.len().min(remaining as usize);
        match stream.read(&mut buffer[..limit]) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(read) => {
                file.write_all(&buffer[..read])?;
                remaining -= read as u64;
                idle_until = Instant::now() + BODY_IDLE;
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) && Instant::now() < idle_until => {}
            Err(error) => return Err(error),
        }
    }
    check()?;
    draft.prepare_upload_publish()?;
    // Every file of a session can have the same name, and so can older ones.
    for number in 0..2 * MAX_FILES {
        check()?;
        let candidate = if number == 0 {
            name.to_owned()
        } else {
            receive::numbered_name(name, number)
        };
        match draft.publish_upload(&session.folder, &candidate) {
            Ok(()) => return Ok(candidate),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    struct TempFolder(PathBuf);

    impl Drop for TempFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_approved_phone_can_upload_without_overwriting_or_leaving_partial_files() {
        let folder = TempFolder(std::env::temp_dir().join(format!(
            "islora-receive-test-{}",
            http::token(&random_bytes().unwrap())
        )));
        fs::create_dir(&folder.0).unwrap();
        fs::write(folder.0.join("photo.jpg"), b"original").unwrap();
        let dir = ConfigDir::open(&folder.0).unwrap();
        let server = Receiving::start(Ipv4Addr::LOCALHOST, Language::English, dir).unwrap();
        let (address, invitation) = server
            .url
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap();
        let address: std::net::SocketAddr = address.parse().unwrap();
        let request = |method: &str, path: &str, meta: &str, body: &[u8]| {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.set_read_timeout(Some(REQUEST_LIMIT)).unwrap();
            let mut packet =
                format!("{method} {path} HTTP/1.1\r\nHost: {address}\r\n{meta}\r\n").into_bytes();
            packet.extend_from_slice(body);
            stream.write_all(&packet).unwrap();
            stream.shutdown(Shutdown::Write).unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).unwrap();
            reply
        };
        let path = format!("/{invitation}");
        let page = |method, path| request(method, path, "Content-Length: 0\r\n", b"");
        assert!(page("GET", &path).contains("Send to your computer"));
        assert_eq!(server.snapshot().status, Status::Waiting);
        let redirect = page("POST", &path);
        assert!(redirect.starts_with("HTTP/1.1 303"));
        let private = redirect
            .lines()
            .find_map(|line| line.strip_prefix("Location: "))
            .unwrap();
        let upload = private.replace("/status", "/upload");
        let script = private.replace("/status", "/receive.js");
        assert!(page("GET", private).contains("Approve on your computer"));
        let meta = "Content-Length: 4\r\nX-Islora-Filename: Photo.jpg\r\n";
        assert!(request("POST", &upload, meta, b"test").starts_with("HTTP/1.1 404"));
        assert_eq!(server.snapshot().status, Status::Pending);
        let code_ends = server.snapshot().deadline.unwrap();
        server.approve();
        let quiet_ends = server.snapshot().deadline.unwrap();
        assert!(quiet_ends > code_ends + Duration::from_secs(20 * 60));
        assert!(page("GET", private).contains("accept=\"image/*,video/*\" multiple"));
        assert!(page("GET", &script).contains("XMLHttpRequest"));
        assert!(page("POST", &path).contains("Already in use"));
        assert!(page("POST", "/upload").starts_with("HTTP/1.1 404"));

        let response = request("POST", &upload, meta, &[0, 255, 4, 8]);
        assert!(response.starts_with("HTTP/1.1 201"), "{response}");
        assert!(response.ends_with("Photo (1).jpg"), "{response}");
        assert_eq!(fs::read(folder.0.join("photo.jpg")).unwrap(), b"original");
        assert_eq!(
            fs::read(folder.0.join("Photo (1).jpg")).unwrap(),
            [0, 255, 4, 8]
        );
        let truncated = "Content-Length: 200\r\nX-Islora-Filename: incomplete.txt\r\n";
        assert!(request("POST", &upload, truncated, b"short").starts_with("HTTP/1.1 408"));
        let empty = "Content-Length: 0\r\nX-Islora-Filename: bo%C5%9F.txt\r\n";
        assert!(request("POST", &upload, empty, b"").starts_with("HTTP/1.1 201"));
        assert_eq!(fs::read(folder.0.join("boş.txt")).unwrap(), b"");
        assert_eq!(server.snapshot().count, 2);
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 3);

        let mut cancelled = TcpStream::connect(address).unwrap();
        cancelled.set_read_timeout(Some(REQUEST_LIMIT)).unwrap();
        write!(cancelled, "POST {upload} HTTP/1.1\r\n{truncated}\r\nshort").unwrap();
        let deadline = Instant::now() + REQUEST_LIMIT;
        while !server.snapshot().uploading {
            assert!(Instant::now() < deadline, "upload did not start");
            thread::sleep(Duration::from_millis(10));
        }
        // A file under way is never cut off for taking long.
        assert_eq!(server.snapshot().deadline, None);

        drop(server);
        let mut response = String::new();
        let _ = cancelled.read_to_string(&mut response);
        while TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_ok() {
            assert!(Instant::now() < deadline, "listener stayed open after stop");
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 3);
    }

    /// A phone hears why only if its whole file is taken first: closing with bytes
    /// unread resets the connection, and the answer is lost with it.
    #[test]
    fn a_refused_upload_still_tells_the_phone_why() {
        let folder = TempFolder(std::env::temp_dir().join(format!(
            "islora-refuse-test-{}",
            http::token(&random_bytes().unwrap())
        )));
        fs::create_dir(&folder.0).unwrap();
        let dir = ConfigDir::open(&folder.0).unwrap();
        let server = Receiving::start(Ipv4Addr::LOCALHOST, Language::English, dir).unwrap();
        let (address, invitation) = server
            .url
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap();
        let address: std::net::SocketAddr = address.parse().unwrap();
        let send = |path: &str, meta: &str, body: &[u8]| -> io::Result<String> {
            let mut stream = TcpStream::connect(address)?;
            stream.set_read_timeout(Some(REQUEST_LIMIT))?;
            let length = body.len();
            write!(
                stream,
                "POST {path} HTTP/1.1\r\nHost: {address}\r\nContent-Length: {length}\r\n{meta}\r\n"
            )?;
            for part in body.chunks(64 * 1024) {
                stream.write_all(part)?;
            }
            let mut reply = String::new();
            stream.read_to_string(&mut reply)?;
            Ok(reply)
        };
        let joined = send(&format!("/{invitation}"), "", b"").unwrap();
        let private = joined
            .lines()
            .find_map(|line| line.strip_prefix("Location: "))
            .unwrap();
        server.approve();
        let upload = private.replace("/status", "/upload");
        let ask = |name: &str, size: u64| {
            let meta = format!("X-Islora-Filename: {name}\r\nX-Islora-Size: {size}\r\n");
            send(&upload, &meta, b"").unwrap()
        };
        assert!(ask("film.mov", 5 * 1024 * 1024).starts_with("HTTP/1.1 200"));
        assert!(ask("film.mov", MAX_FILE_BYTES + 1).starts_with("HTTP/1.1 413"));
        assert!(ask("CON.mov", 1).starts_with("HTTP/1.1 400"));
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
        assert_eq!(server.snapshot().count, 0);

        let body = vec![7; 8 * 1024 * 1024];
        let reply = send(&upload, "X-Islora-Filename: CON.txt\r\n", &body);
        assert!(
            reply
                .as_ref()
                .is_ok_and(|reply| reply.starts_with("HTTP/1.1 400")),
            "{reply:?}"
        );
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
    }

    #[test]
    fn a_file_larger_than_the_free_space_is_refused_as_such() {
        let folder = TempFolder(std::env::temp_dir().join(format!(
            "islora-space-test-{}",
            http::token(&random_bytes().unwrap())
        )));
        fs::create_dir(&folder.0).unwrap();
        let dir = ConfigDir::open(&folder.0).unwrap();
        let draft = Draft::create_upload(&dir, "a.part").unwrap();
        draft.reserve(1024 * 1024).unwrap();
        // More than a test computer has free, and less than NTFS allows.
        let error = draft.reserve(12 << 40).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::StorageFull, "{error}");
        drop(draft);
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
    }

    #[test]
    fn a_session_closes_by_itself_once_the_phone_is_done() {
        let folder = TempFolder(std::env::temp_dir().join(format!(
            "islora-done-test-{}",
            http::token(&random_bytes().unwrap())
        )));
        fs::create_dir(&folder.0).unwrap();
        let dir = ConfigDir::open(&folder.0).unwrap();
        let server = Receiving::start(Ipv4Addr::LOCALHOST, Language::English, dir).unwrap();
        let (address, invitation) = server
            .url
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap();
        let address: std::net::SocketAddr = address.parse().unwrap();
        let post = |path: &str, name: &str| {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.set_read_timeout(Some(REQUEST_LIMIT)).unwrap();
            write!(
                stream,
                "POST {path} HTTP/1.1\r\nContent-Length: 0\r\n{name}\r\n"
            )
            .unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).unwrap();
            reply
        };
        let joined = post(&format!("/{invitation}"), "");
        let private = joined
            .lines()
            .find_map(|line| line.strip_prefix("Location: "))
            .unwrap();
        server.approve();
        let say = |next: &str| {
            assert!(post(&private.replace("status", next), "").starts_with("HTTP/1.1 200"));
            let now = server.snapshot();
            (now.finished, now.deadline.unwrap() - Instant::now())
        };
        let soon = Duration::from_millis(REST_MS);
        let (finished, left) = say("rest");
        assert!(finished && left <= soon && left > soon / 2);
        // Choosing more takes as long as it takes, and so does sending it.
        let (finished, left) = say("more");
        assert!(!finished && left > soon);
        say("rest");
        let file = "X-Islora-Filename: a.txt\r\n";
        assert!(post(&private.replace("status", "upload"), file).starts_with("HTTP/1.1 201"));
        let after = server.snapshot();
        assert!(!after.finished && after.deadline.unwrap() > Instant::now() + soon);

        assert!(post(&private.replace("status", "done"), "").starts_with("HTTP/1.1 200"));
        let end = server.snapshot();
        assert!(end.finished && end.count == 1 && end.deadline.unwrap() <= Instant::now());
        let until = Instant::now() + REQUEST_LIMIT;
        while TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_ok() {
            assert!(Instant::now() < until, "listener stayed open when done");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
