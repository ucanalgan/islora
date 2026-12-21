//! Looks for a newer release and downloads it. Nothing is trusted until the
//! manifest's signature verifies against the release key; the exe is then only
//! accepted when its size and SHA-256 match that manifest.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use island_core::update::{self, MAX_EXE_BYTES, Manifest, UpdateStatus, Version};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::platform::http_get::get_bytes;
use crate::platform::update_install::{self, InstallError};
use crate::platform::update_verify::{RELEASE_PUBLIC_KEY, sha256, verify};

pub const MSG_UPDATE: u32 = WM_APP + 31;

const RELEASE_URL: &str = "https://github.com/ucanalgan/islora/releases/latest/download/";
/// The releases by tag, for the exe of one particular version.
const DOWNLOAD_URL: &str = "https://github.com/ucanalgan/islora/releases/download/";
const USER_AGENT: &str = concat!("Islora/", env!("CARGO_PKG_VERSION"));
/// The manifest and its signature are a few hundred bytes.
const SMALL_FILE_BYTES: usize = 4 * 1024;
const SMALL_FILE_TIMEOUT: Duration = Duration::from_secs(20);
/// 50 MB in ten minutes is about 700 kbit/s; slower lines give up and retry
/// on the next click.
const EXE_TIMEOUT: Duration = Duration::from_secs(10 * 60);

pub struct Source {
    pub base_url: String,
    pub public_key: [u8; 64],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckResult {
    UpToDate,
    Available(Manifest),
    Failed,
}

/// What a worker thread found or did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    Checked(CheckResult),
    /// Whether the new exe is now in place.
    Installed(Result<(), InstallError>),
}

/// The one check or download under way.
pub struct Job {
    results: Receiver<Done>,
    failed: Done,
    /// Started by the daily timer, not by a click.
    pub automatic: bool,
    /// The exe an install replaces, read before the swap renames it.
    pub exe: Option<PathBuf>,
}

impl Job {
    /// The result once it is there. A worker that ended without one failed.
    pub fn take(&self) -> Option<Done> {
        match self.results.try_recv() {
            Ok(done) => Some(done),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(self.failed),
        }
    }
}

/// Where this copy's update stands.
pub struct Flow {
    pub status: UpdateStatus,
    /// The signed manifest behind `UpdateStatus::Available`.
    pub manifest: Option<Manifest>,
    pub job: Option<Job>,
    /// Kept beside the stored values, which may not be writable.
    pub checked_at: Option<u64>,
    /// Found by the daily check and not yet said, as when focus holds it back.
    pub unsaid: Option<Version>,
}

impl Default for Flow {
    fn default() -> Self {
        Self {
            status: UpdateStatus::Idle,
            manifest: None,
            job: None,
            checked_at: None,
            unsaid: None,
        }
    }
}

impl Flow {
    /// The version the island has to announce now. Each daily check that still
    /// finds one asks for it, so a notice nobody saw comes back the next day.
    pub fn take_notice(&mut self, held_back: bool) -> Option<Version> {
        if held_back {
            return None;
        }
        match self.status {
            // Nothing says that the version is gone.
            UpdateStatus::Idle | UpdateStatus::Checking | UpdateStatus::Failed => None,
            status => self
                .unsaid
                .take()
                .filter(|&version| status == UpdateStatus::Available(version)),
        }
    }
}

/// Runs `work` on its own thread and posts `MSG_UPDATE` to `window` when it
/// ends. A thread that cannot start gives `failed`. So does a panic where it
/// unwinds (debug and test builds); release builds use `panic = "abort"`, so
/// there a worker panic ends the process.
pub fn start(
    window: HWND,
    automatic: bool,
    exe: Option<PathBuf>,
    failed: Done,
    work: impl FnOnce() -> Done + Send + 'static,
) -> Job {
    let (sender, results) = mpsc::channel();
    let window = window.0 as isize;
    let post = move || unsafe {
        let window = HWND(window as *mut _);
        let _ = PostMessageW(Some(window), MSG_UPDATE, WPARAM(0), LPARAM(0));
    };
    let spawned = std::thread::Builder::new()
        .name("update".to_owned())
        .spawn(move || {
            let done =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or(failed);
            let _ = sender.send(done);
            post();
        });
    if spawned.is_err() {
        // The sender went with the closure, so `take` answers `failed`.
        post();
    }
    Job {
        results,
        failed,
        automatic,
        exe,
    }
}

