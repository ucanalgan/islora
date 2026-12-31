//! Read the session records that Claude and Codex keep on this computer.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use island_core::agents::{
    AgentRecord, AgentState, ClaudeEntry, CodexLog, CodexNames, Parsed, parse_claude,
};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, FILETIME, HANDLE, STILL_ACTIVE,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE,
};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

const MIB: u64 = 1024 * 1024;
const CLAUDE_LIMIT: u64 = 256 * 1024;
const CODEX_TAIL: u64 = 4 * MIB;
const CODEX_APPEND_LIMIT: u64 = 16 * MIB;
const CODEX_DEPTH: usize = 6;
const CODEX_QUIET: Duration = Duration::from_secs(30 * 60);
const FILE_RETRY: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceHealth {
    Off,
    Found,
    Missing,
    Unreadable,
}

// The session watch sends this to the window.
#[derive(Clone, PartialEq, Eq)]
pub struct AgentUpdate {
    pub records: Vec<AgentRecord>,
    pub claude: SourceHealth,
    pub codex: SourceHealth,
}

// The session watch uses this to locate Claude's records.
pub fn claude_folder() -> Option<PathBuf> {
    choose_folder(
        std::env::var_os("CLAUDE_CONFIG_DIR"),
        std::env::var_os("USERPROFILE"),
        ".claude",
    )
}

// The session watch uses this to locate Codex's records.
pub fn codex_folder() -> Option<PathBuf> {
    choose_folder(
        std::env::var_os("CODEX_HOME"),
        std::env::var_os("USERPROFILE"),
        ".codex",
    )
}

fn choose_folder(
    configured: Option<OsString>,
    profile: Option<OsString>,
    default: &str,
) -> Option<PathBuf> {
    configured
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            profile
                .filter(|value| !value.is_empty())
                .map(|value| PathBuf::from(value).join(default))
        })
}

pub struct Reader {
    claude: Option<PathBuf>,
    codex: Option<PathBuf>,
    claude_health: SourceHealth,
    codex_health: SourceHealth,
    claude_entries: BTreeMap<PathBuf, ClaudeEntry>,
    claude_failures: BTreeMap<PathBuf, SystemTime>,
    codex_logs: BTreeMap<PathBuf, Rollout>,
    names: CodexNames,
    names_stamp: Option<(u64, SystemTime)>,
    names_failed_since: Option<SystemTime>,
    codex_refreshed_at: SystemTime,
    stop: Option<Box<dyn Fn() -> bool>>,
}

impl Reader {
    // The session watch owns one reader.
    pub fn new(claude: Option<PathBuf>, codex: Option<PathBuf>) -> Self {
        let health = |on| {
            if on {
                SourceHealth::Found
            } else {
                SourceHealth::Off
            }
        };
        Self {
            claude_health: health(claude.is_some()),
            codex_health: health(codex.is_some()),
            claude,
            codex,
            claude_entries: BTreeMap::new(),
            claude_failures: BTreeMap::new(),
            codex_logs: BTreeMap::new(),
            names: CodexNames::default(),
            names_stamp: None,
            names_failed_since: None,
            codex_refreshed_at: SystemTime::UNIX_EPOCH,
            stop: None,
        }
    }

    /// A long Codex scan asks between files whether to give up.
    pub fn stop_when(&mut self, stop: impl Fn() -> bool + 'static) {
        self.stop = Some(Box::new(stop));
    }

    // The session watch calls this after file or process changes.
    pub fn refresh_claude(&mut self) {
        self.refresh_claude_with(process_alive);
    }

