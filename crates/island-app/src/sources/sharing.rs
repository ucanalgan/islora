//! Sending files to a phone over the local network. A small web server runs on
//! this computer only while a send is under way: it listens on the address of
//! the Wi-Fi or Ethernet adapter, answers only under a one-time token, and
//! stops once the files are down or nobody came for them.

use std::collections::HashSet;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, AsRawSocket};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::Builder;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use island_core::coverage::Coverage;
use island_core::firewall;
use island_core::http::{self, MAX_HEAD, Method, Route, Span};
use island_core::transfer::WAIT_MS;
use island_core::zip::{self, Crc32, DosTime};
use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation};
use windows::Networking::{HostName, HostNameType};
use windows::Win32::Foundation::{FILETIME, HANDLE, HWND, LPARAM, SYSTEMTIME, WPARAM};
use windows::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};
use windows::Win32::Networking::NetworkListManager::{
    INetworkConnection, INetworkListManager, NLM_NETWORK_CATEGORY_DOMAIN_AUTHENTICATED,
    NLM_NETWORK_CATEGORY_PRIVATE, NetworkListManager,
};
use windows::Win32::Networking::WinSock::{POLLRDNORM, SOCKET, WSAPOLLFD, WSAPoll};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_NAME_OPENED,
    GetFinalPathNameByHandleW,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::GUID;

use super::listing::{Item, MOST_NAME_BYTES};

pub const MSG_SHARING: u32 = WM_APP + 19;

const WIFI: u32 = 71;
const ETHERNET: u32 = 6;
const CHUNK: usize = 256 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Total time allowed to receive a complete HTTP request head (slow-loris guard).
const HEAD_DEADLINE: Duration = Duration::from_secs(10);
/// A phone that stops reading for this long has gone.
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
/// How often the listener looks whether the send is over. A connection to it
/// could wake it instead, but not once the network it listens on is gone.
const ACCEPT_STEP: Duration = Duration::from_millis(500);
const ACCEPT_RETRY: Duration = Duration::from_millis(50);
/// More at once would only be someone poking at the address.
const MOST_CONNECTIONS: usize = 8;

/// The network a phone has to join to reach this computer.
#[derive(PartialEq, Eq)]
pub struct LocalNetwork {
    pub address: Ipv4Addr,
    pub name: String,
    pub wifi: bool,
    /// Which of the firewall's profiles applies to it: public, private or domain.
    pub profile: u32,
}

/// The Wi-Fi or Ethernet connection in use, never a VPN, whose address a
/// phone on the same network cannot reach.
pub fn local_network() -> Option<LocalNetwork> {
    let profiles = NetworkInformation::GetConnectionProfiles().ok()?;
    let mut best: Option<(u8, GUID, String, bool)> = None;
    for profile in profiles {
        let level = profile
            .GetNetworkConnectivityLevel()
            .unwrap_or(NetworkConnectivityLevel::None);
        if level == NetworkConnectivityLevel::None {
            continue;
        }
        let Ok(adapter) = profile.NetworkAdapter() else {
            continue;
        };
        let kind = adapter.IanaInterfaceType().unwrap_or(0);
        if kind != WIFI && kind != ETHERNET {
            continue;
        }
        let wifi = kind == WIFI;
        // Wi-Fi first, as that is where phones are, and online ahead of local only.
        let online = matches!(
            level,
            NetworkConnectivityLevel::InternetAccess
                | NetworkConnectivityLevel::ConstrainedInternetAccess
        );
        let rank = u8::from(!wifi) * 2 + u8::from(!online);
        let Ok(id) = adapter.NetworkAdapterId() else {
            continue;
        };
        let name = profile
            .ProfileName()
            .map(|name| name.to_string())
            .unwrap_or_default();
        if best.as_ref().is_none_or(|(known, ..)| rank < *known) {
            best = Some((rank, id, name, wifi));
        }
    }
    let (_, id, name, wifi) = best?;
    Some(LocalNetwork {
        address: address_of(id)?,
        name,
        wifi,
        profile: profile_of(id),
    })
}

/// This computer only, for tests.
pub fn loopback() -> LocalNetwork {
    LocalNetwork {
        address: Ipv4Addr::LOCALHOST,
        name: "Bu bilgisayar".into(),
        wifi: false,
        profile: firewall::PRIVATE,
    }
}

fn address_of(adapter: GUID) -> Option<Ipv4Addr> {
    let hosts = NetworkInformation::GetHostNames().ok()?;
    hosts
        .into_iter()
        .filter_map(host_address)
        .find_map(|(address, owner)| {
            (owner == adapter && !address.is_link_local()).then_some(address)
        })
}

pub fn profile_at(address: Ipv4Addr) -> u32 {
    NetworkInformation::GetHostNames()
        .ok()
        .and_then(|hosts| {
            hosts
                .into_iter()
                .filter_map(host_address)
                .find_map(|(known, owner)| (address == known).then_some(owner))
        })
        .map_or(firewall::PUBLIC, profile_of)
}

fn host_address(host: HostName) -> Option<(Ipv4Addr, GUID)> {
    if host.Type().ok()? != HostNameType::Ipv4 {
        return None;
    }
    let owner = host
        .IPInformation()
        .ok()?
        .NetworkAdapter()
        .ok()?
        .NetworkAdapterId()
        .ok()?;
    let address = host.CanonicalName().ok()?.to_string().parse().ok()?;
    Some((address, owner))
}

/// The firewall profile of the adapter's network. Unknown counts as public,
/// the strictest.
fn profile_of(adapter: GUID) -> u32 {
    let check = || -> windows::core::Result<u32> {
        unsafe {
            let manager: INetworkListManager =
                CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)?;
            let connections = manager.GetNetworkConnections()?;
            loop {
                let mut next: [Option<INetworkConnection>; 1] = [None];
                let mut fetched = 0;
                connections.Next(&mut next, Some(&mut fetched))?;
                let Some(connection) = next[0].take().filter(|_| fetched == 1) else {
                    return Ok(firewall::PUBLIC);
                };
                if connection.GetAdapterId()? == adapter {
                    return Ok(match connection.GetNetwork()?.GetCategory()? {
                        NLM_NETWORK_CATEGORY_PRIVATE => firewall::PRIVATE,
                        NLM_NETWORK_CATEGORY_DOMAIN_AUTHENTICATED => firewall::DOMAIN,
                        _ => firewall::PUBLIC,
                    });
                }
            }
        }
    };
    check().unwrap_or(firewall::PUBLIC)
}

#[derive(Debug, PartialEq, Eq)]
pub enum SharingEvent {
    /// A phone opened the page, so it found its way to the computer.
    Visited,
    /// Bytes sent so far, of all the files together.
    Progress(u64),
    Paused {
        finished: usize,
    },
    Done,
    /// Nobody came for the files in time.
    Expired,
    Gone(String),
    Skipped(usize),
}

#[derive(PartialEq, Eq)]
enum Content {
    File(u64),
    Folder(Vec<(usize, u64, u64)>),
}

struct ItemProgress {
    coverage: Coverage,
    size: u64,
    content: Option<Content>,
    revision: u64,
    /// Counts the downloads of this item, to know the latest.
    started: u64,
    finished: bool,
}

struct ItemStates {
    items: Vec<ItemProgress>,
    total: u128,
    covered: u128,
    reported_gone: HashSet<String>,
    reported_skipped: bool,
    done_reported: bool,
}

impl ItemStates {
    fn finished_count(&self) -> usize {
        self.items.iter().filter(|item| item.finished).count()
    }
}

#[derive(Clone)]
pub struct Kept {
    offered: Arc<Vec<Item>>,
    states: Arc<Mutex<ItemStates>>,
}

impl Kept {
    fn new(offered: Arc<Vec<Item>>) -> Self {
        let items: Vec<_> = offered
            .iter()
            .map(|item| ItemProgress {
                coverage: Coverage::new(item.size()),
                size: item.size(),
                content: None,
                revision: 0,
                started: 0,
                finished: false,
            })
            .collect();
        let total = items.iter().map(|item| u128::from(item.size)).sum();
        Self {
            offered,
            states: Arc::new(Mutex::new(ItemStates {
                items,
                total,
                covered: 0,
                reported_gone: HashSet::new(),
                reported_skipped: false,
                done_reported: false,
            })),
        }
    }

    // Take the server's progress lock first when both locks are needed.
    fn states(&self) -> MutexGuard<'_, ItemStates> {
        self.states.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn finished_count(&self) -> usize {
        self.states().finished_count()
    }

    pub fn count(&self) -> usize {
        self.offered.len()
    }
}

struct Progress {
    downloads: usize,
    connections: usize,
    /// When the server gives up, unless a download is under way.
    deadline: Option<Instant>,
    reported_percent: u128,
}

struct Shared {
    token: String,
    kept: Kept,
    stop: AtomicBool,
    /// A phone got through, which is told once.
    visited: AtomicBool,
    progress: Mutex<Progress>,
    wake: Condvar,
    window: isize,
    events: Sender<SharingEvent>,
}

impl Shared {
    fn new(window: HWND, token: String, kept: Kept, events: Sender<SharingEvent>) -> Self {
        Self {
            token,
            kept,
            stop: AtomicBool::new(false),
            visited: AtomicBool::new(false),
            progress: Mutex::new(Progress {
                downloads: 0,
                connections: 0,
                deadline: Some(Instant::now() + Duration::from_millis(WAIT_MS)),
                reported_percent: 0,
            }),
            wake: Condvar::new(),
            window: window.0 as isize,
            events,
        }
    }