/// Downloads what the manifest describes and puts it where `exe` is.
pub fn install(source: &Source, manifest: &Manifest, exe: &Path) -> Result<(), InstallError> {
    let bytes = download(source, manifest).ok_or(InstallError::Failed)?;
    update_install::swap(exe, &bytes)
}

/// Unix time in seconds, the unit of the stored check time. The calendar's
/// `unix_now` counts milliseconds.
pub fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Whether the daily check runs now. `has_source` is false in the copies that
/// never check.
pub fn auto_check_due(
    enabled: bool,
    has_source: bool,
    now: u64,
    stored: Option<u64>,
    this_run: Option<u64>,
) -> bool {
    enabled && has_source && update::check_due(now, stored) && update::check_due(now, this_run)
}

/// The newer version the menu offers. Until this run has checked, that is the
/// one announced before, unless the user turned the daily check off.
pub fn offered_version(
    current: Version,
    status: UpdateStatus,
    announced: Option<Version>,
    enabled: bool,
) -> Option<Version> {
    match status {
        UpdateStatus::Available(version) | UpdateStatus::NotWritable(version) => Some(version),
        UpdateStatus::UpToDate | UpdateStatus::Downloading(_) => None,
        UpdateStatus::Idle | UpdateStatus::Checking | UpdateStatus::Failed => {
            announced.filter(|&version| enabled && version > current)
        }
    }
}

/// What the settings show while a check runs. A check nobody asked for leaves
/// a known newer version on screen.
pub fn status_while_checking(current: UpdateStatus, automatic: bool) -> UpdateStatus {
    match current {
        UpdateStatus::Available(_) | UpdateStatus::NotWritable(_) if automatic => current,
        _ => UpdateStatus::Checking,
    }
}

pub fn status_after_check(current: UpdateStatus, result: CheckResult) -> UpdateStatus {
    match result {
        CheckResult::UpToDate => UpdateStatus::UpToDate,
        CheckResult::Available(manifest) => UpdateStatus::Available(manifest.version),
        // A failed automatic check does not take back what was already found.
        CheckResult::Failed if current == UpdateStatus::Checking => UpdateStatus::Failed,
        CheckResult::Failed => current,
    }
}

/// Where this copy may check for and install updates, if anywhere.
pub fn source() -> Option<Source> {
    let second_copy = std::env::args().any(|arg| arg == "--second-copy");
    decide(cfg!(debug_assertions), second_copy, test_override())
}

/// The test override exists in debug builds only.
#[cfg(debug_assertions)]
fn test_override() -> Option<(String, String)> {
    Some((
        std::env::var("ISLORA_UPDATE_URL").ok()?,
        std::env::var("ISLORA_UPDATE_KEY").ok()?,
    ))
}

#[cfg(not(debug_assertions))]
fn test_override() -> Option<(String, String)> {
    None
}

/// Release builds use the built-in source, and a second copy of one has none.
/// Debug builds, second copy or not, have none unless both override values are
/// given.
fn decide(debug: bool, second_copy: bool, overridden: Option<(String, String)>) -> Option<Source> {
    if !debug {
        if second_copy {
            return None;
        }
        return Some(Source {
            base_url: RELEASE_URL.to_owned(),
            public_key: update::parse_public_key(RELEASE_PUBLIC_KEY)?,
        });
    }
    let (url, key) = overridden?;
    let mut base_url = url.trim().to_owned();
    if base_url.is_empty() {
        return None;
    }
    if !base_url.ends_with('/') {
        base_url.push('/');
    }
    Some(Source {
        base_url,
        public_key: update::parse_public_key(key.trim())?,
    })
}