    fn refresh_claude_with(&mut self, alive: impl Fn(u32, u64) -> bool) {
        let Some(folder) = &self.claude else {
            return;
        };
        let listing = fs::read_dir(folder.join("sessions"));
        let entries = match listing {
            Ok(entries) => entries,
            Err(error) => {
                self.claude_health = unavailable(&error);
                if self.claude_health == SourceHealth::Missing {
                    self.claude_failures.clear();
                }
                self.claude_entries.retain(|_, entry| {
                    self.claude_health != SourceHealth::Missing
                        && alive(entry.pid, entry.started_filetime)
                });
                return;
            }
        };
        let mut health = FileHealth::default();
        let mut next = BTreeMap::new();
        let mut failures = BTreeMap::new();
        let now = SystemTime::now();
        for file in entries
            .flatten()
            .filter(|entry| claude_name(&entry.file_name()))
            .filter(|entry| !entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .take(256)
        {
            let path = file.path();
            let parsed = match read_claude(&path) {
                Ok(parsed) => parsed,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => {
                    let since = file
                        .metadata()
                        .and_then(|metadata| metadata.modified())
                        .ok()
                        .filter(|&written| written <= now)
                        .or_else(|| self.claude_failures.get(&path).copied())
                        .unwrap_or(now);
                    failures.insert(path.clone(), since);
                    Parsed::Unreadable
                }
            };
            health.observe(!matches!(parsed, Parsed::Unreadable));
            let entry = match parsed {
                Parsed::Entry(entry) => Some(entry),
                Parsed::Ignored | Parsed::Unreadable => self.claude_entries.remove(&path),
            };
            if let Some(entry) = entry.filter(|entry| alive(entry.pid, entry.started_filetime)) {
                next.insert(path, entry);
            }
        }
        self.claude_health = health.finish();
        self.claude_entries = next;
        self.claude_failures = failures;
    }

    // The session watch supplies changed paths and wakes at the deadline.
    pub fn refresh_codex(&mut self, changed: Option<&[PathBuf]>, now: SystemTime) {
        let Some(folder) = &self.codex else {
            return;
        };
        self.codex_refreshed_at = now;
        let sessions = folder.join("sessions");
        let index = folder.join("session_index.jsonl");
        let source = ordinary_directory(folder);
        match &source {
            Ok(()) => self.refresh_names(&index, now),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.names_failed_since = None;
            }
            Err(_) => {}
        }
        if let Err(error) = source.and_then(|()| ordinary_directory(&sessions)) {
            self.codex_unavailable(&error, now);
            return;
        }

        let mut candidates = BTreeSet::new();
        match changed {
            Some(paths) => {
                candidates.extend(
                    paths
                        .iter()
                        .filter_map(|path| changed_rollout(&sessions, path)),
                );
                candidates.extend(
                    self.codex_logs
                        .iter()
                        .filter(|(_, log)| log.needs_retry() && !log.expired(now))
                        .map(|(path, _)| path.clone()),
                );
            }
            None => {
                let mut unavailable = Vec::new();
                let stopped = || self.stopped();
                let result = codex_files(&sessions, 1, &mut candidates, &mut unavailable, &stopped);
                if let Err(error) = result {
                    self.codex_unavailable(&error, now);
                    return;
                }
                // A listing that was given up says nothing about the other files.
                if self.stopped() {
                    return;
                }
                self.codex_logs.retain(|path, _| {
                    candidates.contains(path)
                        || unavailable.iter().any(|folder| path.starts_with(folder))
                });
            }
        }

        let mut budget = CODEX_APPEND_LIMIT;
        for path in candidates {
            if self.stopped() {
                return;
            }
            let log = self.codex_logs.entry(path.clone()).or_default();
            match log.refresh(&sessions, &path, now, &mut budget) {
                Ok(()) => {
                    log.failed_at = None;
                    log.readable = !matches!(log.log.record(&self.names), Parsed::Unreadable);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    self.codex_logs.remove(&path);
                }
                Err(_) => log.fail(now),
            }
        }
        self.codex_logs.retain(|_, log| !log.expired(now));
        let mut health = FileHealth::default();
        for log in self.codex_logs.values() {
            health.observe(log.failed_at.is_none() && log.readable);
        }
        self.codex_health = health.finish();
    }

    fn stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(|stop| stop())
    }

    fn codex_unavailable(&mut self, error: &io::Error, now: SystemTime) {
        self.codex_health = unavailable(error);
        self.codex_logs
            .retain(|_, log| self.codex_health != SourceHealth::Missing && !log.expired(now));
        for log in self.codex_logs.values_mut() {
            log.fail(now);
        }
    }

    fn refresh_names(&mut self, index: &Path, now: SystemTime) {
        let mut modified = None;
        let result = (|| {
            let metadata = fs::symlink_metadata(index)?;
            if !metadata.is_file() || reparse(&metadata) {
                return Err(io::ErrorKind::NotFound.into());
            }
            let stamp = (metadata.len(), metadata.modified()?);
            modified = Some(stamp.1);
            if self.names_stamp == Some(stamp) {
                return Ok(());
            }

            let mut file = open_record(index)?;
            let metadata = file.metadata()?;
            let stamp = (metadata.len(), metadata.modified()?);
            modified = Some(stamp.1);
            if self.names_stamp == Some(stamp) {
                return Ok(());
            }
            let start = stamp.0.saturating_sub(MIB);
            file.seek(SeekFrom::Start(start))?;
            let mut bytes = Vec::new();
            let length = stamp.0 - start;
            file.take(length).read_to_end(&mut bytes)?;
            if bytes.len() as u64 != length {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.names = CodexNames::parse(&String::from_utf8_lossy(&bytes));
            self.names_stamp = Some(stamp);
            Ok::<_, io::Error>(())
        })();
        match result {
            Ok(()) => self.names_failed_since = None,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.names = CodexNames::default();
                self.names_stamp = None;
                self.names_failed_since = None;
            }
            Err(_) => {
                self.names_failed_since = modified
                    .or(self.names_stamp.map(|stamp| stamp.1))
                    .filter(|&written| written <= now)
                    .or(self.names_failed_since)
                    .or(Some(now));
            }
        }
    }

    // The session watch sends the current records and source health.
    pub fn update(&self) -> AgentUpdate {
        let mut records: Vec<_> = self
            .claude_entries
            .values()
            .map(|entry| entry.record.clone())
            .collect();
        records.extend(self.codex_logs.values().filter_map(
            |log| match log.log.record(&self.names) {
                Parsed::Entry(record) => Some(record),
                _ => None,
            },
        ));
        AgentUpdate {
            records,
            claude: self.claude_health,
            codex: self.codex_health,
        }
    }

    // The session watch waits for the listed Claude processes.
    pub fn processes(&self) -> Vec<(u32, u64)> {
        self.claude_entries
            .values()
            .map(|entry| (entry.pid, entry.started_filetime))
            .collect()
    }

    // The session watch wakes when an idle log can be forgotten.
    pub fn codex_deadline(&self) -> Option<SystemTime> {
        self.codex_logs.values().filter_map(Rollout::deadline).min()
    }

    /// The files of the Codex sessions that are working right now.
    pub fn working_codex(&self) -> Vec<PathBuf> {
        self.codex_logs
            .iter()
            .filter(|(_, log)| {
                matches!(
                    log.log.record(&self.names),
                    Parsed::Entry(record) if record.state == AgentState::Working
                )
            })
            .map(|(path, _)| path.clone())
            .collect()
    }

    // The session watch asks when to retry a file read.
    pub fn retry_after(&self) -> Option<Duration> {
        if self.codex_logs.values().any(|log| log.pending) {
            return Some(Duration::ZERO);
        }
        let now = SystemTime::now();
        (self.codex_logs.values().any(Rollout::needs_retry)
            || self
                .names_failed_since
                .is_some_and(|since| !expired(since, self.codex_refreshed_at))
            || self
                .claude_failures
                .values()
                .any(|&since| !expired(since, now)))
        .then_some(FILE_RETRY)
    }
}

