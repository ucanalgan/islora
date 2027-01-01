//! Wait for the session records to change, then send the current list.

use std::cell::UnsafeCell;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::mem::offset_of;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Foundation::{
    ERROR_INVALID_PARAMETER, ERROR_IO_INCOMPLETE, ERROR_NOTIFY_ENUM_DIR, FILETIME, HANDLE, HWND,
    LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, ReadDirectoryChangesW,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{
    CreateEventW, GetProcessTimes, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::agents::{AgentUpdate, Reader, SourceHealth};

// The app handles this message when it drains the updates.
pub const MSG_AGENTS: u32 = WM_APP + 33;

const COALESCE: Duration = Duration::from_secs(1);
/// Windows can report a write late while the writer keeps its file open, so the
/// files of working Codex sessions are also looked at this often.
const WORKING_CHECK: Duration = Duration::from_secs(2);
const MAX_PATHS: usize = 256;
const MAX_PROCESSES: usize = 32;
const BUFFER_WORDS: usize = 8192;

/// The session folders to watch, Claude's and then Codex's.
type Folders = [Option<PathBuf>; 2];

/// What the app tells the worker.
struct Shared {
    stop: OwnedHandle,
    look: OwnedHandle,
    wanted: Mutex<Folders>,
}

// The app owns the watch while either session source is enabled.
pub struct AgentWatch {
    shared: Option<Arc<Shared>>,
    worker: Option<JoinHandle<()>>,
}

impl AgentWatch {
    // The app starts the watch with the enabled session folders.
    pub fn start(
        hwnd: HWND,
        claude: Option<PathBuf>,
        codex: Option<PathBuf>,
    ) -> (Self, Receiver<AgentUpdate>) {
        let (send, receive) = mpsc::channel();
        let mut watch = Self {
            shared: None,
            worker: None,
        };
        if (claude.is_some() || codex.is_some())
            && let (Ok(stop), Ok(look)) = (new_event(), new_event())
        {
            let shared = Arc::new(Shared {
                stop,
                look,
                wanted: Mutex::new([claude, codex]),
            });
            let worker_shared = shared.clone();
            let window = hwnd.0 as isize;
            if let Ok(worker) =
                thread::Builder::new()
                    .name("agent-sessions".into())
                    .spawn(move || {
                        run(HWND(window as _), &worker_shared, &send);
                    })
            {
                watch.shared = Some(shared);
                watch.worker = Some(worker);
            }
        }
        (watch, receive)
    }

    /// Asks the worker to watch these folders and to open a watch that is
    /// missing or lost. What it has learned of a folder stays. False if there
    /// is no worker to ask.
    pub fn look_again(&self, claude: Option<PathBuf>, codex: Option<PathBuf>) -> bool {
        let (Some(shared), Some(worker)) = (&self.shared, &self.worker) else {
            return false;
        };
        if worker.is_finished() {
            return false;
        }
        *shared.wanted() = [claude, codex];
        // SAFETY: The watch owns the event.
        unsafe { SetEvent(raw(&shared.look)) }.is_ok()
    }
}

impl Shared {
    fn wanted(&self) -> std::sync::MutexGuard<'_, Folders> {
        self.wanted.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for AgentWatch {
    fn drop(&mut self) {
        if let Some(shared) = &self.shared {
            // SAFETY: The watch owns the event through the join.
            unsafe {
                let _ = SetEvent(raw(&shared.stop));
            }
        }
        if let Some(worker) = self.worker.take() {
            // The worker cancels and drains its directory requests before it exits.
            let _ = worker.join();
        }
    }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

fn own(handle: HANDLE) -> OwnedHandle {
    // SAFETY: This takes ownership of a handle returned by a successful Win32 open.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

fn new_event() -> windows::core::Result<OwnedHandle> {
    // SAFETY: Creating an unnamed manual-reset event needs no input pointers.
    unsafe { CreateEventW(None, true, false, None) }.map(own)
}

struct Request {
    // Windows requires a DWORD-aligned buffer.
    buffer: [u32; BUFFER_WORDS],
    overlapped: OVERLAPPED,
}

struct DirectoryWatch {
    directory: OwnedHandle,
    event: OwnedHandle,
    // Both addresses stay fixed until Windows completes the request.
    request: Box<UnsafeCell<Request>>,
    pending: bool,
    recursive: bool,
}

impl DirectoryWatch {
    fn open(folder: &Path, recursive: bool) -> Option<Self> {
        let directory = OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY.0)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
            .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED).0)
            .open(folder)
            .ok()?;
        let event = new_event().ok()?;
        let mut watch = Self {
            directory: directory.into(),
            event,
            request: Box::new(UnsafeCell::new(Request {
                buffer: [0; BUFFER_WORDS],
                overlapped: OVERLAPPED::default(),
            })),
            pending: false,
            recursive,
        };
        watch.arm().ok()?;
        Some(watch)
    }

    fn arm(&mut self) -> windows::core::Result<()> {
        let request = self.request.get();
        let mut filter =
            FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
        if self.recursive {
            filter |= FILE_NOTIFY_CHANGE_DIR_NAME;
        }
        // SAFETY: No request is pending. The buffer, overlapped and event live
        // until completion and have the required alignment and size.
        unsafe {
            ResetEvent(raw(&self.event))?;
            (*request).overlapped = OVERLAPPED {
                hEvent: raw(&self.event),
                ..OVERLAPPED::default()
            };
            ReadDirectoryChangesW(
                raw(&self.directory),
                (&raw mut (*request).buffer).cast(),
                size_of::<[u32; BUFFER_WORDS]>() as u32,
                self.recursive,
                filter,
                None,
                Some(&raw mut (*request).overlapped),
                None,
            )?;
        }
        self.pending = true;
        Ok(())
    }

    fn changes(&mut self) -> Option<Changes> {
        let request = self.request.get();
        let mut written = 0;
        // SAFETY: The directory event signaled for this live request.
        let result = unsafe {
            GetOverlappedResult(
                raw(&self.directory),
                &raw const (*request).overlapped,
                &mut written,
                false,
            )
        };
        if result
            .as_ref()
            .is_err_and(|error| error.code() == ERROR_IO_INCOMPLETE.to_hresult())
        {
            return None;
        }
        self.pending = false;
        let changes = match result {
            Ok(())
                if self.recursive
                    && written != 0
                    && (written as usize) <= size_of::<[u32; BUFFER_WORDS]>() =>
            {
                // SAFETY: The request has completed; Windows filled at most the buffer length.
                let bytes = unsafe {
                    std::slice::from_raw_parts(
                        (&raw const (*request).buffer).cast(),
                        written as usize,
                    )
                };
                notification_paths(bytes).map_or(Changes::All, Changes::paths)
            }
            Ok(()) => Changes::All,
            Err(error) if error.code() == ERROR_NOTIFY_ENUM_DIR.to_hresult() => Changes::All,
            Err(_) => return None,
        };
        self.arm().ok()?;
        Some(changes)
    }
}

impl Drop for DirectoryWatch {
    fn drop(&mut self) {
        if self.pending {
            let mut written = 0;
            // SAFETY: The request and its handles remain alive until cancellation completes.
            unsafe {
                let overlapped = &raw const (*self.request.get()).overlapped;
                let _ = CancelIoEx(raw(&self.directory), Some(overlapped));
                let _ = GetOverlappedResult(raw(&self.directory), overlapped, &mut written, true);
            }
        }
    }
}

fn notification_paths(mut bytes: &[u8]) -> Option<Vec<PathBuf>> {
    const HEADER: usize = offset_of!(FILE_NOTIFY_INFORMATION, FileName);
    let mut paths = Vec::new();
    loop {
        let next = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
        let length = u32::from_le_bytes(bytes.get(8..HEADER)?.try_into().ok()?) as usize;
        if length == 0 || !length.is_multiple_of(size_of::<u16>()) {
            return None;
        }
        let end = HEADER.checked_add(length)?;
        let name: Vec<_> = bytes
            .get(HEADER..end)?
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .collect();
        paths.push(PathBuf::from(OsString::from_wide(&name)));
        if next == 0 {
            return Some(paths);
        }
        if next < end || !next.is_multiple_of(align_of::<FILE_NOTIFY_INFORMATION>()) {
            return None;
        }
        bytes = bytes.get(next..)?;
    }
}

enum Changes {
    All,
    Paths(BTreeSet<PathBuf>),
}

impl Changes {
    fn paths(paths: Vec<PathBuf>) -> Self {
        let paths: BTreeSet<_> = paths.into_iter().collect();
        if paths.len() > MAX_PATHS {
            Self::All
        } else {
            Self::Paths(paths)
        }
    }

    fn merge(&mut self, other: Self) {
        if let (Self::Paths(paths), Self::Paths(other)) = (&mut *self, other) {
            paths.extend(other);
            if paths.len() <= MAX_PATHS {
                return;
            }
        }
        *self = Self::All;
    }
}

struct Source {
    folder: Option<PathBuf>,
    reader: Reader,
    directory: Option<DirectoryWatch>,
    retry: Option<Instant>,
    check: Option<Instant>,
    changed: Option<Changes>,
    codex: bool,
}

impl Source {
    fn open(folder: Option<PathBuf>, codex: bool) -> Self {
        let directory = watch_sessions(folder.as_deref(), codex);
        let reader = if codex {
            Reader::new(None, folder.clone())
        } else {
            Reader::new(folder.clone(), None)
        };
        Self {
            folder,
            reader,
            directory,
            retry: None,
            check: None,
            changed: None,
            codex,
        }
    }

    fn refresh(&mut self, changes: Changes) {
        if self.codex {
            let paths = match changes {
                Changes::All => None,
                Changes::Paths(mut paths) => {
                    paths.extend(self.reader.working_codex());
                    Some(paths.into_iter().collect::<Vec<_>>())
                }
            };
            self.reader
                .refresh_codex(paths.as_deref(), SystemTime::now());
        } else {
            self.reader.refresh_claude();
        }

        // A missing or failed watch stays off until the app asks to look again.
        self.retry = self
            .directory
            .as_ref()
            .and_then(|_| self.reader.retry_after())
            .map(|delay| Instant::now() + delay);
        self.check = (self.directory.is_some() && !self.reader.working_codex().is_empty())
            .then(|| Instant::now() + WORKING_CHECK);
    }

    /// Opens a watch that is missing or lost, and says whether to read the
    /// source. A live watch is left alone.
    fn reopen(&mut self) -> bool {
        if self.directory.is_some() {
            return false;
        }
        self.directory = watch_sessions(self.folder.as_deref(), self.codex);
        self.folder.is_some()
    }

    fn remaining(&self, now: Instant) -> Option<Duration> {
        // Also without a watch, or a silent session would stay for ever.
        let deadline = self.reader.codex_deadline();
        let deadline = deadline.map(|at| at.duration_since(SystemTime::now()).unwrap_or_default());
        [
            self.retry.map(|at| at.saturating_duration_since(now)),
            self.check.map(|at| at.saturating_duration_since(now)),
            deadline,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn note_change(&mut self, changes: Changes) {
        match &mut self.changed {
            Some(pending) => pending.merge(changes),
            None => self.changed = Some(changes),
        }
    }

    fn update(&mut self) -> AgentUpdate {
        let update = self.reader.update();
        if update.claude == SourceHealth::Missing || update.codex == SourceHealth::Missing {
            self.directory = None;
            self.retry = None;
            self.check = None;
            self.changed = None;
        }
        update
    }
}

fn watch_sessions(folder: Option<&Path>, codex: bool) -> Option<DirectoryWatch> {
    DirectoryWatch::open(&folder?.join("sessions"), codex)
}

fn open_source(folder: Option<PathBuf>, codex: bool, shared: &Arc<Shared>) -> Source {
    let mut source = Source::open(folder, codex);
    let shared = shared.clone();
    source.reader.stop_when(move || stopped(raw(&shared.stop)));
    source
}

#[derive(Default)]
struct Processes {
    handles: Vec<((u32, u64), OwnedHandle)>,
    ended: BTreeSet<(u32, u64)>,
}

impl Processes {
    // Returns true if a listed process was lost between reading and opening it.
    fn follow(&mut self, wanted: Vec<(u32, u64)>) -> bool {
        self.handles.retain(|(key, _)| wanted.contains(key));
        self.ended.retain(|key| wanted.contains(key));
        let mut lost = false;
        for key @ (pid, started) in wanted {
            if self.handles.len() == MAX_PROCESSES {
                break;
            }
            if self.ended.contains(&key) || self.handles.iter().any(|(held, _)| *held == key) {
                continue;
            }
            // SAFETY: The open uses a PID from the reader and grants only wait and query access.
            let opened = unsafe {
                OpenProcess(
                    PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    pid,
                )
            };
            match opened {
                Ok(handle) => {
                    let handle = own(handle);
                    // Use the same start-time tolerance as the reader.
                    match creation_time(raw(&handle)) {
                        Ok(actual) if actual.abs_diff(started) <= 20_000_000 => {
                            self.handles.push((key, handle))
                        }
                        Ok(_) => lost |= self.ended.insert(key),
                        Err(_) => {}
                    }
                }
                Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => {
                    lost |= self.ended.insert(key)
                }
                Err(_) => {}
            }
        }
        lost
    }

    fn ended(&mut self, index: usize) {
        let (key, _) = self.handles.swap_remove(index);
        self.ended.insert(key);
    }
}

fn creation_time(process: HANDLE) -> windows::core::Result<u64> {
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: The caller holds the process handle and the four times are writable.
    unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }?;
    Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

enum Wake {
    Stop,
    Look,
    Timeout,
    Directory(usize),
    Process(usize),
}

fn wait(
    shared: &Shared,
    sources: &[Source; 2],
    processes: &Processes,
    remaining: Option<Duration>,
) -> Wake {
    let mut handles = [raw(&shared.stop); 4 + MAX_PROCESSES];
    handles[1] = raw(&shared.look);
    let mut count = 2;
    let mut directories = [None; 2];
    for (index, source) in sources.iter().enumerate() {
        if let Some(watch) = &source.directory {
            directories[index] = Some(count);
            handles[count] = raw(&watch.event);
            count += 1;
        }
    }
    let first_process = count;
    for (_, handle) in &processes.handles {
        handles[count] = raw(handle);
        count += 1;
    }

    let timeout = remaining.map_or(INFINITE, |delay| {
        delay
            .as_nanos()
            .div_ceil(1_000_000)
            .min(u128::from(INFINITE - 1)) as u32
    });
    // SAFETY: All handles in the slice remain open throughout the wait.
    let result = unsafe { WaitForMultipleObjects(&handles[..count], false, timeout) };
    if result == WAIT_TIMEOUT {
        return Wake::Timeout;
    }
    let index = result.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
    if let Some(source) = directories.iter().position(|&slot| slot == Some(index)) {
        Wake::Directory(source)
    } else if (first_process..count).contains(&index) {
        Wake::Process(index - first_process)
    } else if index == 1 {
        Wake::Look
    } else {
        Wake::Stop
    }
}

fn stopped(stop: HANDLE) -> bool {
    // SAFETY: The caller holds the stop event open.
    unsafe { WaitForSingleObject(stop, 0) != WAIT_TIMEOUT }
}

fn send_update(
    hwnd: HWND,
    sources: &mut [Source; 2],
    send: &Sender<AgentUpdate>,
    last: &mut Option<AgentUpdate>,
) -> bool {
    let mut update = sources[0].update();
    let codex = sources[1].update();
    update.codex = codex.codex;
    update.records.extend(codex.records);
    if last.as_ref() == Some(&update) {
        return true;
    }
    if send.send(update.clone()).is_err() {
        return false;
    }
    *last = Some(update);
    // SAFETY: Posting the app's message across threads does not dereference the window handle.
    unsafe {
        let _ = PostMessageW(Some(hwnd), MSG_AGENTS, WPARAM(0), LPARAM(0));
    }
    true
}

fn run(hwnd: HWND, shared: &Arc<Shared>, send: &Sender<AgentUpdate>) {
    let stop = raw(&shared.stop);
    let [claude, codex] = shared.wanted().clone();
    let mut sources = [
        open_source(claude, false, shared),
        open_source(codex, true, shared),
    ];
    for source in &mut sources {
        if stopped(stop) {
            return;
        }
        source.refresh(Changes::All);
    }
    if stopped(stop) {
        return;
    }
    let mut processes = Processes::default();
    let mut process_refresh = processes.follow(sources[0].reader.processes());
    let mut last = None;
    if !send_update(hwnd, &mut sources, send, &mut last) {
        return;
    }

    let mut change_at: Option<Instant> = None;
    loop {
        let now = Instant::now();
        let remaining = sources
            .iter()
            .filter_map(|source| source.remaining(now))
            .chain(change_at.map(|at| at.saturating_duration_since(now)))
            .chain(process_refresh.then_some(Duration::ZERO))
            .min();
        let mut failed = None;
        let mut looked = false;
        match wait(shared, &sources, &processes, remaining) {
            Wake::Stop => return,
            Wake::Look => {
                // SAFETY: The worker holds the event. It is reset before the
                // folders are read, so a later request is not lost.
                unsafe {
                    let _ = ResetEvent(raw(&shared.look));
                }
                let wanted = shared.wanted().clone();
                for (index, folder) in wanted.into_iter().enumerate() {
                    let source = &mut sources[index];
                    if source.folder != folder {
                        // Turned on or off: only this source starts afresh.
                        *source = open_source(folder, index == 1, shared);
                    } else if !source.reopen() {
                        continue;
                    }
                    if stopped(stop) {
                        return;
                    }
                    source.refresh(Changes::All);
                    if index == 0 {
                        process_refresh = processes.follow(source.reader.processes());
                    }
                }
                // The app may have dropped rows, so it gets the list again.
                last = None;
                looked = true;
            }
            Wake::Timeout => {}
            Wake::Process(index) => {
                processes.ended(index);
                process_refresh = true;
            }
            Wake::Directory(index) => {
                let source = &mut sources[index];
                match source.directory.as_mut().and_then(DirectoryWatch::changes) {
                    Some(changes) => {
                        source.note_change(changes);
                        change_at.get_or_insert_with(|| Instant::now() + COALESCE);
                    }
                    None => {
                        source.directory = None;
                        failed = Some(index);
                    }
                }
            }
        }

        let now = Instant::now();
        let coalesced = change_at.is_some_and(|at| now >= at);
        if coalesced {
            change_at = None;
        }
        let mut refreshed = looked;
        for (index, source) in sources.iter_mut().enumerate() {
            let changes = if failed == Some(index) {
                source.changed = None;
                Some(Changes::All)
            } else if coalesced {
                source.changed.take()
            } else {
                None
            };
            let due = changes.is_some()
                || (index == 0 && process_refresh)
                || source.remaining(now) == Some(Duration::ZERO);
            if due {
                if stopped(stop) {
                    return;
                }
                source.refresh(changes.unwrap_or_else(|| Changes::Paths(BTreeSet::new())));
                if index == 0 {
                    process_refresh = processes.follow(source.reader.processes());
                }
                refreshed = true;
            }
        }
        if refreshed && !send_update(hwnd, &mut sources, send, &mut last) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use island_core::agents::AgentState;
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::os::windows::{io::AsRawHandle, process::CommandExt};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::{Duration, Instant, SystemTime};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::{CREATE_NO_WINDOW, GetCurrentProcess};

    const TIMEOUT: Duration = Duration::from_secs(3);
    const META: &str =
        "{\"type\":\"session_meta\",\"payload\":{\"id\":\"demo\",\"cwd\":\"/work/demo\"}}\n";
    const ROLLOUT: &str = "rollout-demo.jsonl";

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "islora-agent-watch-{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn sessions(&self) -> PathBuf {
            let path = self.0.join("sessions");
            fs::create_dir(&path).unwrap();
            path
        }

        fn watch(&self, codex: bool) -> (AgentWatch, Receiver<AgentUpdate>) {
            AgentWatch::start(
                HWND::default(),
                (!codex).then(|| self.0.clone()),
                codex.then(|| self.0.clone()),
            )
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct TestChild(Child);

    impl Drop for TestChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn claude_record(pid: u32, started: u64, status: &str, at: u64) -> String {
        format!(
            r#"{{"pid":{pid},"sessionId":"demo","cwd":"/work/demo","procStart":"{started}","status":"{status}","statusUpdatedAt":{at}}}"#
        )
    }

    fn own_record(status: &str, at: u64) -> String {
        // SAFETY: The current process pseudo-handle remains valid for this call.
        let process = unsafe { GetCurrentProcess() };
        claude_record(
            std::process::id(),
            creation_time(process).unwrap(),
            status,
            at,
        )
    }

    fn event(kind: &str) -> String {
        format!(
            "{{\"timestamp\":\"2026-12-30T18:28:00Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"{kind}\"}}}}\n"
        )
    }

    fn update(updates: &Receiver<AgentUpdate>) -> AgentUpdate {
        updates.recv_timeout(TIMEOUT).expect("expected an update")
    }

    fn state(update: &AgentUpdate, expected: AgentState) {
        assert_eq!(update.records.len(), 1);
        assert_eq!(update.records[0].state, expected);
    }

    #[test]
    fn a_new_record_arrives() {
        let temp = Temp::new();
        let sessions = temp.sessions();
        let (_watch, updates) = temp.watch(false);
        let first = update(&updates);
        assert_eq!(first.claude, SourceHealth::Found);
        assert_eq!(first.codex, SourceHealth::Off);
        assert!(first.records.is_empty());

        fs::write(sessions.join("demo.json"), own_record("busy", 1)).unwrap();
        state(&update(&updates), AgentState::Working);
    }

    #[test]
    fn a_changed_record_arrives() {
        let temp = Temp::new();
        let record = temp.sessions().join("demo.json");
        fs::write(&record, own_record("busy", 1)).unwrap();
        let (_watch, updates) = temp.watch(false);
        state(&update(&updates), AgentState::Working);

        fs::write(&record, own_record("idle", 2)).unwrap();
        state(&update(&updates), AgentState::Ready);
    }

    #[test]
    fn a_codex_turn_in_a_new_day_folder_arrives() {
        let temp = Temp::new();
        let month = temp.sessions().join("2026/12");
        fs::create_dir_all(&month).unwrap();
        let (_watch, updates) = temp.watch(true);
        assert!(update(&updates).records.is_empty());

        let day = month.join("30");
        fs::create_dir(&day).unwrap();
        fs::write(
            day.join(ROLLOUT),
            format!("{META}{}", event("task_started")),
        )
        .unwrap();
        state(&update(&updates), AgentState::Working);
    }

    #[test]
    fn a_change_by_a_writer_that_keeps_the_file_open_arrives() {
        let temp = Temp::new();
        let path = temp.sessions().join(ROLLOUT);
        fs::write(&path, format!("{META}{}", event("task_started"))).unwrap();
        let mut writer = OpenOptions::new().append(true).open(path).unwrap();
        let (_watch, updates) = temp.watch(true);
        state(&update(&updates), AgentState::Working);

        writer.write_all(event("task_complete").as_bytes()).unwrap();
        state(&update(&updates), AgentState::Ready);
        drop(writer);
    }

    #[test]
    fn an_ended_process_removes_its_session() {
        let temp = Temp::new();
        let cmd = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/cmd.exe");
        let mut child = TestChild(
            Command::new(cmd)
                .args(["/D", "/Q", "/C", "set /p WAIT="])
                .current_dir(&temp.0)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW.0)
                .spawn()
                .unwrap(),
        );
        let started = creation_time(HANDLE(child.0.as_raw_handle())).unwrap();
        fs::write(
            temp.sessions().join("demo.json"),
            claude_record(child.0.id(), started, "busy", 1),
        )
        .unwrap();
        let (_watch, updates) = temp.watch(false);
        state(&update(&updates), AgentState::Working);

        child.0.kill().unwrap();
        child.0.wait().unwrap();
        assert!(update(&updates).records.is_empty());
    }

    #[test]
    fn a_session_still_runs_out_after_its_watch_failed() {
        let temp = Temp::new();
        let path = temp.sessions().join(ROLLOUT);
        fs::write(&path, format!("{META}{}", event("task_started"))).unwrap();
        let mut source = Source::open(Some(temp.0.clone()), true);
        source.refresh(Changes::All);
        state(&source.update(), AgentState::Working);

        source.directory = None;
        source.refresh(Changes::Paths(BTreeSet::new()));
        let left = source.remaining(Instant::now()).unwrap();
        assert!(left > Duration::from_secs(60) && left <= Duration::from_secs(30 * 60));
    }

    #[test]
    fn steady_changes_do_not_put_off_the_update() {
        let temp = Temp::new();
        let record = temp.sessions().join("demo.json");
        fs::write(&record, own_record("busy", 0)).unwrap();
        let (_watch, updates) = temp.watch(false);
        state(&update(&updates), AgentState::Working);

        let start = Instant::now();
        let mut at = 1;
        let next = loop {
            fs::write(&record, own_record("idle", at)).unwrap();
            at += 1;
            match updates.recv_timeout(Duration::from_millis(100)) {
                Ok(next) if next.records[0].state == AgentState::Ready => break next,
                // The first state can be told twice.
                _ => assert!(start.elapsed() < TIMEOUT, "expected an update meanwhile"),
            }
        };
        state(&next, AgentState::Ready);
    }

    #[test]
    fn many_quick_changes_give_few_updates() {
        let temp = Temp::new();
        let record = temp.sessions().join("demo.json");
        fs::write(&record, own_record("busy", 0)).unwrap();
        let (_watch, updates) = temp.watch(false);
        state(&update(&updates), AgentState::Working);

        for at in 1..=64 {
            fs::write(&record, own_record("idle", at)).unwrap();
        }
        // A slow machine may need more than one round for all the writes.
        let mut count = 0;
        loop {
            let next = update(&updates);
            state(&next, AgentState::Ready);
            count += 1;
            if next.records[0].since_unix_ms == 64 {
                break;
            }
        }
        assert!(count <= 16, "{count} updates for 64 changes");
        assert!(matches!(
            updates.recv_timeout(Duration::from_millis(1200)),
            Err(RecvTimeoutError::Timeout)
        ));
    }

    #[test]
    fn nothing_new_sends_nothing() {
        let temp = Temp::new();
        let record = temp.sessions().join("demo.json");
        let text = own_record("busy", 1);
        fs::write(&record, &text).unwrap();
        let (_watch, updates) = temp.watch(false);
        state(&update(&updates), AgentState::Working);

        fs::write(&record, &text).unwrap();
        assert!(matches!(
            updates.recv_timeout(Duration::from_millis(1400)),
            Err(RecvTimeoutError::Timeout)
        ));
    }

    #[test]
    fn a_missing_folder_is_reported_and_not_watched() {
        let temp = Temp::new();
        let (_watch, updates) = temp.watch(false);
        let first = update(&updates);
        assert_eq!(first.claude, SourceHealth::Missing);
        assert!(first.records.is_empty());

        fs::write(temp.sessions().join("demo.json"), own_record("busy", 1)).unwrap();
        assert!(matches!(
            updates.recv_timeout(Duration::from_millis(1400)),
            Err(RecvTimeoutError::Timeout)
        ));
    }

    #[test]
    fn a_removed_folder_is_reported() {
        let temp = Temp::new();
        let sessions = temp.sessions();
        let (_watch, updates) = temp.watch(false);
        assert_eq!(update(&updates).claude, SourceHealth::Found);

        fs::remove_dir(&sessions).unwrap();
        let next = update(&updates);
        assert_eq!(next.claude, SourceHealth::Missing);
        assert!(next.records.is_empty());

        fs::write(temp.sessions().join("demo.json"), own_record("busy", 1)).unwrap();
        assert!(matches!(
            updates.recv_timeout(Duration::from_millis(1400)),
            Err(RecvTimeoutError::Timeout)
        ));
    }

    #[test]
    fn dropping_the_watch_ends_the_thread() {
        let temp = Temp::new();
        let path = temp.sessions().join("demo.json");
        let (watch, updates) = temp.watch(false);
        update(&updates);
        let start = Instant::now();
        drop(watch);
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(matches!(
            updates.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));

        let (watch, updates) = temp.watch(false);
        update(&updates);
        let (started, writing) = mpsc::channel();
        let (stop, stopped) = mpsc::channel();
        let writer = std::thread::spawn(move || {
            let text = own_record("busy", 1);
            fs::write(&path, &text).unwrap();
            started.send(()).unwrap();
            while stopped.recv_timeout(Duration::from_millis(5)) == Err(RecvTimeoutError::Timeout) {
                fs::write(&path, &text).unwrap();
            }
        });
        writing.recv_timeout(TIMEOUT).unwrap();
        let start = Instant::now();
        drop(watch);
        let elapsed = start.elapsed();
        stop.send(()).unwrap();
        writer.join().unwrap();
        assert!(elapsed < Duration::from_secs(2));
        assert!(matches!(
            updates.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    fn append(path: &Path, text: &str) {
        let mut writer = OpenOptions::new().append(true).open(path).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }

    /// A Codex turn whose start now lies before what a first read would cover.
    fn long_turn(temp: &Temp) -> (PathBuf, AgentWatch, Receiver<AgentUpdate>) {
        let path = temp.sessions().join(ROLLOUT);
        fs::write(&path, format!("{META}{}", event("task_started"))).unwrap();
        let (watch, updates) = temp.watch(true);
        state(&update(&updates), AgentState::Working);
        append(&path, &format!("{}\n", "x".repeat(5 * 1024 * 1024)));
        (path, watch, updates)
    }

    #[test]
    fn looking_again_keeps_a_long_running_turn() {
        let temp = Temp::new();
        let (path, watch, updates) = long_turn(&temp);

        assert!(watch.look_again(None, Some(temp.0.clone())));
        state(&update(&updates), AgentState::Working);
        append(&path, &event("task_complete"));
        state(&update(&updates), AgentState::Ready);
    }

    #[test]
    fn looking_again_finds_a_folder_made_later() {
        let temp = Temp::new();
        let (watch, updates) = temp.watch(false);
        assert_eq!(update(&updates).claude, SourceHealth::Missing);

        let record = temp.sessions().join("demo.json");
        fs::write(&record, own_record("busy", 1)).unwrap();
        assert!(watch.look_again(Some(temp.0.clone()), None));
        let next = update(&updates);
        assert_eq!(next.claude, SourceHealth::Found);
        state(&next, AgentState::Working);
        fs::write(&record, own_record("idle", 2)).unwrap();
        state(&update(&updates), AgentState::Ready);
    }

    #[test]
    fn turning_one_switch_keeps_the_other_source() {
        let (codex, claude) = (Temp::new(), Temp::new());
        fs::write(claude.sessions().join("demo.json"), own_record("busy", 1)).unwrap();
        let (path, watch, updates) = long_turn(&codex);

        assert!(watch.look_again(Some(claude.0.clone()), Some(codex.0.clone())));
        let both = update(&updates);
        assert_eq!(both.claude, SourceHealth::Found);
        assert_eq!(both.records.len(), 2);
        assert!(both.records.iter().all(|r| r.state == AgentState::Working));

        assert!(watch.look_again(None, Some(codex.0.clone())));
        let one = update(&updates);
        assert_eq!(one.claude, SourceHealth::Off);
        state(&one, AgentState::Working);
        append(&path, &event("task_complete"));
        state(&update(&updates), AgentState::Ready);
    }

    #[test]
    fn dropping_the_watch_during_a_long_scan_is_quick() {
        let temp = Temp::new();
        let sessions = temp.sessions();
        let text = format!("{META}{}", "{\"type\":\"x\"}\n".repeat(80_000));
        for index in 0..48 {
            fs::write(sessions.join(format!("rollout-{index}.jsonl")), &text).unwrap();
        }
        let (watch, updates) = temp.watch(true);
        std::thread::sleep(Duration::from_millis(200));
        let start = Instant::now();
        drop(watch);
        assert!(start.elapsed() < Duration::from_secs(2));
        // The scan was given up, so there was no list to send.
        assert!(matches!(
            updates.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn no_folders_start_no_thread() {
        let (watch, updates) = AgentWatch::start(HWND::default(), None, None);
        assert!(watch.worker.is_none());
        assert!(matches!(
            updates.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    fn notification(next: u32, name: &[u16]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend(next.to_le_bytes());
        bytes.extend(1_u32.to_le_bytes());
        bytes.extend((size_of_val(name) as u32).to_le_bytes());
        bytes.extend(name.iter().flat_map(|unit| unit.to_le_bytes()));
        bytes
    }

    #[test]
    fn a_broken_notification_buffer_is_refused() {
        let record = notification(0, &[b'a' as u16]);
        assert!(notification_paths(&record[..11]).is_none());
        assert!(notification_paths(&record[..13]).is_none());

        let mut broken = record.clone();
        broken[8..12].copy_from_slice(&1_u32.to_le_bytes());
        assert!(notification_paths(&broken).is_none());

        for next in [4, 14, 16, u32::MAX] {
            let broken = notification(next, &[b'a' as u16]);
            assert!(notification_paths(&broken).is_none());
        }
    }

    #[test]
    fn several_names_in_one_buffer_are_all_read() {
        let mut bytes = notification(16, &[b'a' as u16]);
        bytes.extend([0, 0]);
        bytes.extend(notification(
            0,
            &"day\\\u{130}.jsonl".encode_utf16().collect::<Vec<_>>(),
        ));
        let names = notification_paths(&bytes).expect("valid notification buffer");
        assert!(names == [PathBuf::from("a"), PathBuf::from("day\\\u{130}.jsonl")]);
    }
}