/// Fetches `update.txt` and `update.sig`, verifies the signature over the exact
/// bytes received, and only then reads the manifest.
pub fn check(source: &Source, current: Version) -> CheckResult {
    match fetch_manifest(source) {
        None => CheckResult::Failed,
        Some(manifest) if manifest.version > current => CheckResult::Available(manifest),
        Some(_) => CheckResult::UpToDate,
    }
}

fn fetch_manifest(source: &Source) -> Option<Manifest> {
    let small = |name: &str| {
        get_bytes(
            &format!("{}{name}", source.base_url),
            Some(USER_AGENT),
            SMALL_FILE_TIMEOUT,
            SMALL_FILE_BYTES,
        )
        .ok()
    };
    let text = small("update.txt")?;
    let signature = small("update.sig")?;
    if !verify(&source.public_key, &text, &signature) {
        return None;
    }
    update::parse_manifest(std::str::from_utf8(&text).ok()?)
}

/// Where the exe is fetched from. The built-in source names the manifest's own
/// release, so one published between the check and the click changes nothing.
/// A test source keeps its one folder.
fn exe_url(base_url: &str, version: Version) -> String {
    if base_url == RELEASE_URL {
        format!("{DOWNLOAD_URL}v{version}/islora.exe")
    } else {
        format!("{base_url}islora.exe")
    }
}

/// The exe the manifest describes, or `None` unless its size and SHA-256 match.
pub fn download(source: &Source, manifest: &Manifest) -> Option<Vec<u8>> {
    // The manifest parser already caps the size; the cap here is the reading's own.
    let limit = usize::try_from(manifest.size.min(MAX_EXE_BYTES)).ok()?;
    let bytes = get_bytes(
        &exe_url(&source.base_url, manifest.version),
        Some(USER_AGENT),
        EXE_TIMEOUT,
        limit,
    )
    .ok()?;
    (bytes.len() as u64 == manifest.size && sha256(&bytes)? == manifest.sha256).then_some(bytes)
}