    fn progress(&self) -> MutexGuard<'_, Progress> {
        // Release guards and keep accounting even after another thread panics.
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn report(&self, event: SharingEvent) {
        if self.events.send(event).is_ok() && self.window != 0 {
            let _ = unsafe {
                PostMessageW(
                    Some(HWND(self.window as _)),
                    MSG_SHARING,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
        }
    }

    fn report_progress(&self, progress: &mut Progress, states: &ItemStates, always: bool) {
        let percent = (states.covered * 100)
            .checked_div(states.total)
            .unwrap_or(100);
        if always || percent != progress.reported_percent {
            progress.reported_percent = percent;
            self.report(SharingEvent::Progress(reported_bytes(states.covered)));
        }
    }

    fn report_gone(&self, name: &str) {
        let _progress = self.progress();
        if !self.stopped() && self.kept.states().reported_gone.insert(name.to_owned()) {
            self.report(SharingEvent::Gone(name.to_owned()));
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn check_running(&self) -> io::Result<()> {
        if self.stopped() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(())
    }
}

fn reported_bytes(bytes: u128) -> u64 {
    u64::try_from(bytes).unwrap_or(u64::MAX)
}

pub struct Sharing {
    pub url: String,
    shared: Arc<Shared>,
    address: SocketAddr,
    events: Receiver<SharingEvent>,
}

impl Sharing {
    pub fn start(
        window: HWND,
        items: Arc<Vec<Item>>,
        address: Ipv4Addr,
        kept: Option<Kept>,
    ) -> io::Result<Self> {
        let kept = match kept {
            Some(kept) if Arc::ptr_eq(&kept.offered, &items) => kept,
            Some(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "send items changed",
                ));
            }
            None => Kept::new(items),
        };
        let listener = TcpListener::bind((address, 0))?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let token = http::token(&random_bytes()?);
        let url = format!("http://{}:{}/{token}", address.ip(), address.port());
        let (sender, events) = channel();
        let shared = Arc::new(Shared::new(window, token, kept, sender));
        let accepting = shared.clone();
        Builder::new().spawn(move || accept(listener, accepting))?;
        let watching = shared.clone();
        if let Err(error) = Builder::new().spawn(move || watch(watching)) {
            stop(&shared);
            return Err(error);
        }
        Ok(Self {
            url,
            shared,
            address,
            events,
        })
    }

    pub fn events(&self) -> Vec<SharingEvent> {
        self.events.try_iter().collect()
    }

    pub fn keep(&self) -> Kept {
        self.shared.kept.clone()
    }

    pub fn retire(&self) -> bool {
        let progress = self.shared.progress();
        if progress.downloads != 0 {
            return false;
        }
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.wake.notify_all();
        true
    }

    pub fn close(&self) {
        stop(&self.shared);
    }

    pub fn active_progress(&self) -> Option<u64> {
        let progress = self.shared.progress();
        (progress.downloads != 0).then(|| reported_bytes(self.shared.kept.states().covered))
    }

    /// The current total may change once the server opens the files.
    pub fn total(&self) -> u64 {
        reported_bytes(self.shared.kept.states().total)
    }

    /// The bound IP and port, safe for diagnostics (contains no secret token).
    pub fn endpoint(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for Sharing {
    fn drop(&mut self) {
        self.close();
    }
}

/// Never waits: this runs on the island's own thread.
fn stop(shared: &Shared) {
    let _progress = shared.progress();
    shared.stop.store(true, Ordering::Relaxed);
    shared.wake.notify_all();
}

pub(super) fn random_bytes() -> io::Result<[u8; 13]> {
    let mut bytes = [0_u8; 13];
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .map_err(|error| io::Error::other(error.message()))?;
    Ok(bytes)
}

/// Random bytes from Windows' own generator, for names and passwords.
pub fn random(count: usize) -> Option<Vec<u8>> {
    let mut bytes = vec![0_u8; count];
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .ok()?;
    Some(bytes)
}

struct Connection(Arc<Shared>);

impl Connection {
    fn begin(shared: &Arc<Shared>) -> Option<Self> {
        let mut progress = shared.progress();
        if progress.connections >= MOST_CONNECTIONS || shared.stopped() {
            return None;
        }
        progress.connections += 1;
        Some(Self(shared.clone()))
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.0.progress().connections -= 1;
    }
}

/// Whether a connection came within `ACCEPT_STEP`.
pub(super) fn connection_waits(listener: &TcpListener) -> bool {
    let mut socket = [WSAPOLLFD {
        fd: SOCKET(listener.as_raw_socket() as usize),
        events: POLLRDNORM,
        revents: Default::default(),
    }];
    let ready = unsafe { WSAPoll(socket.as_mut_ptr(), 1, ACCEPT_STEP.as_millis() as i32) };
    if ready < 0 {
        // Without this a broken socket would keep a core busy.
        std::thread::sleep(ACCEPT_STEP);
    }
    ready > 0
}

fn accept(listener: TcpListener, shared: Arc<Shared>) {
    while !shared.stopped() {
        if !connection_waits(&listener) {
            continue;
        }
        let Ok((stream, _)) = listener.accept() else {
            std::thread::sleep(ACCEPT_RETRY);
            continue;
        };
        // An accepted socket takes this over from the listener.
        if stream.set_nonblocking(false).is_err() {
            continue;
        }
        let Some(connection) = Connection::begin(&shared) else {
            continue;
        };
        let _ = Builder::new().spawn(move || {
            let _ = serve(stream, &connection.0);
        });
    }
}

/// Stops the server at its deadline. A download under way holds it off.
fn watch(shared: Arc<Shared>) {
    let mut progress = shared.progress();
    while !shared.stopped() {
        match progress.deadline {
            Some(deadline) => {
                let wait = deadline.saturating_duration_since(Instant::now());
                if wait.is_zero() {
                    // Claim expiration before another download can start.
                    shared.stop.store(true, Ordering::Relaxed);
                    shared.report(SharingEvent::Expired);
                    return;
                }
                let (next, _) = shared
                    .wake
                    .wait_timeout(progress, wait)
                    .unwrap_or_else(PoisonError::into_inner);
                progress = next;
            }
            None => {
                progress = shared
                    .wake
                    .wait(progress)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
    }
}

fn read_head(stream: &mut TcpStream, stop: &AtomicBool) -> io::Result<String> {
    Ok(read_head_with_deadline(stream, Instant::now() + HEAD_DEADLINE, stop)?.text)
}

#[derive(Debug)]
pub(super) struct RequestHead {
    pub text: String,
    pub body_prefix: Vec<u8>,
}

pub(super) fn read_head_with_deadline(
    stream: &mut TcpStream,
    deadline: Instant,
    stop: &AtomicBool,
) -> io::Result<RequestHead> {
    let mut head = Vec::with_capacity(1024);
    let mut buffer = [0_u8; 1024];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "request head deadline exceeded",
            ));
        };
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "request head deadline exceeded",
            ));
        }
        stream.set_read_timeout(Some(remaining.min(READ_TIMEOUT)))?;
        let read = stream.read(&mut buffer)?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let search_from = head.len().saturating_sub(3);
        head.extend_from_slice(&buffer[..read]);
        if let Some(boundary) = head[search_from..]
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
        {
            let end = search_from + boundary + 4;
            if end <= MAX_HEAD {
                return Ok(RequestHead {
                    body_prefix: head.split_off(end),
                    text: String::from_utf8_lossy(&head).into_owned(),
                });
            }
        }
        if head.len() >= MAX_HEAD {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "head too long"));
        }
    }
}

fn serve(mut stream: TcpStream, shared: &Shared) -> io::Result<()> {
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
    let head = read_head(&mut stream, &shared.stop)?;
    respond(&mut stream, shared, &head)
}

fn respond(stream: &mut impl Write, shared: &Shared, head: &str) -> io::Result<()> {
    let Some(request) = http::parse_request(head) else {
        return answer(stream, 400, "text/plain", &[], Method::Get, b"");
    };
    if !matches!(request.method, Method::Get | Method::Head) {
        return answer(stream, 405, "text/plain", &[], request.method, b"");
    }
    match http::route(&request.path, &shared.token, shared.kept.count()) {
        Route::NotFound => answer(stream, 404, "text/plain", &[], request.method, b""),
        Route::Page => {
            if request.method != Method::Head && !shared.visited.swap(true, Ordering::Relaxed) {
                shared.report(SharingEvent::Visited);
            }
            let sizes: Vec<_> = shared
                .kept
                .states()
                .items
                .iter()
                .map(|item| item.size)
                .collect();
            let listed: Vec<_> = shared
                .kept
                .offered
                .iter()
                .zip(sizes)
                .map(|(item, size)| http::Offered {
                    name: item.name().to_owned(),
                    size,
                    is_folder: item.is_folder(),
                })
                .collect();
            let page = http::page(&shared.token, &listed, crate::i18n::current());
            html_answer(stream, 200, request.method, &page)
        }
        Route::File(index) => match &shared.kept.offered[index] {
            Item::File { path, name, .. } => send_file(stream, shared, index, path, name, &request),
            Item::Folder { name, .. } => send_zip(
                stream,
                shared,
                index..index + 1,
                &format!("{name}.zip"),
                request.method,
            ),
        },
        Route::All => send_zip(
            stream,
            shared,
            0..shared.kept.count(),
            "Islora.zip",
            request.method,
        ),
    }
}