#[derive(Default)]
struct FileHealth {
    unreadable: bool,
    readable: bool,
}

impl FileHealth {
    fn observe(&mut self, readable: bool) {
        self.readable |= readable;
        self.unreadable |= !readable;
    }

    fn finish(self) -> SourceHealth {
        if self.unreadable && !self.readable {
            SourceHealth::Unreadable
        } else {
            SourceHealth::Found
        }
    }
}

fn unavailable(error: &io::Error) -> SourceHealth {
    if error.kind() == io::ErrorKind::NotFound {
        SourceHealth::Missing
    } else {
        SourceHealth::Unreadable
    }
}

fn claude_name(name: &OsStr) -> bool {
    name.as_encoded_bytes().ends_with(b".json")
}

fn codex_name(name: &OsStr) -> bool {
    let name = name.as_encoded_bytes();
    name.starts_with(b"rollout-") && name.ends_with(b".jsonl")
}

fn read_claude(path: &Path) -> io::Result<Parsed<ClaudeEntry>> {
    let file = open_record(path)?;
    if file.metadata()?.len() > CLAUDE_LIMIT {
        return Ok(Parsed::Unreadable);
    }
    let mut bytes = Vec::new();
    (&file).take(CLAUDE_LIMIT).read_to_end(&mut bytes)?;
    if bytes.len() as u64 == CLAUDE_LIMIT && file.metadata()?.len() > CLAUDE_LIMIT {
        return Ok(Parsed::Unreadable);
    }
    Ok(std::str::from_utf8(&bytes).map_or(Parsed::Unreadable, parse_claude))
}

fn open_record(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || reparse(&metadata) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(file)
}

fn process_alive(pid: u32, started_filetime: u64) -> bool {
    let process = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(process) => process,
        Err(error) => return access_denied_is_alive(error.code()),
    };
    let alive = creation_time(process).and_then(|started| {
        if !same_start(started, started_filetime) {
            return Ok(false);
        }
        let mut code = 0;
        unsafe { GetExitCodeProcess(process, &mut code) }?;
        Ok(code == STILL_ACTIVE.0 as u32)
    });
    let _ = unsafe { CloseHandle(process) };
    alive.unwrap_or_else(|error| access_denied_is_alive(error.code()))
}

fn access_denied_is_alive(code: windows::core::HRESULT) -> bool {
    code == ERROR_ACCESS_DENIED.to_hresult()
}

fn creation_time(process: HANDLE) -> windows::core::Result<u64> {
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }?;
    Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

fn same_start(a: u64, b: u64) -> bool {
    a.abs_diff(b) <= 20_000_000
}

fn changed_rollout(sessions: &Path, path: &Path) -> Option<PathBuf> {
    let relative = path.strip_prefix(sessions).unwrap_or(path);
    let ordinary = |component| match component {
        Component::Normal(name) => !name.as_encoded_bytes().contains(&b':'),
        _ => false,
    };
    (codex_name(relative.file_name()?)
        && relative.components().all(ordinary)
        && relative.components().count() <= CODEX_DEPTH)
        .then(|| sessions.join(relative))
}

fn reparse(metadata: &Metadata) -> bool {
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
}

fn ordinary_directory(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_dir() && !reparse(&metadata) {
        Ok(())
    } else {
        Err(io::ErrorKind::InvalidData.into())
    }
}

fn codex_metadata(sessions: &Path, path: &Path) -> io::Result<Metadata> {
    let relative = path
        .strip_prefix(sessions)
        .map_err(|_| io::ErrorKind::InvalidInput)?;
    let mut parent = sessions.to_path_buf();
    if let Some(directories) = relative.parent() {
        for component in directories.components() {
            parent.push(component);
            ordinary_directory(&parent)?;
        }
    }
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_file() && !reparse(&metadata) {
        Ok(metadata)
    } else {
        Err(io::ErrorKind::NotFound.into())
    }
}

fn codex_files(
    folder: &Path,
    depth: usize,
    found: &mut BTreeSet<PathBuf>,
    unavailable: &mut Vec<PathBuf>,
    stopped: &dyn Fn() -> bool,
) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        if stopped() {
            break;
        }
        let Ok(entry) = entry else {
            unavailable.push(folder.to_owned());
            continue;
        };
        let path = entry.path();
        match entry.metadata() {
            Ok(metadata) if reparse(&metadata) => {}
            Ok(metadata) if metadata.is_dir() && depth < CODEX_DEPTH => {
                let result = ordinary_directory(&path)
                    .and_then(|()| codex_files(&path, depth + 1, found, unavailable, stopped));
                if result.is_err_and(|error| {
                    !matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                    )
                }) {
                    unavailable.push(path);
                }
            }
            Ok(metadata) if !metadata.is_file() => {}
            _ if codex_name(&entry.file_name()) => {
                found.insert(path);
            }
            _ => {}
        }
    }
    Ok(())
}