#[cfg(test)]
pub(crate) mod test_server {
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpListener};
    use std::sync::mpsc::{self, Receiver};

    pub struct Server {
        pub base_url: String,
        /// Every request received, headers and all.
        pub requests: Receiver<String>,
    }

    /// Answers each path with its raw response, and anything else with a 404,
    /// on 127.0.0.1 until the tests end.
    pub fn serve(routes: Vec<(&str, Vec<u8>)>) -> Server {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let base_url = format!("http://{}/", listener.local_addr().unwrap());
        let (seen, requests) = mpsc::channel();
        let routes: Vec<(String, Vec<u8>)> = routes
            .into_iter()
            .map(|(path, response)| (path.to_owned(), response))
            .collect();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut request = Vec::new();
                let mut chunk = [0; 1024];
                while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => request.extend_from_slice(&chunk[..read]),
                    }
                }
                let request = String::from_utf8_lossy(&request).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                let _ = seen.send(request);
                let response = routes.iter().find(|(route, _)| *route == path).map_or_else(
                    || status("404 Not Found", b"Not Found"),
                    |(_, response)| response.clone(),
                );
                let _ = stream.write_all(&response);
            }
        });
        Server { base_url, requests }
    }

    fn status(status: &str, body: &[u8]) -> Vec<u8> {
        let mut response = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(body);
        response
    }

    pub fn ok(body: &[u8]) -> Vec<u8> {
        status("200 OK", body)
    }

    pub fn redirect(to: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::test_server::{Server, ok, redirect, serve};
    use super::*;
    use island_core::update::parse_public_key;

    // Made once with `openssl` and a throwaway P-256 key that was then deleted.
    const KEY: &str = "4b489fc1221a851532a8c7713f0764b3e273a384cecd48b976c51d375d5e7ccc\
                       758b667490467d146265dc34acc22cda8e00c6c2a7e484b758b68f43e9a89a01";
    const EXE: &[u8] = b"MZ a pretend islora.exe";
    const MANIFEST: &[u8] = b"version=1.1.0\nsize=23\n\
        sha256=9efef6f3697e0075fea6e39585b7771235ef7977f8ea815a3704da8bd54bb2d8\n";
    const SIGNATURE: &str = "304602210098b74c99ad19262447a923a80b53993f574685c7fee4e77481aa0a\
        deb825783e022100a8f813f7685b477e6a985627f8c32966131533cafe3b9602c63ad3976a6e1fda";
    /// A captive portal's page, and a good signature of exactly that page.
    const PAGE: &[u8] = b"<!DOCTYPE html><title>Sign in to the Wi-Fi</title>\n";
    const PAGE_SIGNATURE: &str = "3045022070c6cd3ea9a36f37530b8ce245e928ae92099b51ac65885cea7a\
        769522cd7704022100e29344f9b22a9ee40607ceee4417f5412fa3b1c84b753af1663f740b96eefa99";

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect()
    }

    fn source_at(base_url: &str) -> Source {
        Source {
            base_url: base_url.to_owned(),
            public_key: parse_public_key(KEY).unwrap(),
        }
    }

    fn release(manifest: &[u8], signature: &[u8]) -> Server {
        serve(vec![
            ("/update.txt", ok(manifest)),
            ("/update.sig", ok(signature)),
        ])
    }

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn checked(server: &Server, current: &str) -> CheckResult {
        check(&source_at(&server.base_url), version(current))
    }

    fn manifest() -> Manifest {
        island_core::update::parse_manifest(std::str::from_utf8(MANIFEST).unwrap()).unwrap()
    }

    #[test]
    fn a_newer_signed_release_is_available() {
        let server = release(MANIFEST, &bytes(SIGNATURE));
        assert_eq!(
            checked(&server, "1.0.2"),
            CheckResult::Available(manifest())
        );
    }

    #[test]
    fn the_same_or_an_older_release_is_up_to_date() {
        let server = release(MANIFEST, &bytes(SIGNATURE));
        for current in ["1.1.0", "1.1.1", "2.0.0"] {
            assert_eq!(
                checked(&server, current),
                CheckResult::UpToDate,
                "{current}"
            );
        }
    }

    #[test]
    fn release_files_behind_a_redirect_are_read() {
        let server = serve(vec![
            ("/update.txt", redirect("/v/update.txt")),
            ("/update.sig", redirect("/v/update.sig")),
            ("/v/update.txt", ok(MANIFEST)),
            ("/v/update.sig", ok(&bytes(SIGNATURE))),
        ]);
        assert_eq!(
            checked(&server, "1.0.2"),
            CheckResult::Available(manifest())
        );
    }

    #[test]
    fn anything_else_is_a_failed_check() {
        let good = bytes(SIGNATURE);
        let mut bad = good.clone();
        *bad.last_mut().unwrap() ^= 1;
        let altered = String::from_utf8_lossy(MANIFEST).replace("1.1.0", "9.9.9");
        let big = vec![b'x'; 4097];
        let cases: [(&str, &[u8], &[u8]); 6] = [
            ("a bad signature", MANIFEST, &bad),
            ("an altered manifest", altered.as_bytes(), &good),
            ("a page for both files", PAGE, PAGE),
            (
                "a signed page, not a manifest",
                PAGE,
                &bytes(PAGE_SIGNATURE),
            ),
            ("an oversize manifest", &big, &good),
            ("an oversize signature", MANIFEST, &big),
        ];
        for (case, manifest, signature) in cases {
            let server = release(manifest, signature);
            assert_eq!(checked(&server, "1.0.2"), CheckResult::Failed, "{case}");
        }
        for routes in [vec![], vec![("/update.txt", ok(MANIFEST))]] {
            assert_eq!(checked(&serve(routes), "1.0.2"), CheckResult::Failed);
        }
        // Offline: nothing listens on port 1. And an address that is none.
        for url in ["http://127.0.0.1:1/", "not an address/", ""] {
            assert_eq!(
                check(&source_at(url), version("1.0.2")),
                CheckResult::Failed
            );
        }
    }

    #[test]
    fn a_download_must_match_the_manifest() {
        let fetched = |response: Vec<u8>| {
            let server = serve(vec![("/islora.exe", response)]);
            download(&source_at(&server.base_url), &manifest())
        };
        assert_eq!(fetched(ok(EXE)).as_deref(), Some(EXE));
        let mut wrong = EXE.to_vec();
        wrong[0] ^= 1;
        assert_eq!(fetched(ok(&wrong)), None);
        assert_eq!(fetched(ok(&EXE[..EXE.len() - 1])), None);
        assert_eq!(fetched(ok(&[EXE, b"!"].concat())), None);
        // The connection drops before the announced length.
        let mut cut =
            b"HTTP/1.1 200 OK\r\nContent-Length: 23\r\nConnection: close\r\n\r\n".to_vec();
        cut.extend_from_slice(&EXE[..10]);
        assert_eq!(fetched(cut), None);
        assert_eq!(
            download(&source_at(&serve(vec![]).base_url), &manifest()),
            None
        );
    }

    #[test]
    fn the_built_in_source_fetches_the_exe_of_the_checked_version() {
        assert_eq!(
            exe_url(RELEASE_URL, version("1.2.3")),
            "https://github.com/ucanalgan/islora/releases/download/v1.2.3/islora.exe"
        );
        assert_eq!(
            exe_url("http://127.0.0.1:9/x/", version("1.2.3")),
            "http://127.0.0.1:9/x/islora.exe"
        );
    }

    #[test]
    fn a_release_build_uses_only_the_built_in_source() {
        let overridden = || Some(("http://127.0.0.1:9/".to_owned(), KEY.to_owned()));
        for given in [None, overridden()] {
            let source = decide(false, false, given).unwrap();
            assert_eq!(source.base_url, RELEASE_URL);
            assert_eq!(
                Some(source.public_key),
                parse_public_key(crate::platform::update_verify::RELEASE_PUBLIC_KEY)
            );
        }
    }

    #[test]
    fn a_debug_build_needs_both_overrides() {
        assert!(decide(true, false, None).is_none());
        for (url, key) in [
            ("", KEY),
            ("http://127.0.0.1:9/", ""),
            ("http://127.0.0.1:9/", "12"),
        ] {
            assert!(decide(true, false, Some((url.into(), key.into()))).is_none());
        }
        let source = decide(
            true,
            false,
            Some(("http://127.0.0.1:9/x".into(), KEY.into())),
        )
        .unwrap();
        assert_eq!(source.base_url, "http://127.0.0.1:9/x/");
        assert_eq!(Some(source.public_key), parse_public_key(KEY));
    }

    #[test]
    fn a_second_copy_has_a_source_only_with_the_debug_override() {
        let both = || Some(("http://127.0.0.1:9/".to_owned(), KEY.to_owned()));
        assert!(decide(false, true, None).is_none());
        assert!(decide(false, true, both()).is_none());
        assert!(decide(true, true, None).is_none());
        assert_eq!(
            decide(true, true, both()).unwrap().base_url,
            "http://127.0.0.1:9/"
        );
    }

    #[test]
    fn the_daily_check_needs_the_setting_a_source_and_a_due_time() {
        const DAY: u64 = 24 * 60 * 60;
        let now = 10 * DAY;
        let due = |enabled, debug, second_copy, stored, this_run| {
            let has_source = decide(debug, second_copy, None).is_some();
            auto_check_due(enabled, has_source, now, stored, this_run)
        };
        assert!(due(true, false, false, None, None));
        assert!(due(true, false, false, Some(now - DAY), None));
        assert!(!due(false, false, false, None, None), "setting off");
        assert!(!due(true, false, true, None, None), "second copy");
        assert!(!due(true, true, false, None, None), "debug build");
        assert!(!due(true, false, false, Some(now - DAY + 1), None));
        // Checked in this run, but the time could not be stored.
        assert!(!due(true, false, false, None, Some(now - 60)));
    }

    #[test]
    fn the_check_time_is_in_seconds() {
        let millis = u64::try_from(crate::sources::calendar::unix_now()).unwrap();
        assert!(unix_seconds().abs_diff(millis / 1_000) <= 2);
    }

    #[test]
    fn a_found_version_is_announced_once_per_check() {
        let new = version("1.3.0");
        let mut flow = Flow {
            status: UpdateStatus::Available(new),
            unsaid: Some(new),
            ..Flow::default()
        };
        // Focus holds it back without losing it.
        assert_eq!(flow.take_notice(true), None);
        assert_eq!(flow.take_notice(false), Some(new));
        assert_eq!(flow.take_notice(false), None);
        // The next daily check finds it again.
        flow.unsaid = Some(new);
        assert_eq!(flow.take_notice(false), Some(new));
    }

    #[test]
    fn a_failed_check_does_not_lose_a_held_back_version() {
        let new = version("1.3.0");
        let mut flow = Flow {
            unsaid: Some(new),
            ..Flow::default()
        };
        for status in [UpdateStatus::Checking, UpdateStatus::Failed] {
            flow.status = status;
            assert_eq!(flow.take_notice(false), None);
        }
        flow.status = UpdateStatus::Available(new);
        assert_eq!(flow.take_notice(false), Some(new));
    }

    #[test]
    fn a_version_being_installed_or_withdrawn_is_not_announced() {
        let new = version("1.3.0");
        for status in [
            UpdateStatus::Downloading(new),
            UpdateStatus::UpToDate,
            UpdateStatus::Available(version("1.4.0")),
        ] {
            let mut flow = Flow {
                status,
                unsaid: Some(new),
                ..Flow::default()
            };
            assert_eq!(flow.take_notice(false), None);
            assert_eq!(flow.unsaid, None);
        }
    }

    #[test]
    fn the_menu_offers_a_newer_version_until_it_is_installed() {
        use UpdateStatus::*;
        let (current, new) = (version("1.2.0"), version("1.3.0"));
        let offer =
            |status, announced, enabled| offered_version(current, status, announced, enabled);
        assert_eq!(offer(Available(new), None, true), Some(new));
        assert_eq!(offer(Available(new), None, false), Some(new));
        assert_eq!(offer(NotWritable(new), None, true), Some(new));
        // Known from before a restart.
        assert_eq!(offer(Idle, Some(new), true), Some(new));
        assert_eq!(offer(Failed, Some(new), true), Some(new));
        assert_eq!(offer(Idle, Some(new), false), None);
        assert_eq!(offer(UpToDate, Some(new), true), None);
        // This copy is that version by now.
        assert_eq!(offer(Idle, Some(current), true), None);
        assert_eq!(offer(Idle, None, true), None);
        assert_eq!(offer(Downloading(new), Some(new), true), None);
    }

    #[test]
    fn a_check_never_leaves_checking_behind() {
        use UpdateStatus as S;
        let found = CheckResult::Available(manifest());
        let newer = S::Available(manifest().version);
        for automatic in [false, true] {
            for before in [S::Idle, S::UpToDate, S::Failed, newer] {
                let during = status_while_checking(before, automatic);
                for result in [CheckResult::UpToDate, found, CheckResult::Failed] {
                    assert_ne!(status_after_check(during, result), S::Checking);
                }
            }
        }
        assert_eq!(status_while_checking(S::Idle, true), S::Checking);
        assert_eq!(status_while_checking(newer, false), S::Checking);
        // A failed automatic check keeps the version it had found.
        assert_eq!(status_while_checking(newer, true), newer);
        assert_eq!(status_after_check(newer, CheckResult::Failed), newer);
        assert_eq!(
            status_after_check(S::Checking, CheckResult::Failed),
            S::Failed
        );
    }

    #[test]
    fn a_panic_in_the_worker_is_a_failure() {
        let failed = Done::Checked(CheckResult::Failed);
        let job = start(HWND::default(), false, None, failed, || panic!("expected"));
        let mut done = None;
        while done.is_none() {
            std::thread::sleep(Duration::from_millis(5));
            done = job.take();
        }
        assert_eq!(done, Some(failed));
    }
}
