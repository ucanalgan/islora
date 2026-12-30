//! Read the session records that Claude and Codex keep on this computer.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use island_core::agents::{AgentRecord, ClaudeEntry, CodexLog, CodexNames, Parsed, parse_claude};
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

const MIB: u64 = 1024 * 1024;
const CLAUDE_LIMIT: u64 = 256 * 1024;
const CODEX_TAIL: u64 = 4 * MIB;
const CODEX_APPEND_LIMIT: u64 = 16 * MIB;
const CODEX_DEPTH: usize = 6;
const CODEX_QUIET: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceHealth {
    Off,
    Found,
    Missing,
    Unreadable,
}

// The session watch sends this to the window.
#[allow(dead_code)]
pub struct AgentUpdate {
    pub records: Vec<AgentRecord>,
    pub claude: SourceHealth,
    pub codex: SourceHealth,
}

// The session watch uses this to locate Claude's records.
#[allow(dead_code)]
pub fn claude_folder() -> Option<PathBuf> {
    choose_folder(
        std::env::var_os("CLAUDE_CONFIG_DIR"),
        std::env::var_os("USERPROFILE"),
        ".claude",
    )
}

// The session watch uses this to locate Codex's records.
#[allow(dead_code)]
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
    codex_logs: BTreeMap<PathBuf, Rollout>,
    names: CodexNames,
    names_stamp: Option<(u64, SystemTime)>,
}

impl Reader {
    // The session watch owns one reader.
    #[allow(dead_code)]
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
            codex_logs: BTreeMap::new(),
            names: CodexNames::default(),
            names_stamp: None,
        }
    }

    // The session watch calls this after file or process changes.
    #[allow(dead_code)]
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
                self.claude_entries.retain(|_, entry| {
                    self.claude_health != SourceHealth::Missing
                        && alive(entry.pid, entry.started_filetime)
                });
                return;
            }
        };
        let mut health = FileHealth::default();
        let mut next = BTreeMap::new();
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
                Err(_) => Parsed::Unreadable,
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
    }

    // The session watch supplies changed paths and wakes at the deadline.
    #[allow(dead_code)]
    pub fn refresh_codex(&mut self, changed: Option<&[PathBuf]>, now: SystemTime) {
        let Some(folder) = &self.codex else {
            return;
        };
        let sessions = folder.join("sessions");
        let index = folder.join("session_index.jsonl");
        let source = ordinary_directory(folder);
        if source.is_ok() {
            self.refresh_names(&index);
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
                        .filter(|(_, log)| log.pending)
                        .map(|(path, _)| path.clone()),
                );
            }
            None => {
                let mut unavailable = Vec::new();
                if let Err(error) = codex_files(&sessions, 1, &mut candidates, &mut unavailable) {
                    self.codex_unavailable(&error, now);
                    return;
                }
                self.codex_logs.retain(|path, _| {
                    candidates.contains(path)
                        || unavailable.iter().any(|folder| path.starts_with(folder))
                });
            }
        }

        let mut health = FileHealth::default();
        let mut budget = CODEX_APPEND_LIMIT;
        for path in candidates {
            let outcome = codex_metadata(&sessions, &path).and_then(|metadata| {
                let modified = metadata.modified()?;
                if expired(modified, now) {
                    self.codex_logs.remove(&path);
                    return Ok(None);
                }
                let mut file = open_record(&path)?;
                let metadata = file.metadata()?;
                let modified = metadata.modified()?;
                if expired(modified, now) {
                    self.codex_logs.remove(&path);
                    return Ok(None);
                }
                let log = self
                    .codex_logs
                    .entry(path.clone())
                    .or_insert_with(|| Rollout {
                        log: CodexLog::default(),
                        offset: 0,
                        modified,
                        pending: false,
                    });
                log.modified = modified;
                log.read(&mut file, metadata.len(), &mut budget)?;
                Ok(Some(!matches!(
                    log.log.record(&self.names),
                    Parsed::Unreadable
                )))
            });
            match outcome {
                Ok(Some(readable)) => health.observe(readable),
                Ok(None) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    self.codex_logs.remove(&path);
                }
                Err(_) => health.observe(false),
            }
        }
        self.codex_logs.retain(|_, log| !expired(log.modified, now));
        self.codex_health = health.finish();
    }

    fn codex_unavailable(&mut self, error: &io::Error, now: SystemTime) {
        self.codex_health = unavailable(error);
        self.codex_logs.retain(|_, log| {
            self.codex_health != SourceHealth::Missing && !expired(log.modified, now)
        });
    }

    fn refresh_names(&mut self, index: &Path) {
        let result = (|| {
            let mut file = open_record(index)?;
            let metadata = file.metadata()?;
            let stamp = (metadata.len(), metadata.modified()?);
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
        if result.is_err_and(|error| error.kind() == io::ErrorKind::NotFound) {
            self.names = CodexNames::default();
            self.names_stamp = None;
        }
    }

    // The session watch sends the current records and source health.
    #[allow(dead_code)]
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
    #[allow(dead_code)]
    pub fn processes(&self) -> Vec<(u32, u64)> {
        self.claude_entries
            .values()
            .map(|entry| (entry.pid, entry.started_filetime))
            .collect()
    }

    // The session watch wakes when an idle log can be forgotten.
    #[allow(dead_code)]
    pub fn codex_deadline(&self) -> Option<SystemTime> {
        self.codex_logs
            .values()
            .filter_map(|log| log.modified.checked_add(CODEX_QUIET))
            .min()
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
        Err(error) => return error.code() == ERROR_ACCESS_DENIED.to_hresult(),
    };
    let started = creation_time(process);
    let _ = unsafe { CloseHandle(process) };
    match started {
        Ok(started) => same_start(started, started_filetime),
        Err(error) => error.code() == ERROR_ACCESS_DENIED.to_hresult(),
    }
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
) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let Ok(entry) = entry else {
            unavailable.push(folder.to_owned());
            continue;
        };
        let path = entry.path();
        match entry.metadata() {
            Ok(metadata) if reparse(&metadata) => {}
            Ok(metadata) if metadata.is_dir() && depth < CODEX_DEPTH => {
                let result = ordinary_directory(&path)
                    .and_then(|()| codex_files(&path, depth + 1, found, unavailable));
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

struct Rollout {
    log: CodexLog,
    offset: u64,
    modified: SystemTime,
    pending: bool,
}

impl Rollout {
    fn read(&mut self, file: &mut File, size: u64, budget: &mut u64) -> io::Result<()> {
        if size < self.offset {
            self.offset = 0;
            self.log = CodexLog::default();
        }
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
                break;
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
