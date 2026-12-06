//! Keeps the coming events fresh from a calendar's private iCalendar address.
//!
//! The only periodic work in the app, and the only one that uses the network.
//! The address is a secret: it stays in the settings file and is never logged.

use std::fs::File;
use std::io::Read;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use island_core::ics::{self, Event};
use windows::Foundation::Uri;
use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};
use windows::Web::Http::{HttpClient, HttpCompletionOption, HttpMethod, HttpRequestMessage};
use windows::Win32::Foundation::{E_ABORT, E_FAIL, E_INVALIDARG, HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{Error, HSTRING, Result};
use windows_future::{
    AsyncOperationWithProgressCompletedHandler, AsyncStatus, IAsyncOperationWithProgress,
};

pub const MSG_CALENDAR: u32 = WM_APP + 7;

const REFRESH_EVERY: Duration = Duration::from_secs(15 * 60);
/// A laptop waking up has no network for a moment, and a quarter of an hour is
/// too long to go without events because of that.
const RETRY_AFTER: [Duration; 2] = [Duration::from_secs(60), Duration::from_secs(5 * 60)];
/// Waking up only refreshes events older than this.
const STALE_AFTER: Duration = Duration::from_secs(5 * 60);
const LOOK_BEHIND_MS: i64 = 86_400_000;
const LOOK_AHEAD_MS: i64 = 14 * 86_400_000;
/// Total wall-clock budget for a single calendar fetch (connect + headers + body).
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15);
/// Hard upper bound on downloaded or local iCalendar payload size (2 MiB).
const MAX_CALENDAR_BYTES: usize = 2 * 1024 * 1024;
const READ_CHUNK_BYTES: u32 = 64 * 1024;

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub enum CalendarUpdate {
    Events(Vec<Event>),
    NoAddress,
    /// The events from before stay valid until a download works again.
    Failed,
}

enum Request {
    Address(Option<String>),
    IfStale,
}

pub struct CalendarSource {
    requests: Sender<Request>,
    updates: Receiver<CalendarUpdate>,
}

impl CalendarSource {
    /// `test_file` reads a local file instead of the address in the settings.
    pub fn start(hwnd: HWND, test_file: Option<String>, address: Option<String>) -> Self {
        let (requests, inbox) = mpsc::channel();
        let (publish, updates) = mpsc::channel();
        let window = hwnd.0 as isize;
        let spawned = std::thread::Builder::new()
            .name("calendar".into())
            .spawn(move || {
                run(window, test_file, inbox, publish);
            });
        if let Err(error) = spawned {
            eprintln!("calendar thread failed to start: {error}");
        }
        let _ = requests.send(Request::Address(address));
        Self { requests, updates }
    }

    pub fn set_address(&self, address: Option<String>) {
        let _ = self.requests.send(Request::Address(address));
    }

    pub fn refresh_if_stale(&self) {
        let _ = self.requests.send(Request::IfStale);
    }

    pub fn latest(&self) -> Option<CalendarUpdate> {
        self.updates.try_iter().last()
    }
}

fn run(
    window: isize,
    test_file: Option<String>,
    inbox: Receiver<Request>,
    publish: Sender<CalendarUpdate>,
) {
    // SAFETY: Initializing WinRT MTA on this dedicated worker thread has no
    // preconditions; ignoring an already-initialized HRESULT is safe.
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    run_worker(
        inbox,
        publish,
        |address| load(test_file.as_deref(), address),
        || {
            // SAFETY: posting to the app window is safe from this worker thread.
            unsafe {
                let _ = PostMessageW(Some(HWND(window as _)), MSG_CALENDAR, WPARAM(0), LPARAM(0));
            }
        },
    );
}

fn run_worker(
    inbox: Receiver<Request>,
    publish: Sender<CalendarUpdate>,
    mut fetch: impl FnMut(Option<&str>) -> CalendarUpdate,
    mut notify: impl FnMut(),
) {
    let mut address = None;
    let mut next = Instant::now() + REFRESH_EVERY;
    let mut fresh_since: Option<Instant> = None;
    let mut failures = 0;
    loop {
        match inbox.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(Request::IfStale) if fresh_since.is_some_and(|at| at.elapsed() < STALE_AFTER) => {
                continue;
            }
            Ok(Request::Address(new_address)) => address = new_address,
            Ok(Request::IfStale) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }

        let update = fetch(address.as_deref());
        if matches!(update, CalendarUpdate::Failed) {
            next = Instant::now() + RETRY_AFTER.get(failures).copied().unwrap_or(REFRESH_EVERY);
            failures += 1;
        } else {
            fresh_since = Some(Instant::now());
            next = Instant::now() + REFRESH_EVERY;
            failures = 0;
        }
        if publish.send(update).is_err() {
            return;
        }
        notify();
    }
}