fn expired(modified: SystemTime, now: SystemTime) -> bool {
    now.duration_since(modified)
        .is_ok_and(|age| age >= CODEX_QUIET)
}

#[derive(Default)]
struct Rollout {
    log: CodexLog,
    offset: u64,
    modified: Option<SystemTime>,
    failed_at: Option<SystemTime>,
    readable: bool,
    pending: bool,
}

impl Rollout {
    fn refresh(
        &mut self,
        sessions: &Path,
        path: &Path,
        now: SystemTime,
        budget: &mut u64,
    ) -> io::Result<()> {
        self.modified = Some(codex_metadata(sessions, path)?.modified()?);
        if self.expired(now) {
            return Ok(());
        }
        let mut file = open_record(path)?;
        let metadata = file.metadata()?;
        self.modified = Some(metadata.modified()?);
        if self.expired(now) {
            return Ok(());
        }
        let size = metadata.len();
        if size >= self.offset {
            return self.read(&mut file, size, budget);
        }

        // Keep the last record if reading the shortened file fails.
        let mut restarted = Self::default();
        restarted.read(&mut file, size, budget)?;
        self.log = restarted.log;
        self.offset = restarted.offset;
        self.pending = restarted.pending;
        Ok(())
    }

    fn fail(&mut self, now: SystemTime) {
        self.pending = false;
        self.failed_at.get_or_insert(now);
        // A write time in the future would keep the retries going for ever.
        if self.modified.is_some_and(|written| written > now) {
            self.modified = None;
        }
    }

    fn needs_retry(&self) -> bool {
        self.pending || self.failed_at.is_some()
    }

    fn deadline(&self) -> Option<SystemTime> {
        self.modified.or(self.failed_at)?.checked_add(CODEX_QUIET)
    }

    fn expired(&self, now: SystemTime) -> bool {
        self.deadline().is_some_and(|deadline| now >= deadline)
    }
    fn read(&mut self, file: &mut File, size: u64, budget: &mut u64) -> io::Result<()> {
        self.pending = size > self.offset;
        if !self.pending {
            return Ok(());
        }

        let first = self.offset == 0;
        if first {
            let mut header = Vec::new();
            let mut reader = BufReader::new((&mut *file).take(size.min(MIB)));
            reader.read_until(b'\n', &mut header)?;
            self.log.feed(&header);
            self.offset = header.len() as u64;
            if size - self.offset > CODEX_TAIL {
                self.offset = size - CODEX_TAIL;
                self.log.skip_to_line_start();
            } else if self.offset == MIB && !header.ends_with(b"\n") {
                self.log.skip_to_line_start();
            }
        }

        file.seek(SeekFrom::Start(self.offset))?;
        let mut remaining = size - self.offset;
        if !first {
            remaining = remaining.min(*budget);
        }
        let mut bytes = [0; 64 * 1024];
        while remaining > 0 {
            let limit = remaining.min(bytes.len() as u64) as usize;
            let n = match file.read(&mut bytes[..limit]) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                result => result?,
            };
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.log.feed(&bytes[..n]);
            self.offset += n as u64;
            remaining -= n as u64;
            if !first {
                *budget -= n as u64;
            }
        }
        self.pending = size > self.offset;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use island_core::agents::AgentState;
    use std::sync::atomic::{AtomicU64, Ordering};
    use windows::Win32::System::Threading::GetCurrentProcess;

    const STARTED: u64 = 134_000_000_000_000_000;
    const META: &str = concat!(
        r#"{"type":"session_meta","payload":{"id":"demo","cwd":"/work/demo"}}"#,
        "\n"
    );

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "islora-agent-reader-{}-{}-{}",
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