pub(super) fn answer(
    stream: &mut impl Write,
    status: u16,
    kind: &str,
    extra: &[(&str, &str)],
    method: Method,
    body: &[u8],
) -> io::Result<()> {
    let mut headers = vec![
        ("Content-Type", kind.into()),
        ("Content-Length", body.len().to_string()),
    ];
    headers.extend(extra.iter().map(|&(name, value)| (name, value.to_owned())));
    stream.write_all(http::response_head(status, &headers).as_bytes())?;
    if method != Method::Head {
        stream.write_all(body)?;
    }
    Ok(())
}

fn html_answer(stream: &mut impl Write, status: u16, method: Method, page: &str) -> io::Result<()> {
    answer(
        stream,
        status,
        "text/html; charset=utf-8",
        &http::PAGE_HEADERS,
        method,
        page.as_bytes(),
    )
}

fn gone(stream: &mut impl Write, shared: &Shared, method: Method, name: &str) -> io::Result<()> {
    if method != Method::Head {
        shared.report_gone(name);
    }
    html_answer(
        stream,
        410,
        method,
        &http::gone_page(name, crate::i18n::current()),
    )
}

fn open_file(path: &Path) -> io::Result<(File, Metadata)> {
    let source = File::open(path)?;
    let metadata = source.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::other("download source is not a file"));
    }
    Ok((source, metadata))
}

fn modified_ticks(modified: SystemTime) -> Option<u64> {
    let elapsed = modified.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(elapsed.as_nanos() / 100).ok()
}

fn dos_time(modified: Option<SystemTime>) -> DosTime {
    // FILETIME counts 100 ns ticks from 1601 rather than 1970.
    const UNIX_START: u64 = 116_444_736_000_000_000;
    let Some(ticks) = modified.and_then(modified_ticks) else {
        return DosTime::new(1980, 1, 1, 0, 0, 0);
    };
    let ticks = ticks.saturating_add(UNIX_START);
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    // A ZIP holds the time as the clock showed it, without a time zone.
    let (mut utc, mut time) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let read = unsafe {
        FileTimeToSystemTime(&file_time, &mut utc)
            .and_then(|()| SystemTimeToTzSpecificLocalTime(None, &utc, &mut time))
    };
    if read.is_err() {
        return DosTime::new(2108, 1, 1, 0, 0, 0);
    }
    DosTime::new(
        time.wYear,
        time.wMonth as u8,
        time.wDay as u8,
        time.wHour as u8,
        time.wMinute as u8,
        time.wSecond as u8,
    )
}

fn send_file(
    stream: &mut impl Write,
    shared: &Shared,
    index: usize,
    path: &Path,
    name: &str,
    request: &http::Request,
) -> io::Result<()> {
    let download = (request.method != Method::Head)
        .then(|| Download::begin(shared))
        .transpose()?;
    let Ok((mut source, metadata)) = open_file(path) else {
        return gone(stream, shared, request.method, name);
    };
    let size = metadata.len();
    let modified = metadata.last_write_time();
    let etag = http::etag(size, modified);
    let range = http::resumable(request.range.as_deref(), request.if_range.as_deref(), &etag);
    let (status, first, length) = match http::parse_range(range, size) {
        Span::Whole => (200, 0, size),
        Span::Part { first, last } => (206, first, last - first + 1),
        Span::Unsatisfiable => {
            let head = http::response_head(
                416,
                &[
                    ("Content-Range", format!("bytes */{size}")),
                    ("Content-Length", "0".into()),
                    ("ETag", etag),
                ],
            );
            return stream.write_all(head.as_bytes());
        }
    };
    let mut headers = vec![
        ("Content-Type", http::content_type(name).to_owned()),
        ("Content-Length", length.to_string()),
        ("Content-Disposition", http::content_disposition(name)),
        ("Accept-Ranges", "bytes".to_owned()),
        ("ETag", etag),
    ];
    if status == 206 {
        let last = first + (length - 1);
        headers.push(("Content-Range", format!("bytes {first}-{last}/{size}")));
    }
    let head = http::response_head(status, &headers);
    let Some(download) = download else {
        return stream.write_all(head.as_bytes());
    };

    let whole = status == 200;
    let ticket = download.start([Offer {
        index,
        size,
        content: Content::File(modified),
        restart: whole,
        skipped: 0,
    }])?[0];
    stream.write_all(head.as_bytes())?;

    let _awake = Awake::new();
    source
        .seek(io::SeekFrom::Start(first))
        .inspect_err(|_| download.source_lost(name))?;
    let mut buffer = vec![0_u8; CHUNK];
    copy_payload(
        stream,
        &download,
        Payload {
            source: &mut source,
            name,
            ticket,
            unchanged: Some((size, modified)),
        },
        first,
        length,
        &mut buffer,
        None,
    )?;
    stream.flush()?;
    download.finish(ticket, whole);
    Ok(())
}

struct ZipSource<'a> {
    path: &'a Path,
    name: &'a str,
    offer: usize,
    first: u64,
    modified: u64,
}

struct Archive<'a> {
    plan: zip::Plan,
    sources: Vec<Option<ZipSource<'a>>>,
    offers: Vec<Offer>,
    roots: Vec<Option<Vec<u16>>>,
}

fn final_path(file: &File) -> io::Result<Vec<u16>> {
    let handle = HANDLE(file.as_raw_handle());
    let mut path = vec![0; 260];
    loop {
        // The opened name avoids extra permission checks on SMB ancestors.
        let len =
            unsafe { GetFinalPathNameByHandleW(handle, &mut path, FILE_NAME_OPENED) } as usize;
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        if len < path.len() {
            path.truncate(len);
            return Ok(path);
        }
        if len > usize::from(u16::MAX) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "final path too long",
            ));
        }
        path.resize(len + 1, 0);
    }
}

fn folder_path(root: &Path) -> io::Result<Vec<u16>> {
    let folder = OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(root)?;
    let metadata = folder.metadata()?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut path = final_path(&folder)?;
    if path.last() == Some(&u16::from(b'\\')) {
        path.pop();
    }
    Ok(path)
}

fn check_folder_file(file: &File, root: &[u16]) -> io::Result<()> {
    let path = final_path(file)?;
    if path.get(root.len()) == Some(&u16::from(b'\\'))
        && unsafe { CompareStringOrdinal(root, &path[..root.len()], true) } == CSTR_EQUAL
    {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ZIP source left the dropped folder",
        ))
    }
}

fn zip_entry(name: &str, size: u64, modified: Option<SystemTime>, is_folder: bool) -> zip::Entry {
    zip::Entry {
        name: name.to_owned(),
        size,
        modified: dos_time(modified),
        is_folder,
    }
}

impl<'a> Archive<'a> {
    fn prepare(
        shared: &'a Shared,
        indices: std::ops::Range<usize>,
    ) -> io::Result<Result<Self, &'a str>> {
        let mut offers = Vec::new();
        let mut entries = Vec::new();
        let mut sources = Vec::new();
        let mut roots = Vec::new();
        for index in indices {
            shared.check_running()?;
            let offer = offers.len();
            let (size, content, skipped, root) = match &shared.kept.offered[index] {
                Item::File { path, name, .. } => {
                    let Ok((_, info)) = open_file(path) else {
                        return Ok(Err(name));
                    };
                    let modified = info.last_write_time();
                    entries.push(zip_entry(name, info.len(), info.modified().ok(), false));
                    sources.push(Some(ZipSource {
                        path,
                        name,
                        offer,
                        first: 0,
                        modified,
                    }));
                    (info.len(), Content::File(modified), 0, None)
                }
                Item::Folder {
                    root,
                    entries: listed,
                    skipped,
                    ..
                } => {
                    let root = folder_path(root).ok();
                    let mut size = 0_u64;
                    let mut skipped = *skipped;
                    let mut files = Vec::new();
                    for (position, entry) in listed.iter().enumerate() {
                        shared.check_running()?;
                        if entry.is_folder {
                            entries.push(zip_entry(&entry.name, 0, entry.modified, true));
                            sources.push(None);
                            continue;
                        }
                        let Some(info) = root.as_deref().and_then(|root| {
                            let (file, info) = open_file(&entry.path).ok()?;
                            check_folder_file(&file, root).ok()?;
                            Some(info)
                        }) else {
                            skipped += 1;
                            continue;
                        };
                        let modified = info.last_write_time();
                        sources.push(Some(ZipSource {
                            path: &entry.path,
                            name: &entry.name,
                            offer,
                            first: size,
                            modified,
                        }));
                        size = size.checked_add(info.len()).ok_or_else(zip_too_large)?;
                        files.push((position, info.len(), modified));
                        entries.push(zip_entry(
                            &entry.name,
                            info.len(),
                            info.modified().ok(),
                            false,
                        ));
                    }
                    (size, Content::Folder(files), skipped, root)
                }
            };
            roots.push(root);
            offers.push(Offer {
                index,
                size,
                content,
                restart: true,
                skipped,
            });
        }
        // Leave room for both names, duplicate suffixes and all ZIP64 fields.
        let mut upper_bound = 128_u64;
        for entry in &entries {
            if entry.name.len() > MOST_NAME_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "ZIP name too long",
                ));
            }
            upper_bound = upper_bound
                .checked_add(entry.size)
                .and_then(|total| total.checked_add(2 * entry.name.len() as u64 + 256))
                .ok_or_else(zip_too_large)?;
        }
        Ok(Ok(Self {
            plan: zip::Plan::new(entries),
            sources,
            offers,
            roots,
        }))
    }
}