fn load(test_file: Option<&str>, address: Option<&str>) -> CalendarUpdate {
    let text = match test_file {
        Some(path) => read_bounded_file(path, MAX_CALENDAR_BYTES).ok(),
        None => {
            let Some(address) = address.filter(|address| !address.is_empty()) else {
                return CalendarUpdate::NoAddress;
            };
            // Offline is normal. The error text could contain the secret address.
            download(address)
                .inspect_err(|_| eprintln!("calendar download failed"))
                .ok()
        }
    };
    let Some(text) = text else {
        return CalendarUpdate::Failed;
    };
    let now = unix_now();
    CalendarUpdate::Events(ics::parse(&text, now - LOOK_BEHIND_MS, now + LOOK_AHEAD_MS))
}

/// Only HTTP(S) feeds (or `webcal://`, rewritten to `https://`) are permitted.
fn validate_calendar_url(address: &str) -> Option<String> {
    let trimmed = address.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        Some(trimmed.to_owned())
    } else if lower.starts_with("webcal://") {
        Some(format!("https://{}", &trimmed["webcal://".len()..]))
    } else {
        None
    }
}

fn decode_calendar(bytes: Vec<u8>) -> String {
    let (payload, little_endian) = match bytes.as_slice() {
        [0xFF, 0xFE, payload @ ..] => (payload, true),
        [0xFE, 0xFF, payload @ ..] => (payload, false),
        _ => {
            let payload = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
            return String::from_utf8_lossy(payload).into_owned();
        }
    };

    let units = payload.as_chunks::<2>().0.iter().map(|chunk| {
        let pair = [chunk[0], chunk[1]];
        if little_endian {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        }
    });
    char::decode_utf16(units)
        .map(|character| character.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

fn read_bounded_file(path: &str, max_bytes: usize) -> std::io::Result<String> {
    let file = File::open(path)?;
    let mut bytes = Vec::new();
    file.take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "calendar file too large",
        ));
    }
    Ok(decode_calendar(bytes))
}

fn download(address: &str) -> Result<String> {
    download_with_limits(address, DOWNLOAD_TIMEOUT, MAX_CALENDAR_BYTES)
}

fn wait_with_progress<T, P>(op: &IAsyncOperationWithProgress<T, P>, deadline: Instant) -> Result<T>
where
    T: windows_core::RuntimeType + 'static,
    P: windows_core::RuntimeType + 'static,
{
    let state = Arc::new((Mutex::new(false), Condvar::new()));
    let signal = state.clone();
    let handler = AsyncOperationWithProgressCompletedHandler::new(move |_, _| {
        let (lock, cvar) = &*signal;
        if let Ok(mut done) = lock.lock() {
            *done = true;
            cvar.notify_all();
        }
        Ok(())
    });
    op.SetCompleted(&handler)?;

    let (lock, cvar) = &*state;
    let mut done = lock
        .lock()
        .map_err(|_| Error::new(E_FAIL, "calendar wait lock poisoned"))?;
    while !*done {
        if op.Status()? != AsyncStatus::Started {
            break;
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            drop(done);
            let _ = op.Cancel();
            return Err(Error::new(E_ABORT, "calendar download timed out"));
        };
        if remaining.is_zero() {
            drop(done);
            let _ = op.Cancel();
            return Err(Error::new(E_ABORT, "calendar download timed out"));
        }
        let (guard, result) = cvar
            .wait_timeout(done, remaining)
            .map_err(|_| Error::new(E_FAIL, "calendar wait lock poisoned"))?;
        done = guard;
        if result.timed_out() && !*done && op.Status()? == AsyncStatus::Started {
            drop(done);
            let _ = op.Cancel();
            return Err(Error::new(E_ABORT, "calendar download timed out"));
        }
    }
    drop(done);
    op.GetResults()
}