        fn record(&self, leaf: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
            let path = self.0.join("sessions").join(leaf);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, bytes).unwrap();
            path
        }

        fn claude(&self) -> Reader {
            Reader::new(Some(self.0.clone()), None)
        }

        fn codex(&self) -> Reader {
            Reader::new(None, Some(self.0.clone()))
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn claude_text(status: &str) -> String {
        format!(
            r#"{{"pid":42,"sessionId":"demo","cwd":"/work/demo","procStart":"{STARTED}","status":"{status}","statusUpdatedAt":7}}"#
        )
    }

    fn event(kind: &str) -> String {
        format!(
            "{{\"timestamp\":\"2026-12-30T18:28:00Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"{kind}\"}}}}\n"
        )
    }

    fn working() -> String {
        format!("{META}{}", event("task_started"))
    }

    #[test]
    fn key_files_are_never_opened() {
        let temp = Temp::new();
        temp.record("private.key", claude_text("idle"));
        temp.record("ignored.json.key", claude_text("idle"));
        temp.record("nested/42.json", claude_text("idle"));
        let mut reader = temp.claude();
        reader.refresh_claude_with(|_, _| true);
        assert!(reader.update().records.is_empty());
        assert_eq!(reader.update().claude, SourceHealth::Found);
        assert!(!claude_name(OsStr::new("private.key")));
        assert!(claude_name(OsStr::new("42.json")));
    }

    #[test]
    fn a_dead_process_drops_its_session() {
        let temp = Temp::new();
        temp.record("42.json", claude_text("busy"));
        let mut reader = temp.claude();
        reader.refresh_claude_with(|_, _| true);
        assert_eq!(reader.processes(), [(42, STARTED)]);
        reader.refresh_claude_with(|_, _| false);
        assert!(reader.update().records.is_empty());
        assert!(reader.processes().is_empty());
    }

    #[test]
    fn a_reused_pid_drops_its_session() {
        let temp = Temp::new();
        temp.record("42.json", claude_text("busy"));
        let mut reader = temp.claude();
        reader.refresh_claude_with(|_, _| true);
        reader
            .refresh_claude_with(|pid, start| pid == 42 && same_start(start, STARTED + 20_000_001));
        assert!(reader.update().records.is_empty());
    }

    #[test]
    fn the_test_process_matches_its_creation_time() {
        let process = unsafe { GetCurrentProcess() };
        let started = creation_time(process).unwrap();
        assert!(process_alive(std::process::id(), started));
        assert!(process_alive(std::process::id(), started + 20_000_000));
        assert!(!process_alive(std::process::id(), started + 20_000_001));
    }

    #[test]
    fn a_half_written_file_keeps_the_last_state() {
        let temp = Temp::new();
        let file = temp.record("42.json", claude_text("idle"));
        let mut reader = temp.claude();
        reader.refresh_claude_with(|_, _| true);
        fs::write(&file, "{").unwrap();
        reader.refresh_claude_with(|_, _| true);
        assert_eq!(reader.update().records[0].state, AgentState::Ready);
        assert_eq!(reader.update().claude, SourceHealth::Unreadable);
        fs::remove_file(file).unwrap();
        reader.refresh_claude_with(|_, _| true);
        assert!(reader.update().records.is_empty());
    }

    #[test]
    fn an_unknown_status_keeps_the_known_session() {
        let temp = Temp::new();
        let file = temp.record("42.json", claude_text("busy"));
        temp.record("43.json", claude_text("unknown"));
        let mut reader = temp.claude();
        reader.refresh_claude_with(|_, _| true);
        fs::write(file, claude_text("unknown")).unwrap();
        reader.refresh_claude_with(|_, _| true);
        let update = reader.update();
        assert_eq!(update.records.len(), 1);
        assert_eq!(update.records[0].state, AgentState::Working);
        assert_eq!(update.claude, SourceHealth::Found);
    }

    #[test]
    fn only_the_appended_part_is_read() {
        use std::io::Write;
        let temp = Temp::new();
        let original = format!("{}\n", working());
        let file = temp.record("nested/rollout-demo.jsonl", &original);
        let mut reader = temp.codex();
        reader.refresh_codex(None, SystemTime::now());
        assert_eq!(reader.update().records[0].state, AgentState::Working);
        // The old bytes now describe a completed turn at the same offset.
        let rewritten = format!("{META}{}", event("task_complete"));
        assert_eq!(rewritten.len(), original.len());
        fs::write(&file, rewritten).unwrap();
        let mut writer = OpenOptions::new().append(true).open(&file).unwrap();
        let extra = event("unrelated");
        writer.write_all(extra.as_bytes()).unwrap();
        drop(writer);

        reader.refresh_codex(Some(std::slice::from_ref(&file)), SystemTime::now());
        let update = reader.update();
        assert_eq!(update.records[0].state, AgentState::Working);
        assert_eq!(
            reader.codex_logs[&file].offset,
            (original.len() + extra.len()) as u64
        );
    }

    #[test]
    fn a_large_codex_file_is_read_from_its_end() {
        let temp = Temp::new();
        let mut log = working();
        log.push_str(&"x".repeat(5 * 1024 * 1024));
        log.push('\n');
        log.push_str(&event("task_complete"));
        temp.record("rollout-demo.jsonl", log);
        let mut reader = temp.codex();
        reader.refresh_codex(None, SystemTime::now());
        assert_eq!(reader.update().records[0].state, AgentState::Ready);
        // A turn present only before the tail must not be used.
        temp.record(
            "rollout-demo.jsonl",
            format!("{}{}\n", working(), "x".repeat(6 * 1024 * 1024)),
        );
        let mut reader = temp.codex();
        reader.refresh_codex(None, SystemTime::now());
        assert!(reader.update().records.is_empty());
        assert_eq!(reader.update().codex, SourceHealth::Found);
    }

    #[test]
    fn codex_stops_at_six_levels_for_full_and_changed_reads() {
        let temp = Temp::new();
        temp.record("a/b/c/d/e/rollout-within.jsonl", working());
        let outside = temp.record(
            "a/b/c/d/e/f/rollout-beyond.jsonl",
            working().replace("demo", "outside"),
        );
        let mut reader = temp.codex();
        reader.refresh_codex(None, SystemTime::now());
        assert_eq!(reader.update().records.len(), 1);
        reader.refresh_codex(Some(&[outside]), SystemTime::now());
        let update = reader.update();
        assert_eq!(update.records.len(), 1);
        assert_eq!(update.records[0].id, "demo");
    }

    #[test]
    fn a_large_append_continues_on_the_next_refresh() {
        use std::io::Write;
        let temp = Temp::new();
        let file = temp.record("rollout-demo.jsonl", working());
        let mut reader = temp.codex();
        reader.refresh_codex(None, SystemTime::now());
        let mut writer = OpenOptions::new().append(true).open(&file).unwrap();
        writer.write_all(&vec![b'x'; 16 * 1024 * 1024]).unwrap();
        writer.write_all(b"\n").unwrap();
        writer.write_all(event("task_complete").as_bytes()).unwrap();
        drop(writer);

        reader.refresh_codex(Some(&[file]), SystemTime::now());
        assert_eq!(reader.update().records[0].state, AgentState::Working);
        reader.refresh_codex(Some(&[]), SystemTime::now());
        assert_eq!(reader.update().records[0].state, AgentState::Ready);
    }

    #[test]
    fn a_shortened_file_starts_again() {
        let temp = Temp::new();
        let file = temp.record(
            "rollout-demo.jsonl",
            format!("{}{}\n", working(), " ".repeat(2048)),
        );
        let mut reader = temp.codex();
        reader.refresh_codex(None, SystemTime::now());
        assert_eq!(reader.update().records[0].state, AgentState::Working);
        fs::write(&file, format!("{META}{}", event("task_complete"))).unwrap();
        reader.refresh_codex(Some(&[file]), SystemTime::now());
        assert_eq!(reader.update().records[0].state, AgentState::Ready);
    }

    #[test]
    fn a_silent_working_session_leaves_after_thirty_minutes() {
        let temp = Temp::new();
        let file = temp.record("rollout-demo.jsonl", working());
        let written = fs::metadata(&file).unwrap().modified().unwrap();
        let limit = written + Duration::from_secs(30 * 60);
        let mut reader = temp.codex();
        reader.refresh_codex(None, limit - Duration::from_secs(1));
        assert_eq!(reader.update().records[0].state, AgentState::Working);
        assert_eq!(reader.codex_deadline(), Some(limit));
        reader.refresh_codex(Some(&[]), limit);
        assert!(reader.update().records.is_empty());
        assert_eq!(reader.codex_deadline(), None);
        reader.refresh_codex(None, limit);
        assert!(reader.update().records.is_empty());
    }

    #[test]
    fn an_access_error_does_not_drop_the_others() {
        let temp = Temp::new();
        let locked = temp.record("42.json", claude_text("idle"));
        temp.record("43.json", claude_text("idle").replace("demo", "other"));
        let mut reader = temp.claude();
        let guard = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(locked)
            .unwrap();
        reader.refresh_claude_with(|_, _| true);
        let update = reader.update();
        assert_eq!(update.claude, SourceHealth::Found);
        assert_eq!(update.records.len(), 1);
        assert_eq!(update.records[0].id, "other");
        drop(guard);
    }

    #[test]
    fn a_missing_folder_is_missing_not_an_error() {
        let temp = Temp::new();
        let mut reader = Reader::new(Some(temp.0.clone()), Some(temp.0.clone()));
        reader.refresh_claude();
        reader.refresh_codex(None, SystemTime::now());
        let update = reader.update();
        assert_eq!(update.claude, SourceHealth::Missing);
        assert_eq!(update.codex, SourceHealth::Missing);
        assert!(update.records.is_empty());
    }

    #[test]
    fn an_exited_process_with_an_open_handle_is_dead() {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;

        let cmd = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/where.exe");
        let mut child = Command::new(cmd)
            .arg("/?")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .unwrap();
        let pid = child.id();
        let _ = child.wait().unwrap();
        let started = creation_time(HANDLE(child.as_raw_handle())).unwrap();
        let held = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.unwrap();
        let observed = creation_time(held);
        let _ = unsafe { CloseHandle(held) };
        assert_eq!(observed.unwrap(), started);
        assert!(!process_alive(pid, started));
    }

    #[test]
    fn access_denied_counts_as_alive() {
        use windows::Win32::Foundation::ERROR_INVALID_PARAMETER;

        assert!(access_denied_is_alive(ERROR_ACCESS_DENIED.to_hresult()));
        assert!(!access_denied_is_alive(
            ERROR_INVALID_PARAMETER.to_hresult()
        ));
    }

    #[test]
    fn claude_reads_at_most_256_files() {
        let temp = Temp::new();
        for n in 0..257 {
            temp.record(&format!("{n}.json"), claude_text("busy"));
        }
        let mut reader = temp.claude();
        reader.refresh_claude_with(|_, _| true);
        assert_eq!(reader.update().records.len(), 256);
    }

    #[test]
    fn claude_does_not_use_an_oversized_file() {
        let temp = Temp::new();
        let mut text = claude_text("busy");
        text.push_str(&" ".repeat(256 * 1024 - text.len()));
        temp.record("fits.json", &text);
        temp.record("too-big.json", format!("{text} "));
        let mut reader = temp.claude();
        reader.refresh_claude_with(|_, _| true);
        assert_eq!(reader.update().records.len(), 1);
        fs::remove_file(temp.0.join("sessions/fits.json")).unwrap();
        reader.refresh_claude_with(|_, _| true);
        assert!(reader.update().records.is_empty());
        assert_eq!(reader.update().claude, SourceHealth::Unreadable);
        assert_eq!(reader.retry_after(), None);
    }

    #[test]
    fn disabled_sources_are_off() {
        let mut reader = Reader::new(None, None);
        reader.refresh_claude();
        reader.refresh_codex(None, SystemTime::now());
        let update = reader.update();
        assert_eq!(update.claude, SourceHealth::Off);
        assert_eq!(update.codex, SourceHealth::Off);
        assert!(update.records.is_empty());
        assert_eq!(reader.retry_after(), None);
    }

    #[test]
    fn a_fresh_codex_scan_skips_old_files() {
        let temp = Temp::new();
        let old = temp.record("rollout-old.jsonl", working().replace("demo", "old"));
        let new = temp.record("rollout-new.jsonl", working());
        let now = SystemTime::now();
        let cutoff = now - Duration::from_secs(30 * 60);
        File::options()
            .write(true)
            .open(old)
            .unwrap()
            .set_modified(cutoff)
            .unwrap();
        File::options()
            .write(true)
            .open(new)
            .unwrap()
            .set_modified(cutoff + Duration::from_secs(1))
            .unwrap();

        let mut reader = temp.codex();
        reader.refresh_codex(None, now);
        let update = reader.update();
        assert_eq!(update.records.len(), 1);
        assert_eq!(update.records[0].id, "demo");
    }

    #[test]
    fn codex_stays_unreadable_after_an_empty_refresh() {
        let temp = Temp::new();
        let file = temp.record("rollout-bad.jsonl", "{\n");
        let written = fs::metadata(file).unwrap().modified().unwrap();
        let mut reader = temp.codex();
        reader.refresh_codex(None, written);
        assert_eq!(reader.update().codex, SourceHealth::Unreadable);
        assert_eq!(reader.retry_after(), None);

        reader.refresh_codex(Some(&[]), written + Duration::from_secs(1));
        assert_eq!(reader.update().codex, SourceHealth::Unreadable);
        reader.refresh_codex(Some(&[]), written + Duration::from_secs(30 * 60));
        assert_eq!(reader.update().codex, SourceHealth::Found);
    }

    #[test]
    fn a_readable_unchanged_codex_file_keeps_health_found() {
        let temp = Temp::new();
        temp.record("rollout-good.jsonl", working());
        let mut reader = temp.codex();
        reader.refresh_codex(None, SystemTime::now());
        let bad = temp.record("rollout-bad.jsonl", "{\n");
        reader.refresh_codex(Some(&[bad]), SystemTime::now());
        let update = reader.update();
        assert_eq!(update.records.len(), 1);
        assert_eq!(update.codex, SourceHealth::Found);
    }

    #[test]
    fn the_codex_append_budget_requests_an_immediate_retry() {
        use std::io::Write;

        let temp = Temp::new();
        let file = temp.record("rollout-demo.jsonl", working());
        let mut reader = temp.codex();
        reader.refresh_codex(None, SystemTime::now());
        let mut writer = OpenOptions::new().append(true).open(&file).unwrap();
        writer.write_all(&vec![b'x'; 16 * 1024 * 1024]).unwrap();
        writer.write_all(b"\n").unwrap();
        writer.write_all(event("task_complete").as_bytes()).unwrap();
        drop(writer);

        reader.refresh_codex(Some(&[file]), SystemTime::now());
        assert_eq!(reader.retry_after(), Some(Duration::ZERO));
        reader.refresh_codex(Some(&[]), SystemTime::now());
        assert_eq!(reader.update().records[0].state, AgentState::Ready);
        assert_eq!(reader.retry_after(), None);
    }

    #[test]
    fn codex_retries_a_locked_file_and_keeps_its_last_record() {
        use std::io::Write;
        let temp = Temp::new();
        let file = temp.record("rollout-demo.jsonl", working());
        let mut reader = temp.codex();
        reader.refresh_codex(None, SystemTime::now());

        let lock = OpenOptions::new()
            .write(true)
            .share_mode(0)
            .open(&file)
            .unwrap();
        reader.refresh_codex(Some(std::slice::from_ref(&file)), SystemTime::now());
        assert_eq!(reader.update().records[0].state, AgentState::Working);
        assert_eq!(reader.retry_after(), Some(Duration::from_secs(2)));
        reader.refresh_codex(Some(&[]), SystemTime::now());
        assert_eq!(reader.retry_after(), Some(Duration::from_secs(2)));
        drop(lock);

        let mut writer = OpenOptions::new().append(true).open(&file).unwrap();
        writer.write_all(event("task_complete").as_bytes()).unwrap();
        drop(writer);
        reader.refresh_codex(Some(&[]), SystemTime::now());
        assert_eq!(reader.update().records[0].state, AgentState::Ready);
        assert_eq!(reader.retry_after(), None);
    }

    #[test]
    fn codex_stops_retrying_when_the_known_write_time_expires() {
        let temp = Temp::new();
        let file = temp.record("rollout-demo.jsonl", working());
        let written = fs::metadata(&file).unwrap().modified().unwrap();
        let mut reader = temp.codex();
        reader.refresh_codex(None, written);
        let _lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap();
        reader.refresh_codex(Some(&[file]), written + Duration::from_secs(1));
        assert_eq!(reader.retry_after(), Some(Duration::from_secs(2)));

        reader.refresh_codex(Some(&[]), written + Duration::from_secs(30 * 60));
        assert!(reader.update().records.is_empty());
        assert_eq!(reader.retry_after(), None);
    }

    #[test]
    fn a_codex_failure_without_a_write_time_expires_from_its_first_attempt() {
        let temp = Temp::new();
        temp.record("ignored.txt", "");
        let invalid = temp.0.join("sessions/rollout-\0.jsonl");
        let now = SystemTime::now();
        let mut reader = temp.codex();
        reader.refresh_codex(Some(&[invalid]), now);
        assert_eq!(reader.retry_after(), Some(Duration::from_secs(2)));

        reader.refresh_codex(Some(&[]), now + Duration::from_secs(30 * 60 - 1));
        assert_eq!(reader.retry_after(), Some(Duration::from_secs(2)));
        reader.refresh_codex(Some(&[]), now + Duration::from_secs(30 * 60));
        assert_eq!(reader.retry_after(), None);
        assert_eq!(reader.update().codex, SourceHealth::Found);
    }

    #[test]
    fn claude_retries_a_locked_file_but_a_partial_record_waits_for_a_change() {
        let temp = Temp::new();
        let file = temp.record("42.json", claude_text("busy"));
        let mut reader = temp.claude();
        reader.refresh_claude_with(|_, _| true);
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap();
        reader.refresh_claude_with(|_, _| true);
        assert_eq!(reader.update().records[0].state, AgentState::Working);
        assert_eq!(reader.retry_after(), Some(Duration::from_secs(2)));
        drop(lock);

        fs::write(&file, "{").unwrap();
        reader.refresh_claude_with(|_, _| true);
        assert_eq!(reader.update().records[0].state, AgentState::Working);
        assert_eq!(reader.retry_after(), None);
    }

    fn lock_with_a_future_time(path: &Path) -> File {
        let file = OpenOptions::new()
            .write(true)
            .share_mode(0)
            .open(path)
            .unwrap();
        file.set_modified(SystemTime::now() + Duration::from_secs(24 * 60 * 60))
            .unwrap();
        file
    }

    #[test]
    fn a_future_write_time_counts_from_when_it_was_first_seen() {
        let temp = Temp::new();
        let claude = temp.record("42.json", claude_text("busy"));
        let codex = temp.record("rollout-demo.jsonl", working());
        let index = temp.0.join("session_index.jsonl");
        fs::write(&index, "").unwrap();
        let _locks = [&claude, &codex, &index].map(|path| lock_with_a_future_time(path));

        let mut reader = temp.claude();
        reader.refresh_claude_with(|_, _| true);
        let first = reader.claude_failures[&claude];
        assert!(first <= SystemTime::now());
        reader.refresh_claude_with(|_, _| true);
        assert_eq!(reader.claude_failures[&claude], first);

        let mut reader = temp.codex();
        let now = SystemTime::now();
        reader.refresh_codex(None, now);
        assert_eq!(reader.retry_after(), Some(Duration::from_secs(2)));
        reader.refresh_codex(Some(&[]), now + CODEX_QUIET);
        assert_eq!(reader.retry_after(), None);
    }

    #[test]
    fn a_stopped_scan_reads_no_more_files() {
        let temp = Temp::new();
        for index in 0..8 {
            temp.record(&format!("rollout-{index}.jsonl"), working());
        }
        let mut reader = temp.codex();
        let asked = std::cell::Cell::new(0);
        reader.stop_when(move || {
            asked.set(asked.get() + 1);
            asked.get() > 12
        });
        reader.refresh_codex(None, SystemTime::now());
        let read = reader.codex_logs.len();
        assert!(read > 0 && read < 8, "{read} files read");
    }

    #[test]
    fn the_configured_folder_takes_precedence_over_the_profile() {
        let temp = Temp::new();
        let default = Some(temp.0.join(".claude"));
        let profile = Some(temp.0.clone().into_os_string());
        let custom = temp.0.join("custom");
        assert_eq!(
            choose_folder(
                Some(custom.clone().into_os_string()),
                profile.clone(),
                ".claude"
            ),
            Some(custom)
        );
        assert_eq!(
            choose_folder(Some(OsString::new()), profile, ".claude"),
            default
        );
        assert_eq!(choose_folder(None, Some(OsString::new()), ".codex"), None);
    }

    #[test]
    fn names_retry_after_the_index_is_unlocked() {
        let temp = Temp::new();
        temp.record("rollout-demo.jsonl", working());
        let index = temp.0.join("session_index.jsonl");
        fs::write(&index, "{\"id\":\"demo\",\"thread_name\":\"Sample\"}\n").unwrap();
        let lock = OpenOptions::new()
            .write(true)
            .share_mode(0)
            .open(index)
            .unwrap();
        let mut reader = temp.codex();
        reader.refresh_codex(None, SystemTime::now());
        assert!(reader.update().records[0].name.is_empty());
        assert_eq!(reader.retry_after(), Some(Duration::from_secs(2)));
        drop(lock);

        reader.refresh_codex(Some(&[]), SystemTime::now());
        assert_eq!(reader.update().records[0].name, "Sample");
        assert_eq!(reader.retry_after(), None);
    }

    #[test]
    fn names_follow_the_index_and_ignore_its_older_bytes() {
        let temp = Temp::new();
        temp.record("rollout-demo.jsonl", working());
        let index = temp.0.join("session_index.jsonl");
        fs::write(&index, "{\"id\":\"demo\",\"thread_name\":\"Before\"}\n").unwrap();
        let mut reader = temp.codex();
        reader.refresh_codex(None, SystemTime::now());
        assert_eq!(reader.update().records[0].name, "Before");
        fs::write(
            &index,
            format!(
                "{{\"id\":\"demo\",\"thread_name\":\"Before\"}}\n{}\n",
                "x".repeat(1024 * 1024)
            ),
        )
        .unwrap();
        reader.refresh_codex(Some(std::slice::from_ref(&index)), SystemTime::now());
        assert!(reader.update().records[0].name.is_empty());
        fs::write(&index, "{\"id\":\"demo\",\"thread_name\":\"After\"}\n").unwrap();
        reader.refresh_codex(Some(&[index]), SystemTime::now());
        assert_eq!(reader.update().records[0].name, "After");
    }
}