fn zip_too_large() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "ZIP length exceeds u64")
}

fn send_zip(
    stream: &mut impl Write,
    shared: &Shared,
    indices: std::ops::Range<usize>,
    name: &str,
    method: Method,
) -> io::Result<()> {
    let download = (method != Method::Head)
        .then(|| Download::begin(shared))
        .transpose()?;
    let archive = match Archive::prepare(shared, indices)? {
        Ok(archive) => archive,
        Err(missing) => return gone(stream, shared, method, missing),
    };
    let head = http::response_head(
        200,
        &[
            ("Content-Type", "application/zip".to_owned()),
            ("Content-Length", archive.plan.total_len().to_string()),
            ("Content-Disposition", http::content_disposition(name)),
            ("Accept-Ranges", "none".to_owned()),
        ],
    );
    let Some(download) = download else {
        return stream.write_all(head.as_bytes());
    };
    let mut archive = archive;
    let tickets = download.start(std::mem::take(&mut archive.offers))?;
    stream
        .write_all(head.as_bytes())
        .and_then(|()| stream_zip(stream, &download, &archive, &tickets))
        // A broken ZIP starts over, so none of its bytes count for later.
        .inspect_err(|_| download.forget(&tickets))?;
    for ticket in tickets {
        download.finish(ticket, true);
    }
    Ok(())
}

fn stream_zip(
    stream: &mut impl Write,
    download: &Download<'_>,
    archive: &Archive<'_>,
    tickets: &[Ticket],
) -> io::Result<()> {
    let _awake = Awake::new();
    let mut crcs = Vec::with_capacity(archive.sources.len());
    let mut buffer = vec![0_u8; CHUNK];
    for (index, (entry, source)) in archive
        .plan
        .entries()
        .iter()
        .zip(&archive.sources)
        .enumerate()
    {
        download.0.check_running()?;
        stream.write_all(&archive.plan.local_header(index))?;
        let mut crc = Crc32::new();
        if let Some(source) = source {
            let (mut file, info) =
                open_file(source.path).inspect_err(|_| download.source_lost(source.name))?;
            let root = archive.roots[source.offer].as_deref();
            if info.len() != entry.size
                || info.last_write_time() != source.modified
                || root.is_some_and(|root| check_folder_file(&file, root).is_err())
            {
                return Err(download.zip_changed(source.name));
            }
            copy_payload(
                stream,
                download,
                Payload {
                    source: &mut file,
                    name: source.name,
                    ticket: tickets[source.offer],
                    unchanged: None,
                },
                source.first,
                entry.size,
                &mut buffer,
                Some(&mut crc),
            )?;
            let extra = read_payload(download, &mut file, source.name, &mut buffer[..1])?;
            let current = file
                .metadata()
                .inspect_err(|_| download.source_lost(source.name))?;
            if extra != 0
                || current.len() != entry.size
                || current.last_write_time() != source.modified
            {
                return Err(download.zip_changed(source.name));
            }
        }
        let crc = crc.finish();
        crcs.push(crc);
        stream.write_all(&archive.plan.descriptor(index, crc))?;
    }
    download.0.check_running()?;
    stream.write_all(&archive.plan.ending(&crcs))?;
    stream.flush()
}

/// Keeps the computer from falling asleep, on the thread that holds it.
pub(super) struct Awake;

impl Awake {
    pub(super) fn new() -> Self {
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        Self
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

fn read_payload(
    download: &Download<'_>,
    source: &mut File,
    name: &str,
    buffer: &mut [u8],
) -> io::Result<usize> {
    loop {
        download.0.check_running()?;
        match source.read(buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => return result.inspect_err(|_| download.source_lost(name)),
        }
    }
}

struct Payload<'a> {
    source: &'a mut File,
    name: &'a str,
    ticket: Ticket,
    /// Size and time the file must still have when its last bytes go.
    unchanged: Option<(u64, u64)>,
}

fn copy_payload(
    stream: &mut impl Write,
    download: &Download<'_>,
    payload: Payload<'_>,
    mut offset: u64,
    mut left: u64,
    buffer: &mut [u8],
    mut crc: Option<&mut Crc32>,
) -> io::Result<()> {
    while left > 0 {
        let wanted = left.min(buffer.len() as u64) as usize;
        let read = read_payload(
            download,
            payload.source,
            payload.name,
            &mut buffer[..wanted],
        )?;
        if read == 0 {
            download.source_lost(payload.name);
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if left == read as u64
            && let Some(expected) = payload.unchanged
        {
            // Checked before the last bytes go, so that the phone sees a
            // changed file as a broken download and not as a good one.
            let current = payload
                .source
                .metadata()
                .inspect_err(|_| download.source_lost(payload.name))?;
            if (current.len(), current.last_write_time()) != expected {
                download.source_lost(payload.name);
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "download source changed",
                ));
            }
        }
        let mut bytes = &buffer[..read];
        if let Some(crc) = crc.as_deref_mut() {
            crc.update(bytes);
        }
        while !bytes.is_empty() {
            download.0.check_running()?;
            let written = match stream.write(bytes) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(written) => written,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            download.sent(payload.ticket, offset, written as u64);
            offset += written as u64;
            left -= written as u64;
            bytes = &bytes[written..];
        }
    }
    Ok(())
}

struct Offer {
    index: usize,
    size: u64,
    content: Content,
    restart: bool,
    skipped: usize,
}

#[derive(Clone, Copy)]
struct Ticket {
    index: usize,
    revision: u64,
    started: u64,
}

struct Download<'a>(&'a Shared);

impl<'a> Download<'a> {
    fn begin(shared: &'a Shared) -> io::Result<Self> {
        let mut progress = shared.progress();
        shared.check_running()?;
        let states = shared.kept.states();
        if states.done_reported {
            return Err(io::ErrorKind::Interrupted.into());
        }
        progress.downloads += 1;
        progress.deadline = None;
        shared.report_progress(&mut progress, &states, true);
        shared.wake.notify_all();
        Ok(Self(shared))
    }

    fn start(&self, offers: impl IntoIterator<Item = Offer>) -> io::Result<Vec<Ticket>> {
        let mut progress = self.0.progress();
        self.0.check_running()?;
        let mut states = self.0.kept.states();
        let (previous_total, previous_covered) = (states.total, states.covered);
        let mut tickets = Vec::new();
        let mut skipped = 0;
        for offer in offers {
            let item = &mut states.items[offer.index];
            let previous_size = item.size;
            let previous_covered = item.coverage.covered();
            if item.size != offer.size
                || item
                    .content
                    .as_ref()
                    .is_some_and(|old| *old != offer.content)
            {
                // An older response's offsets may describe different bytes.
                item.revision = item.revision.wrapping_add(1);
                item.size = offer.size;
                item.coverage = Coverage::new(offer.size);
                if item.finished {
                    item.coverage.add(0, offer.size);
                }
            } else if offer.restart && !item.finished {
                item.coverage.restart();
            }
            item.content = Some(offer.content);
            skipped += offer.skipped;
            item.started = item.started.wrapping_add(1);
            tickets.push(Ticket {
                index: offer.index,
                revision: item.revision,
                started: item.started,
            });
            let covered = item.coverage.covered();
            states.covered = states.covered - u128::from(previous_covered) + u128::from(covered);
            states.total = states.total - u128::from(previous_size) + u128::from(offer.size);
        }
        if skipped > 0 && !states.reported_skipped {
            states.reported_skipped = true;
            self.0.report(SharingEvent::Skipped(skipped));
        }
        if (states.total, states.covered) != (previous_total, previous_covered) {
            self.0.report_progress(&mut progress, &states, true);
        }
        Ok(tickets)
    }

    fn sent(&self, ticket: Ticket, offset: u64, bytes: u64) {
        let mut progress = self.0.progress();
        if self.0.stopped() {
            return;
        }
        let mut states = self.0.kept.states();
        let item = &mut states.items[ticket.index];
        if item.revision == ticket.revision {
            let before = item.coverage.covered();
            item.coverage.add(offset, bytes);
            states.covered += u128::from(item.coverage.covered() - before);
            self.0.report_progress(&mut progress, &states, false);
        }
    }

    fn finish(&self, ticket: Ticket, whole: bool) {
        let mut progress = self.0.progress();
        if self.0.stopped() {
            return;
        }
        let mut states = self.0.kept.states();
        let item = &mut states.items[ticket.index];
        if item.revision == ticket.revision {
            let before = item.coverage.covered();
            if whole {
                // A full response completed its item even if another request has since restarted it.
                item.coverage.add(0, item.size);
            }
            item.finished |= item.coverage.is_complete();
            states.covered += u128::from(item.coverage.covered() - before);
            self.0.report_progress(&mut progress, &states, false);
        }
    }

    fn forget(&self, tickets: &[Ticket]) {
        let _progress = self.0.progress();
        let mut states = self.0.kept.states();
        for ticket in tickets {
            let item = &mut states.items[ticket.index];
            // A later download, maybe on another address, counts on what is there.
            let latest = item.started == ticket.started;
            if latest && item.revision == ticket.revision && !item.finished {
                let covered = item.coverage.covered();
                item.coverage.restart();
                states.covered -= u128::from(covered);
            }
        }
    }

    fn source_lost(&self, name: &str) {
        self.0.report_gone(name);
    }