fn download_with_limits(address: &str, timeout: Duration, max_bytes: usize) -> Result<String> {
    let normalized =
        validate_calendar_url(address).ok_or_else(|| Error::new(E_INVALIDARG, "invalid scheme"))?;
    let deadline = Instant::now() + timeout;
    let uri = Uri::CreateUri(&HSTRING::from(&normalized))?;
    let client = HttpClient::new()?;
    let request = HttpRequestMessage::Create(&HttpMethod::Get()?, &uri)?;
    let send_op =
        client.SendRequestWithOptionAsync(&request, HttpCompletionOption::ResponseHeadersRead)?;
    let response = wait_with_progress(&send_op, deadline)?;
    if !response.IsSuccessStatusCode()? {
        return Err(Error::new(E_FAIL, "calendar http status error"));
    }
    let content = response.Content()?;
    let mut known_len = 0_u64;
    if content.TryComputeLength(&mut known_len).unwrap_or(false) && known_len > max_bytes as u64 {
        return Err(Error::new(E_FAIL, "calendar payload exceeds size limit"));
    }

    let stream_op = content.ReadAsInputStreamAsync()?;
    let stream = wait_with_progress(&stream_op, deadline)?;
    let mut bytes = Vec::new();
    let buffer = Buffer::Create(READ_CHUNK_BYTES)?;
    loop {
        let read_op = stream.ReadAsync(&buffer, READ_CHUNK_BYTES, InputStreamOptions::Partial)?;
        let filled = wait_with_progress(&read_op, deadline)?;
        let len = filled.Length()? as usize;
        if len == 0 {
            break;
        }
        if bytes.len().saturating_add(len) > max_bytes {
            return Err(Error::new(E_FAIL, "calendar payload exceeds size limit"));
        }
        let reader = DataReader::FromBuffer(&filled)?;
        let mut chunk = vec![0_u8; len];
        reader.ReadBytes(&mut chunk)?;
        bytes.extend_from_slice(&chunk);
    }
    Ok(decode_calendar(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_is_received_via_channel() {
        let (sender, receiver) = mpsc::channel();
        let (publish, updates) = mpsc::channel();
        let (observed, addresses) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            run_worker(
                receiver,
                publish,
                |address| {
                    observed.send(address.map(str::to_owned)).unwrap();
                    CalendarUpdate::NoAddress
                },
                || {},
            )
        });
        sender
            .send(Request::Address(Some(
                "https://example.test/calendar".into(),
            )))
            .unwrap();
        assert_eq!(
            addresses
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .as_deref(),
            Some("https://example.test/calendar")
        );
        assert!(matches!(
            updates.recv_timeout(Duration::from_secs(1)).unwrap(),
            CalendarUpdate::NoAddress
        ));
        sender.send(Request::IfStale).unwrap();
        assert!(addresses.recv_timeout(Duration::from_millis(100)).is_err());
        sender
            .send(Request::Address(Some("second".into())))
            .unwrap();
        assert_eq!(
            addresses
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .as_deref(),
            Some("second")
        );
        assert!(matches!(
            updates.recv_timeout(Duration::from_secs(1)).unwrap(),
            CalendarUpdate::NoAddress
        ));
        drop(sender);
        worker.join().unwrap();
    }
    #[test]
    fn failed_fetch_backs_off_and_dropped_publisher_stops_worker() {
        let (sender, receiver) = mpsc::channel();
        let (publish, updates) = mpsc::channel();
        let (calls, observed) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            run_worker(
                receiver,
                publish,
                |_| {
                    calls.send(()).unwrap();
                    CalendarUpdate::Failed
                },
                || {},
            )
        });
        sender.send(Request::Address(None)).unwrap();
        observed.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(matches!(
            updates.recv_timeout(Duration::from_secs(1)).unwrap(),
            CalendarUpdate::Failed
        ));
        assert!(observed.recv_timeout(Duration::from_millis(100)).is_err());
        drop(updates);
        sender.send(Request::IfStale).unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn validate_calendar_url_restricts_schemes() {
        assert_eq!(
            validate_calendar_url("https://example.test/cal.ics").as_deref(),
            Some("https://example.test/cal.ics")
        );
        assert_eq!(
            validate_calendar_url("  http://127.0.0.1:8080/cal.ics ").as_deref(),
            Some("http://127.0.0.1:8080/cal.ics")
        );
        assert_eq!(
            validate_calendar_url("webcal://example.test/private.ics").as_deref(),
            Some("https://example.test/private.ics")
        );
        assert_eq!(validate_calendar_url("file:///C:/Windows/win.ini"), None);
        assert_eq!(validate_calendar_url("javascript:alert(1)"), None);
        assert_eq!(validate_calendar_url(""), None);
    }

    #[test]
    fn decode_calendar_strips_utf8_bom() {
        let bytes = b"\xEF\xBB\xBFBEGIN:VCALENDAR".to_vec();
        assert_eq!(decode_calendar(bytes), "BEGIN:VCALENDAR");
    }

    #[test]
    fn decode_calendar_reads_utf16le_bom() {
        let text = "BEGIN:VCALENDAR\r\nSUMMARY:Toplant\u{131} \u{1F4C5}";
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(decode_calendar(bytes.clone()), text);

        bytes.push(0xFF);
        assert_eq!(decode_calendar(bytes), text);
    }

    #[test]
    fn decode_calendar_reads_utf16be_bom() {
        let text = "BEGIN:VCALENDAR\r\nSUMMARY:Toplant\u{131} \u{1F4C5}";
        let mut bytes = vec![0xFE, 0xFF];
        bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
        assert_eq!(decode_calendar(bytes), text);
    }

    #[test]
    fn decode_calendar_replaces_invalid_utf8_in_title() {
        let bytes = b"BEGIN:VCALENDAR\r\nSUMMARY:Meet\xFDing\r\nEND:VCALENDAR".to_vec();
        assert_eq!(
            decode_calendar(bytes),
            "BEGIN:VCALENDAR\r\nSUMMARY:Meet\u{FFFD}ing\r\nEND:VCALENDAR"
        );
    }

    #[test]
    fn read_bounded_file_rejects_oversized_payload() {
        let path = std::env::temp_dir().join(format!("islora-cal-cap-{}.ics", std::process::id()));
        std::fs::write(&path, "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n").unwrap();
        let path_str = path.to_string_lossy().into_owned();
        assert!(read_bounded_file(&path_str, 1024).is_ok());
        assert!(read_bounded_file(&path_str, 8).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn download_enforces_size_cap_and_timeout() {
        use std::io::Write;
        use std::net::{Ipv4Addr, TcpListener};

        // 1. Valid payload within cap succeeds.
        let ok_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let ok_addr = ok_listener.local_addr().unwrap();
        let ok_server = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = ok_listener.accept() {
                let mut req = [0_u8; 512];
                let _ = stream.read(&mut req);
                let body = "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        let text = download_with_limits(
            &format!("http://{ok_addr}/ok.ics"),
            Duration::from_secs(5),
            1024,
        )
        .unwrap();
        assert!(text.contains("BEGIN:VCALENDAR"));
        let _ = ok_server.join();

        // 2. Oversized payload is rejected.
        let big_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let big_addr = big_listener.local_addr().unwrap();
        let big_server = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = big_listener.accept() {
                let mut req = [0_u8; 512];
                let _ = stream.read(&mut req);
                let body = "X".repeat(2048);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        assert!(
            download_with_limits(
                &format!("http://{big_addr}/big.ics"),
                Duration::from_secs(5),
                256
            )
            .is_err()
        );
        let _ = big_server.join();

        // 3. Hanging server times out within budget.
        let slow_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let slow_addr = slow_listener.local_addr().unwrap();
        let (done_tx, done_rx) = mpsc::channel();
        let slow_server = std::thread::spawn(move || {
            if let Ok((_stream, _)) = slow_listener.accept() {
                let _ = done_rx.recv_timeout(Duration::from_secs(5));
            }
        });
        let started = Instant::now();
        let err = download_with_limits(
            &format!("http://{slow_addr}/hang.ics"),
            Duration::from_millis(250),
            1024,
        );
        assert!(err.is_err());
        assert!(started.elapsed() < Duration::from_secs(3));
        let _ = done_tx.send(());
        let _ = slow_server.join();
    }
}