    fn zip_changed(&self, name: &str) -> io::Error {
        self.source_lost(name);
        io::Error::new(io::ErrorKind::InvalidData, "ZIP source changed")
    }
}

impl Drop for Download<'_> {
    fn drop(&mut self) {
        let mut progress = self.0.progress();
        progress.downloads -= 1;
        if progress.downloads != 0 {
            return;
        }
        progress.deadline = Some(Instant::now() + Duration::from_millis(WAIT_MS));
        self.0.wake.notify_all();
        if self.0.stopped() {
            return;
        }
        let mut states = self.0.kept.states();
        let finished = states.finished_count();
        if finished < states.items.len() {
            self.0.report(SharingEvent::Paused { finished });
        } else if !states.done_reported {
            states.done_reported = true;
            self.0.report(SharingEvent::Done);
        }
    }
}

/// How the island names the network, such as `Wi-Fi \u{b7} Ev`.
pub fn describe(network: &LocalNetwork) -> String {
    let kind = if network.wifi { "Wi-Fi" } else { "Ethernet" };
    if network.name.is_empty() {
        kind.to_owned()
    } else {
        format!("{kind} \u{b7} {}", network.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::listing::{Listed, tests::TempDir};
    use island_core::files::file_name;
    use std::fs;

    fn file(dir: &TempDir, name: &str, bytes: &[u8]) -> Item {
        let path = dir.0.join(name);
        fs::write(&path, bytes).unwrap();
        Item::File {
            path,
            name: name.to_owned(),
            size: bytes.len() as u64,
        }
    }

    fn folder(dir: &TempDir) -> Item {
        let root = dir.0.join("Docs");
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("empty")).unwrap();
        fs::write(root.join("blank.txt"), []).unwrap();
        fs::write(root.join("note.txt"), b"hello").unwrap();
        let entries = ["", "blank.txt", "empty", "note.txt"]
            .into_iter()
            .map(|leaf| {
                let path = root.join(leaf);
                let metadata = path.metadata().unwrap();
                Listed {
                    path,
                    name: if leaf.is_empty() {
                        "Docs".into()
                    } else {
                        format!("Docs/{leaf}")
                    },
                    size: if metadata.is_dir() { 0 } else { metadata.len() },
                    modified: metadata.modified().ok(),
                    is_folder: metadata.is_dir(),
                }
            })
            .collect();
        Item::Folder {
            root,
            name: "Docs".into(),
            entries,
            skipped: 0,
        }
    }

    fn share(items: Vec<Item>) -> (Shared, Receiver<SharingEvent>) {
        let (sender, receiver) = channel();
        (
            Shared::new(
                HWND::default(),
                "test".into(),
                Kept::new(Arc::new(items)),
                sender,
            ),
            receiver,
        )
    }

    fn request(shared: &Shared, target: &str, method: &str, headers: &str) -> Vec<u8> {
        let mut response = Vec::new();
        respond(
            &mut response,
            shared,
            &format!("{method} /test{target} HTTP/1.1\r\n{headers}\r\n"),
        )
        .unwrap();
        response
    }

    fn response_parts(bytes: &[u8]) -> (&str, &[u8]) {
        let split = bytes
            .windows(4)
            .position(|part| part == b"\r\n\r\n")
            .unwrap();
        (
            std::str::from_utf8(&bytes[..split]).unwrap(),
            &bytes[split + 4..],
        )
    }

    fn header<'a>(head: &'a str, name: &str) -> &'a str {
        head.lines()
            .filter_map(|line| line.split_once(": "))
            .find_map(|(key, value)| (key == name).then_some(value))
            .unwrap()
    }

    #[test]
    fn resumes_with_matching_or_missing_if_range_and_restarts_for_stale_etag() {
        let dir = TempDir::new();
        for validator in [Some(true), Some(false), None] {
            let (shared, events) = share(vec![file(&dir, "resume.txt", b"abcdef")]);
            let first = request(&shared, "/0", "GET", "Range: bytes=0-2\r\n");
            let (head, body) = response_parts(&first);
            assert!(head.starts_with("HTTP/1.1 206 "));
            assert_eq!(body, b"abc");
            assert_eq!(
                events.try_iter().collect::<Vec<_>>(),
                [
                    SharingEvent::Progress(0),
                    SharingEvent::Progress(3),
                    SharingEvent::Paused { finished: 0 },
                ]
            );
            let etag = header(head, "ETag");
            let range = match validator {
                Some(true) => format!("Range: bytes=3-\r\nIf-Range: {etag}\r\n"),
                Some(false) => "Range: bytes=3-\r\nIf-Range: \"stale\"\r\n".into(),
                None => "Range: bytes=3-\r\n".into(),
            };
            let second = request(&shared, "/0", "GET", &range);
            let (head, body) = response_parts(&second);
            assert_eq!(header(head, "ETag"), etag);
            let mut expected = vec![SharingEvent::Progress(3)];
            if validator == Some(false) {
                assert!(head.starts_with("HTTP/1.1 200 "));
                assert_eq!(body, b"abcdef");
                expected.push(SharingEvent::Progress(0));
            } else {
                assert!(head.starts_with("HTTP/1.1 206 "));
                assert_eq!(header(head, "Content-Range"), "bytes 3-5/6");
                assert_eq!(body, b"def");
            }
            expected.extend([SharingEvent::Progress(6), SharingEvent::Done]);
            assert_eq!(events.try_iter().collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn ranges_finish_in_reverse_order() {
        let dir = TempDir::new();
        let (shared, events) = share(vec![file(&dir, "ranges", b"abcdef")]);
        assert_eq!(
            response_parts(&request(&shared, "/0", "GET", "Range: bytes=3-5\r\n")).1,
            b"def"
        );
        assert!(
            events
                .try_iter()
                .any(|event| event == SharingEvent::Paused { finished: 0 })
        );
        assert_eq!(
            response_parts(&request(&shared, "/0", "GET", "Range: bytes=0-2\r\n")).1,
            b"abc"
        );
        assert_eq!(events.try_iter().last(), Some(SharingEvent::Done));
    }

    #[test]
    fn download_begin_refuses_after_done() {
        let dir = TempDir::new();
        let (shared, events) = share(vec![file(&dir, "done", b"x")]);
        request(&shared, "/0", "GET", "");
        assert_eq!(events.try_iter().last(), Some(SharingEvent::Done));
        assert!(Download::begin(&shared).is_err());
    }

    #[test]
    fn begin_reports_preparing_and_bodyless_requests_pause() {
        let dir = TempDir::new();
        let (shared, events) = share(vec![file(&dir, "gone", b"gone"), file(&dir, "range", b"x")]);
        fs::remove_file(dir.0.join("gone")).unwrap();
        let active = Download::begin(&shared).unwrap();
        assert_eq!(events.try_recv().ok(), Some(SharingEvent::Progress(0)));
        assert!(shared.progress().deadline.is_none());
        drop(active);
        assert_eq!(
            events.try_recv().ok(),
            Some(SharingEvent::Paused { finished: 0 })
        );
        for (target, headers, status) in [("/all", "", "410"), ("/1", "Range: bytes=9-\r\n", "416")]
        {
            assert!(
                response_parts(&request(&shared, target, "HEAD", headers))
                    .0
                    .contains(status)
            );
            assert!(events.try_recv().is_err());
            let mut writer = OnWrite {
                bytes: Vec::new(),
                writes: 0,
                at: 1,
                hook: Some(|| {
                    assert_eq!(events.try_recv().ok(), Some(SharingEvent::Progress(0)));
                    assert!(shared.progress().deadline.is_none());
                }),
            };
            respond(
                &mut writer,
                &shared,
                &format!("GET /test{target} HTTP/1.1\r\n{headers}\r\n"),
            )
            .unwrap();
            assert!(response_parts(&writer.bytes).0.contains(status));
            assert_eq!(
                events.try_iter().last(),
                Some(SharingEvent::Paused { finished: 0 })
            );
        }
    }

    fn set_modified(path: &Path, time: SystemTime) {
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }

    #[test]
    fn pre_epoch_filetimes_have_distinct_etags() {
        let dir = TempDir::new();
        let (shared, _) = share(vec![file(&dir, "old", b"x")]);
        let path = dir.0.join("old");
        let times = [
            Duration::from_secs(31_536_000),
            Duration::from_secs(63_072_000),
        ];
        let tags = times.map(|age| {
            set_modified(&path, UNIX_EPOCH - age);
            let response = request(&shared, "/0", "HEAD", "");
            header(response_parts(&response).0, "ETag").to_owned()
        });
        assert_ne!(tags[0], tags[1]);
    }

    #[test]
    fn stale_whole_response_cannot_finish_new_content() {
        let dir = TempDir::new();
        let (shared, events) = share(vec![file(&dir, "old", b"x")]);
        let old = Download::begin(&shared).unwrap();
        let offer = |size| {
            [Offer {
                index: 0,
                size,
                content: Content::File(0),
                restart: true,
                skipped: 0,
            }]
        };
        let old_ticket = old.start(offer(1)).unwrap()[0];
        let new = Download::begin(&shared).unwrap();
        let new_ticket = new.start(offer(2)).unwrap()[0];
        old.finish(old_ticket, true);
        assert!(!shared.kept.states().items[0].finished);
        assert_eq!(shared.kept.states().covered, 0);
        new.finish(new_ticket, true);
        drop(old);
        drop(new);
        assert_eq!(events.try_iter().last(), Some(SharingEvent::Done));
    }

    struct BreakBody {
        head_sent: bool,
        remaining: usize,
    }

    impl Write for BreakBody {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if !self.head_sent {
                self.head_sent = true;
                return Ok(bytes.len());
            }
            let sent = bytes.len().min(self.remaining);
            if sent == 0 {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            self.remaining -= sent;
            Ok(sent)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn restart_after_a_broken_body_reports_the_lower_percentage_then_done() {
        let dir = TempDir::new();
        let (shared, events) = share(vec![file(&dir, "again.txt", b"abcdefgh")]);
        let mut broken = BreakBody {
            head_sent: false,
            remaining: 4,
        };
        let error = respond(&mut broken, &shared, "GET /test/0 HTTP/1.1\r\n\r\n").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(
            events.try_iter().collect::<Vec<_>>(),
            [
                SharingEvent::Progress(0),
                SharingEvent::Progress(4),
                SharingEvent::Paused { finished: 0 },
            ]
        );
        let _ = request(&shared, "/0", "GET", "");
        assert_eq!(
            events.try_iter().collect::<Vec<_>>(),
            [
                SharingEvent::Progress(4),
                SharingEvent::Progress(0),
                SharingEvent::Progress(8),
                SharingEvent::Done,
            ]
        );
    }

    struct OnWrite<F> {
        bytes: Vec<u8>,
        writes: usize,
        at: usize,
        hook: Option<F>,
    }

    impl<F: FnOnce()> Write for OnWrite<F> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            if self.writes == self.at {
                self.hook.take().unwrap()();
            }
            self.bytes.write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn an_overlapping_download_keeps_done_waiting_until_both_return() {
        let dir = TempDir::new();
        let (shared, events) = share(vec![file(&dir, "both.txt", b"abc")]);
        let mut slow = OnWrite {
            bytes: Vec::new(),
            writes: 0,
            at: 2,
            hook: Some(|| {
                let fast = request(&shared, "/0", "GET", "");
                assert_eq!(response_parts(&fast).1, b"abc");
                assert!(shared.kept.states().items[0].finished);
                assert_eq!(shared.progress().downloads, 1);
                assert!(shared.progress().deadline.is_none());
                assert_eq!(
                    events.try_iter().collect::<Vec<_>>(),
                    [
                        SharingEvent::Progress(0),
                        SharingEvent::Progress(0),
                        SharingEvent::Progress(3),
                    ]
                );
            }),
        };
        respond(&mut slow, &shared, "GET /test/0 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(response_parts(&slow.bytes).1, b"abc");
        assert_eq!(events.try_iter().collect::<Vec<_>>(), [SharingEvent::Done]);
        let mut blocked = Vec::new();
        assert!(respond(&mut blocked, &shared, "GET /test/0 HTTP/1.1\r\n\r\n").is_err());
        assert!(blocked.is_empty());
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn completing_one_file_pauses_with_the_finished_count() {
        let dir = TempDir::new();
        let (shared, events) = share(vec![file(&dir, "a", b"1"), file(&dir, "b", b"2")]);
        let _ = request(&shared, "/0", "GET", "");
        assert_eq!(
            events.try_iter().collect::<Vec<_>>(),
            [
                SharingEvent::Progress(0),
                SharingEvent::Progress(1),
                SharingEvent::Paused { finished: 1 },
            ]
        );
        assert!(shared.progress().deadline.is_some());
        let _ = request(&shared, "/1", "GET", "");
        assert_eq!(
            events.try_iter().collect::<Vec<_>>(),
            [
                SharingEvent::Progress(1),
                SharingEvent::Progress(2),
                SharingEvent::Done,
            ]
        );
    }

    fn u16_at(bytes: &[u8], at: usize) -> usize {
        u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()) as usize
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    // Test fixtures use stored entries small enough for ordinary ZIP fields.
    fn zip_entries(bytes: &[u8]) -> Vec<(&str, &[u8], u32)> {
        let end = bytes.len() - 22;
        assert_eq!(u32_at(bytes, end), 0x0605_4b50);
        let mut central = u32_at(bytes, end + 16) as usize;
        let mut entries = Vec::new();
        for _ in 0..u16_at(bytes, end + 10) {
            assert_eq!(u32_at(bytes, central), 0x0201_4b50);
            let size = u32_at(bytes, central + 24) as usize;
            let crc = u32_at(bytes, central + 16);
            let name_len = u16_at(bytes, central + 28);
            let name = &bytes[central + 46..central + 46 + name_len];
            let local = u32_at(bytes, central + 42) as usize;
            assert_eq!(u32_at(bytes, local), 0x0403_4b50);
            assert_eq!(&bytes[local + 30..local + 30 + name_len], name);
            let start = local + 30 + name_len + u16_at(bytes, local + 28);
            if !name.ends_with(b"/") {
                assert_eq!(u32_at(bytes, start + size), 0x0807_4b50);
                assert_eq!(u32_at(bytes, start + size + 4), crc);
                assert_eq!(u32_at(bytes, start + size + 8) as usize, size);
            }
            entries.push((
                std::str::from_utf8(name).unwrap(),
                &bytes[start..start + size],
                crc,
            ));
            central += 46 + name_len + u16_at(bytes, central + 30) + u16_at(bytes, central + 32);
        }
        assert_eq!(central, end);
        entries
    }

    #[test]
    fn zip_of_two_files_and_a_folder_has_the_exact_length_and_crc() {
        let dir = TempDir::new();
        let (shared, events) = share(vec![
            file(&dir, "a.txt", b"abc"),
            file(&dir, "b.txt", b"123456789"),
            folder(&dir),
        ]);
        let zip = request(&shared, "/all", "GET", "Range: bytes=9-\r\n");
        let (head, body) = response_parts(&zip);
        assert!(head.starts_with("HTTP/1.1 200 "));
        assert_eq!(header(head, "Accept-Ranges"), "none");
        assert_eq!(header(head, "Content-Type"), "application/zip");
        assert!(header(head, "Content-Disposition").contains("filename=\"Islora.zip\""));
        assert_eq!(
            header(head, "Content-Length").parse::<usize>().unwrap(),
            body.len()
        );
        assert_eq!(
            zip_entries(body),
            [
                ("a.txt", &b"abc"[..], 0x3524_41c2),
                ("b.txt", &b"123456789"[..], 0xcbf4_3926),
                ("Docs/", &b""[..], 0),
                ("Docs/blank.txt", &b""[..], 0),
                ("Docs/empty/", &b""[..], 0),
                ("Docs/note.txt", &b"hello"[..], 0x3610_a686),
            ]
        );
        assert_eq!(
            events.try_iter().collect::<Vec<_>>(),
            [
                SharingEvent::Progress(0),
                SharingEvent::Progress(3),
                SharingEvent::Progress(12),
                SharingEvent::Progress(17),
                SharingEvent::Done,
            ]
        );
    }

    #[test]
    fn a_top_level_file_that_vanished_returns_gone_for_both_routes() {
        let dir = TempDir::new();
        let (shared, events) = share(vec![
            file(&dir, "removed.txt", b"lost"),
            file(&dir, "b", b"b"),
        ]);
        fs::remove_file(dir.0.join("removed.txt")).unwrap();
        for (attempt, target) in ["/0", "/all"].into_iter().enumerate() {
            let response = request(&shared, target, "GET", "");
            let (head, body) = response_parts(&response);
            assert!(head.starts_with("HTTP/1.1 410 "));
            assert_eq!(header(head, "Referrer-Policy"), "no-referrer");
            assert!(std::str::from_utf8(body).unwrap().contains("removed.txt"));
            let mut expected = vec![SharingEvent::Progress(0)];
            if attempt == 0 {
                expected.push(SharingEvent::Gone("removed.txt".into()));
            }
            expected.push(SharingEvent::Paused { finished: 0 });
            assert_eq!(events.try_iter().collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn a_missing_folder_file_is_skipped_once_and_progress_uses_the_zip_payload() {
        let dir = TempDir::new();
        let (shared, events) = share(vec![folder(&dir), file(&dir, "other", b"x")]);
        fs::remove_file(dir.0.join("Docs/note.txt")).unwrap();
        for attempt in 0..2 {
            let zip = request(&shared, "/0", "GET", "");
            let (head, body) = response_parts(&zip);
            assert!(header(head, "Content-Disposition").contains("filename=\"Docs.zip\""));
            assert_eq!(
                zip_entries(body),
                [
                    ("Docs/", &b""[..], 0),
                    ("Docs/blank.txt", &b""[..], 0),
                    ("Docs/empty/", &b""[..], 0)
                ]
            );
            assert_eq!(shared.kept.states().total, 1);
            assert!(shared.kept.states().items[0].finished);
            let expected = if attempt == 0 {
                vec![
                    SharingEvent::Progress(0),
                    SharingEvent::Skipped(1),
                    SharingEvent::Progress(0),
                    SharingEvent::Paused { finished: 1 },
                ]
            } else {
                vec![
                    SharingEvent::Progress(0),
                    SharingEvent::Paused { finished: 1 },
                ]
            };
            assert_eq!(events.try_iter().collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn zip_aborts_when_a_file_changes_length_during_streaming() {
        let dir = TempDir::new();
        for new_length in [CHUNK, CHUNK * 3] {
            let name = "changing.txt";
            let (shared, events) = share(vec![
                file(&dir, name, &vec![b'a'; CHUNK * 2]),
                file(&dir, "b", b"b"),
            ]);
            let mut writer = OnWrite {
                bytes: Vec::new(),
                writes: 0,
                at: 3,
                hook: Some(|| {
                    fs::OpenOptions::new()
                        .write(true)
                        .open(dir.0.join(name))
                        .unwrap()
                        .set_len(new_length as u64)
                        .unwrap();
                }),
            };
            assert!(respond(&mut writer, &shared, "GET /test/all HTTP/1.1\r\n\r\n").is_err());
            let (head, body) = response_parts(&writer.bytes);
            assert!(head.starts_with("HTTP/1.1 200 "));
            assert!(body.len() < header(head, "Content-Length").parse().unwrap());
            let events: Vec<_> = events.try_iter().collect();
            assert!(events.contains(&SharingEvent::Gone(name.into())));
            assert_eq!(events.last(), Some(&SharingEvent::Paused { finished: 0 }));
            assert!(shared.kept.states().items.iter().all(|item| !item.finished));
        }
    }

    #[test]
    fn zip_detects_same_length_changes_at_open_and_after_payload() {
        let dir = TempDir::new();
        let name = "zip-changes";
        let path = dir.0.join(name);
        for write in [2, 3] {
            let (shared, events) = share(vec![file(&dir, name, b"old"), file(&dir, "other", b"x")]);
            set_modified(&path, UNIX_EPOCH + Duration::from_secs(10));
            let mut writer = OnWrite {
                bytes: Vec::new(),
                writes: 0,
                at: write,
                hook: Some(|| set_modified(&path, UNIX_EPOCH + Duration::from_secs(20))),
            };
            assert!(respond(&mut writer, &shared, "GET /test/all HTTP/1.1\r\n\r\n").is_err());
            let (head, body) = response_parts(&writer.bytes);
            assert!(body.len() < header(head, "Content-Length").parse().unwrap());
            let events: Vec<_> = events.try_iter().collect();
            assert!(events.contains(&SharingEvent::Gone(name.into())));
            assert_eq!(events.last(), Some(&SharingEvent::Paused { finished: 0 }));
        }
    }

    #[test]
    fn a_file_that_changes_on_the_way_reaches_the_phone_cut_short() {
        let dir = TempDir::new();
        let name = "file-changes";
        let (shared, events) = share(vec![file(&dir, name, &vec![b'x'; CHUNK + 5])]);
        let mut writer = OnWrite {
            bytes: Vec::new(),
            writes: 0,
            at: 2,
            hook: Some(|| set_modified(&dir.0.join(name), UNIX_EPOCH)),
        };
        assert!(respond(&mut writer, &shared, "GET /test/0 HTTP/1.1\r\n\r\n").is_err());
        assert_eq!(response_parts(&writer.bytes).1.len(), CHUNK);
        assert!(!shared.kept.states().items[0].finished);
        assert_eq!(
            events.try_iter().last(),
            Some(SharingEvent::Paused { finished: 0 })
        );
    }

    #[test]
    fn a_broken_zip_leaves_nothing_that_a_small_range_could_finish() {
        let dir = TempDir::new();
        let (shared, events) = share(vec![file(&dir, "a", b"abc"), file(&dir, "b", b"def")]);
        let stop = shared.kept.clone();
        let second = dir.0.join("b");
        let mut writer = OnWrite {
            bytes: Vec::new(),
            writes: 0,
            at: 3,
            hook: Some(|| set_modified(&second, UNIX_EPOCH)),
        };
        assert!(respond(&mut writer, &shared, "GET /test/all HTTP/1.1\r\n\r\n").is_err());
        assert_eq!(stop.states().covered, 0);
        request(&shared, "/0", "GET", "Range: bytes=0-0\r\n");
        assert_eq!(stop.finished_count(), 0);
        assert_eq!(
            events.try_iter().last(),
            Some(SharingEvent::Paused { finished: 0 })
        );
    }

    #[test]
    fn a_broken_zip_leaves_a_later_download_its_bytes() {
        let dir = TempDir::new();
        let (shared, events) = share(vec![file(&dir, "a", b"abcdef")]);
        let offer = |restart| {
            [Offer {
                index: 0,
                size: 6,
                content: Content::File(1),
                restart,
                skipped: 0,
            }]
        };
        let zip = Download::begin(&shared).unwrap();
        let old = zip.start(offer(true)).unwrap();
        let range = Download::begin(&shared).unwrap();
        let new = range.start(offer(false)).unwrap()[0];
        range.sent(new, 0, 3);
        zip.forget(&old);
        assert_eq!(shared.kept.states().covered, 3);
        range.sent(new, 3, 3);
        range.finish(new, false);
        drop(zip);
        drop(range);
        assert_eq!(events.try_iter().last(), Some(SharingEvent::Done));
    }

    #[test]
    fn zip_rejects_an_escaped_folder_file_at_planning_and_open() {
        use crate::sources::listing::tests::junction;

        for during_stream in [false, true] {
            let dir = TempDir::new();
            let mut item = folder(&dir);
            let nested = dir.0.join("Docs/empty");
            let outside = dir.0.join("Docs-outside");
            fs::create_dir(&outside).unwrap();
            let secret = outside.join("secret");
            fs::write(&secret, b"hidden").unwrap();
            let stamp = UNIX_EPOCH + Duration::from_secs(20);
            set_modified(&secret, stamp);
            let path = nested.join("secret");
            fs::write(&path, b"public").unwrap();
            set_modified(&path, stamp);
            if let Item::Folder { entries, .. } = &mut item {
                entries.push(Listed {
                    path,
                    name: "Docs/empty/secret".into(),
                    size: 6,
                    modified: Some(stamp),
                    is_folder: false,
                });
            }
            let (shared, events) = share(vec![item]);
            let swap = || {
                fs::remove_file(nested.join("secret")).unwrap();
                fs::remove_dir(&nested).unwrap();
                junction(&nested, &outside);
            };
            if during_stream {
                let mut writer = OnWrite {
                    bytes: Vec::new(),
                    writes: 0,
                    at: 1,
                    hook: Some(swap),
                };
                assert!(respond(&mut writer, &shared, "GET /test/0 HTTP/1.1\r\n\r\n").is_err());
                assert!(!writer.bytes.windows(6).any(|bytes| bytes == b"hidden"));
                let events: Vec<_> = events.try_iter().collect();
                assert!(events.contains(&SharingEvent::Gone("Docs/empty/secret".into())));
                assert_eq!(events.last(), Some(&SharingEvent::Paused { finished: 0 }));
            } else {
                swap();
                let response = request(&shared, "/0", "GET", "");
                assert!(response_parts(&response).0.starts_with("HTTP/1.1 200 "));
                assert!(
                    zip_entries(response_parts(&response).1)
                        .iter()
                        .all(|(name, _, _)| *name != "Docs/empty/secret")
                );
                assert!(
                    events
                        .try_iter()
                        .any(|event| event == SharingEvent::Skipped(1))
                );
            }
        }
    }

    #[test]
    fn head_does_not_complete_files_report_skips_or_change_total() {
        let dir = TempDir::new();
        let empty = file(&dir, "empty.txt", b"");
        let missing = file(&dir, "replaced.txt", b"abc");
        let (shared, events) = share(vec![empty, missing, folder(&dir)]);
        fs::remove_file(dir.0.join("replaced.txt")).unwrap();
        fs::create_dir(dir.0.join("replaced.txt")).unwrap();
        fs::remove_file(dir.0.join("Docs/note.txt")).unwrap();
        let active = Download::begin(&shared).unwrap();
        assert_eq!(events.try_recv().ok(), Some(SharingEvent::Progress(0)));
        for (target, status) in [("/0", 200), ("/1", 410), ("/2", 200), ("/all", 410)] {
            let head = request(&shared, target, "HEAD", "");
            let (head, body) = response_parts(&head);
            assert!(head.starts_with(&format!("HTTP/1.1 {status} ")));
            assert!(body.is_empty());
        }
        assert!(events.try_recv().is_err());
        {
            let progress = shared.progress();
            let states = shared.kept.states();
            assert_eq!(progress.downloads, 1);
            assert_eq!(states.total, 8);
            assert!(progress.deadline.is_none());
            assert!(!states.reported_skipped);
            assert!(states.items.iter().all(|item| !item.finished));
        }
        let _ = request(&shared, "/0", "GET", "");
        assert!(shared.kept.states().items[0].finished);
        assert_eq!(
            events.try_iter().collect::<Vec<_>>(),
            [SharingEvent::Progress(0)]
        );
        drop(active);
        assert_eq!(
            events.try_iter().collect::<Vec<_>>(),
            [SharingEvent::Paused { finished: 1 }]
        );

        let page = request(&shared, "", "HEAD", "");
        assert!(response_parts(&page).1.is_empty());
        assert!(events.try_recv().is_err());
        let get = request(&shared, "", "GET", "");
        assert_eq!(response_parts(&page).0, response_parts(&get).0);
        assert_eq!(
            events.try_iter().collect::<Vec<_>>(),
            [SharingEvent::Visited]
        );
    }

    fn get(sharing: &Sharing, path: &str) -> Vec<u8> {
        network_get(sharing, path, "")
    }

    fn network_get(sharing: &Sharing, path: &str, headers: &str) -> Vec<u8> {
        let mut stream = TcpStream::connect(sharing.endpoint()).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .write_all(
                format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{headers}\r\n").as_bytes(),
            )
            .unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).unwrap();
        response
    }

    #[test]
    fn real_requests_serve_page_and_zip_only_under_the_token() {
        let dir = TempDir::new();
        let items = Arc::new(vec![file(&dir, "a", b"abc"), file(&dir, "b", b"")]);
        let sharing = Sharing::start(HWND::default(), items, Ipv4Addr::LOCALHOST, None).unwrap();
        let token = file_name(&sharing.url);
        let page = get(&sharing, &format!("/{token}"));
        let (head, body) = response_parts(&page);
        assert!(head.starts_with("HTTP/1.1 200 "));
        for (name, value) in http::PAGE_HEADERS {
            assert_eq!(header(head, name), value);
        }
        assert!(
            std::str::from_utf8(body)
                .unwrap()
                .contains(&format!("/{token}/all/Islora.zip"))
        );
        let wrong = get(&sharing, "/wrong/all");
        assert!(response_parts(&wrong).0.starts_with("HTTP/1.1 404 "));
        let zip = get(&sharing, &format!("/{token}/all"));
        assert_eq!(
            zip_entries(response_parts(&zip).1),
            [("a", &b"abc"[..], 0x3524_41c2), ("b", &b""[..], 0)]
        );
        assert_eq!(sharing.keep().finished_count(), 2);
    }

    #[test]
    fn finished_files_survive_a_server_restart_and_the_total_tracks_open_files() {
        let dir = TempDir::new();
        let items = Arc::new(vec![file(&dir, "a", b"abc"), file(&dir, "b", b"b")]);
        let sharing =
            Sharing::start(HWND::default(), items.clone(), Ipv4Addr::LOCALHOST, None).unwrap();
        let a = get(&sharing, &format!("/{}/0", file_name(&sharing.url)));
        assert_eq!(response_parts(&a).1, b"abc");
        let kept = sharing.keep();
        assert_eq!(kept.finished_count(), 1);
        assert_eq!(kept.count(), 2);
        assert!(!kept.states().items[1].finished);
        drop(sharing);

        let sharing = Sharing::start(
            HWND::default(),
            items.clone(),
            Ipv4Addr::LOCALHOST,
            Some(kept),
        )
        .unwrap();
        assert_eq!(sharing.keep().finished_count(), 1);
        assert!(sharing.keep().states().items[0].finished);
        fs::write(dir.0.join("b"), b"hello").unwrap();
        let b = get(&sharing, &format!("/{}/1", file_name(&sharing.url)));
        assert_eq!(response_parts(&b).1, b"hello");
        assert_eq!(sharing.total(), 8);
        assert_eq!(
            sharing.events(),
            [
                SharingEvent::Progress(3),
                SharingEvent::Progress(3),
                SharingEvent::Progress(8),
                SharingEvent::Done,
            ]
        );
        let kept = sharing.keep();
        assert_eq!(kept.finished_count(), 2);
        drop(sharing);
        let sharing =
            Sharing::start(HWND::default(), items, Ipv4Addr::LOCALHOST, Some(kept)).unwrap();
        assert!(sharing.events().is_empty());
    }

    #[test]
    fn partial_file_and_its_version_survive_a_new_address() {
        let dir = TempDir::new();
        let items = Arc::new(vec![file(&dir, "a", b"a")]);
        let first =
            Sharing::start(HWND::default(), items.clone(), Ipv4Addr::LOCALHOST, None).unwrap();
        fs::write(dir.0.join("a"), b"abcdef").unwrap();
        let path = format!("/{}/0", file_name(&first.url));
        let response = network_get(&first, &path, "Range: bytes=0-2\r\n");
        let (head, body) = response_parts(&response);
        assert_eq!(body, b"abc");
        assert_eq!(
            first.events().last(),
            Some(&SharingEvent::Paused { finished: 0 })
        );
        assert!(first.retire());
        let second = Sharing::start(
            HWND::default(),
            items,
            Ipv4Addr::new(127, 0, 0, 2),
            Some(first.keep()),
        )
        .unwrap();
        assert_ne!(second.endpoint().ip(), first.endpoint().ip());
        assert_eq!(second.total(), 6);
        {
            let kept = second.keep();
            let states = kept.states();
            assert_eq!(states.items[0].revision, 1);
            assert!(matches!(states.items[0].content, Some(Content::File(_))));
        }
        let path = format!("/{}/0", file_name(&second.url));
        let response = network_get(
            &second,
            &path,
            &format!("Range: bytes=3-\r\nIf-Range: {}\r\n", header(head, "ETag")),
        );
        assert_eq!(response_parts(&response).1, b"def");
        assert_eq!(
            second.events(),
            [
                SharingEvent::Progress(3),
                SharingEvent::Progress(6),
                SharingEvent::Done
            ]
        );
    }

    #[test]
    fn retirement_waits_for_a_download_and_blocks_later_begins() {
        let dir = TempDir::new();
        let items = Arc::new(vec![file(&dir, "a", b"abc")]);
        let server = Sharing::start(HWND::default(), items, Ipv4Addr::LOCALHOST, None).unwrap();
        let mut writer = OnWrite {
            bytes: Vec::new(),
            writes: 0,
            at: 1,
            hook: Some(|| {
                assert!(!server.retire());
                assert_eq!(server.active_progress(), Some(0));
            }),
        };
        let token = file_name(&server.url);
        respond(
            &mut writer,
            &server.shared,
            &format!("GET /{token}/0 HTTP/1.1\r\nRange: bytes=0-0\r\n\r\n"),
        )
        .unwrap();
        assert_eq!(response_parts(&writer.bytes).1, b"a");
        assert_eq!(
            server.events().last(),
            Some(&SharingEvent::Paused { finished: 0 })
        );
        assert!(server.retire());
        assert!(Download::begin(&server.shared).is_err());
    }

    #[test]
    fn skip_totals_and_gone_names_are_reported_once_across_servers() {
        let dir = TempDir::new();
        let other = TempDir::new();
        let gone = file(&dir, "gone", b"x");
        let later = file(&dir, "later", b"y");
        let mut first_folder = folder(&dir);
        if let Item::Folder { skipped, .. } = &mut first_folder {
            *skipped = 1;
        }
        let items = Arc::new(vec![first_folder, folder(&other), gone, later]);
        let first =
            Sharing::start(HWND::default(), items.clone(), Ipv4Addr::LOCALHOST, None).unwrap();
        fs::remove_file(dir.0.join("gone")).unwrap();
        fs::remove_file(dir.0.join("Docs/note.txt")).unwrap();
        fs::remove_file(other.0.join("Docs/blank.txt")).unwrap();
        let token = file_name(&first.url);
        let _ = get(&first, &format!("/{token}/2"));
        // Restore this file so the full ZIP can report skips from both folders.
        fs::write(dir.0.join("gone"), b"x").unwrap();
        let mut broken = BreakBody {
            head_sent: false,
            remaining: 0,
        };
        let error = respond(
            &mut broken,
            &first.shared,
            &format!("GET /{token}/all HTTP/1.1\r\n\r\n"),
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        let notices = |events: Vec<SharingEvent>| {
            events
                .into_iter()
                .filter(|event| matches!(event, SharingEvent::Gone(_) | SharingEvent::Skipped(_)))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            notices(first.events()),
            [SharingEvent::Gone("gone".into()), SharingEvent::Skipped(3)]
        );
        assert!(first.retire());
        let second = Sharing::start(
            HWND::default(),
            items,
            Ipv4Addr::LOCALHOST,
            Some(first.keep()),
        )
        .unwrap();
        let token = file_name(&second.url);
        fs::remove_file(dir.0.join("gone")).unwrap();
        fs::remove_file(dir.0.join("later")).unwrap();
        let _ = get(&second, &format!("/{token}/2"));
        let _ = get(&second, &format!("/{token}/3"));
        let _ = get(&second, &format!("/{token}/0"));
        assert_eq!(
            notices(second.events()),
            [SharingEvent::Gone("later".into())]
        );
    }

    #[test]
    fn slow_loris_head_is_cut_off_by_overall_deadline() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = AtomicBool::new(false);
        let client = std::thread::spawn(move || {
            if let Ok(mut stream) = TcpStream::connect(addr) {
                for _ in 0..20 {
                    if stream.write_all(b"X").is_err() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(30));
                }
            }
        });
        let (mut server_stream, _) = listener.accept().unwrap();
        let start = Instant::now();
        let err = read_head_with_deadline(
            &mut server_stream,
            Instant::now() + Duration::from_millis(120),
            &stop,
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(2));
        drop(server_stream);
        let _ = client.join();
    }

    #[test]
    fn oversized_head_is_rejected() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = AtomicBool::new(false);
        let client = std::thread::spawn(move || {
            if let Ok(mut stream) = TcpStream::connect(addr) {
                let junk = vec![b'A'; MAX_HEAD + 128];
                let _ = stream.write_all(&junk);
            }
        });
        let (mut server_stream, _) = listener.accept().unwrap();
        let err = read_head_with_deadline(
            &mut server_stream,
            Instant::now() + Duration::from_secs(2),
            &stop,
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let _ = client.join();
    }

    /// Unpacked files would otherwise be off by the computer's time zone.
    #[test]
    fn a_zip_tells_the_time_as_the_clock_shows_it() {
        let clock = || {
            let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
            DosTime::new(
                now.wYear,
                now.wMonth as u8,
                now.wDay as u8,
                now.wHour as u8,
                now.wMinute as u8,
                now.wSecond as u8,
            )
        };
        let before = clock();
        let told = dos_time(Some(SystemTime::now()));
        assert!([before, clock()].contains(&told));
    }
}
