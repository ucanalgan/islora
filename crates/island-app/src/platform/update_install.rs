//! Replacing the running exe with a verified download, and starting it again.
//! Whatever goes wrong, the original name keeps a working exe.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallError {
    /// The folder does not let us create files.
    NotWritable,
    Failed,
}

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const AFTER_UPDATE: &str = "--after-update";

/// `<file name><suffix>` beside `path`, built on the OS string so any name works.
fn sibling(path: &Path, suffix: &str) -> Option<PathBuf> {
    let mut name: OsString = path.file_name()?.to_os_string();
    name.push(suffix);
    Some(path.with_file_name(name))
}

/// Deletes a file; a file that is not there is fine.
fn remove_if_present(path: &Path) -> Result<(), InstallError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err(InstallError::Failed),
    }
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), InstallError> {
    let map = |e: std::io::Error| match e.kind() {
        ErrorKind::PermissionDenied => InstallError::NotWritable,
        _ => InstallError::Failed,
    };
    let mut file = File::create(path).map_err(map)?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|_| InstallError::Failed)
}

/// Keeps the process from ending while the exe is being replaced. The value is
/// whether it is closed to further swaps.
struct Gate(Mutex<bool>);

impl Gate {
    const fn new() -> Self {
        Self(Mutex::new(false))
    }

    /// Runs `work` holding the gate, unless it is closed.
    fn run(&self, work: impl FnOnce() -> Result<(), InstallError>) -> Result<(), InstallError> {
        let closed = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if *closed {
            return Err(InstallError::Failed);
        }
        work()
    }

    /// Waits at most `wait` for work under way, then lets no more start.
    fn close(&self, wait: Duration) {
        let deadline = Instant::now() + wait;
        loop {
            match self.0.try_lock() {
                Ok(mut closed) => return *closed = true,
                Err(TryLockError::Poisoned(e)) => return *e.into_inner() = true,
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(TryLockError::WouldBlock) => return,
            }
        }
    }
}

static SWAP_GATE: Gate = Gate::new();

/// Puts `new_bytes` at `current_exe`, keeping the old file as `<name>.old`.
pub fn swap(current_exe: &Path, new_bytes: &[u8]) -> Result<(), InstallError> {
    SWAP_GATE.run(|| swap_with(current_exe, new_bytes, |from, to| fs::rename(from, to)))
}

/// For just before the process ends: waits for a swap under way, so the exe is
/// never left between its two renames, and lets no other start. A download does
/// not hold this up.
pub fn close_for_exit() {
    SWAP_GATE.close(Duration::from_secs(10));
}

/// `swap` with the rename passed in, so tests can make one fail.
fn swap_with(
    current_exe: &Path,
    new_bytes: &[u8],
    mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), InstallError> {
    let new = sibling(current_exe, ".new").ok_or(InstallError::Failed)?;
    let old = sibling(current_exe, ".old").ok_or(InstallError::Failed)?;
    if !current_exe.is_file() {
        return Err(InstallError::Failed);
    }
    // A stale `.old` that cannot go (a scanner holds it) stops us before any change.
    remove_if_present(&old)?;
    remove_if_present(&new)?;
    if let Err(e) = write_new(&new, new_bytes) {
        let _ = fs::remove_file(&new);
        return Err(e);
    }
    if rename(current_exe, &old).is_err() {
        let _ = fs::remove_file(&new);
        return Err(InstallError::Failed);
    }
    if rename(&new, current_exe).is_err() {
        // Copying still works when something refuses the rename back.
        let restored = rename(&old, current_exe).is_ok() || fs::copy(&old, current_exe).is_ok();
        // With nothing at the original name, `.new` is kept rather than lost.
        if restored {
            let _ = fs::remove_file(&new);
        }
        return Err(InstallError::Failed);
    }
    Ok(())
}

/// Brings the old exe back after the new one failed to start.
pub fn restore(current_exe: &Path) {
    restore_with(current_exe, |from, to| fs::rename(from, to));
}

fn restore_with(current_exe: &Path, mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>) {
    if let Some(old) = sibling(current_exe, ".old")
        && old.is_file()
        && rename(&old, current_exe).is_err()
    {
        // Copying still works when something refuses the rename back.
        let _ = fs::copy(&old, current_exe);
    }
}

/// Deletes the leftover `.old` of an earlier update, if it can.
pub fn remove_old(current_exe: &Path) {
    if let Some(old) = sibling(current_exe, ".old") {
        let _ = fs::remove_file(old);
    }
}

/// `args` without any `--after-update <pid>`, plus `--after-update <pid>` at the end.
pub fn relaunch_args(args: &[String], pid: u32) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len() + 2);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == AFTER_UPDATE {
            // Only a pid belongs to the flag; a dangling flag takes nothing with it.
            let is_pid = |a: &&String| !a.is_empty() && a.bytes().all(|b| b.is_ascii_digit());
            if iter.clone().next().filter(is_pid).is_some() {
                iter.next();
            }
        } else {
            out.push(arg.clone());
        }
    }
    out.push(AFTER_UPDATE.to_string());
    out.push(pid.to_string());
    out
}

/// Starts `current_exe` detached, without a console window. Whether it started.
pub fn launch(current_exe: &Path, args: &[String]) -> bool {
    Command::new(current_exe)
        .args(args)
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map(|child| {
            // The new copy opens its settings window where this one had it, and
            // Windows would otherwise put that behind the window in front.
            let _ = unsafe { AllowSetForegroundWindow(child.id()) };
        })
        .is_ok()
}

/// Waits up to 10 s for process `pid` to end. A pid that is gone returns at once.
pub fn wait_for_exit(pid: u32) {
    // SAFETY: the handle is used only here and closed before returning.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            return;
        };
        WaitForSingleObject(handle, 10_000);
        let _ = CloseHandle(handle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::mpsc;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("islora-install-{}-{tag}", std::process::id()));
        let dir = dir.join("Çağrı test klasörü");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn exe_in(dir: &Path) -> PathBuf {
        let exe = dir.join("islora (1).exe");
        fs::write(&exe, b"old bytes").unwrap();
        exe
    }

    fn cleanup(dir: &Path) {
        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn swap_puts_new_bytes_and_keeps_old() {
        let dir = temp_dir("ok");
        let exe = exe_in(&dir);
        swap(&exe, b"new bytes").unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new bytes");
        assert_eq!(
            fs::read(sibling(&exe, ".old").unwrap()).unwrap(),
            b"old bytes"
        );
        assert!(!sibling(&exe, ".new").unwrap().exists());
        cleanup(&dir);
    }

    #[test]
    fn swap_replaces_stale_new_and_old() {
        let dir = temp_dir("stale");
        let exe = exe_in(&dir);
        fs::write(sibling(&exe, ".new").unwrap(), b"stale new").unwrap();
        fs::write(sibling(&exe, ".old").unwrap(), b"stale old").unwrap();
        swap(&exe, b"new bytes").unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new bytes");
        assert_eq!(
            fs::read(sibling(&exe, ".old").unwrap()).unwrap(),
            b"old bytes"
        );
        assert!(!sibling(&exe, ".new").unwrap().exists());
        cleanup(&dir);
    }

    #[test]
    fn swap_fails_untouched_when_old_is_held_without_delete_sharing() {
        let dir = temp_dir("locked");
        let exe = exe_in(&dir);
        let old = sibling(&exe, ".old").unwrap();
        fs::write(&old, b"stale old").unwrap();
        let _held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ only: no delete sharing
            .open(&old)
            .unwrap();
        // The premise: deleting it really fails right now.
        assert!(fs::remove_file(&old).is_err());
        assert_eq!(swap(&exe, b"new bytes"), Err(InstallError::Failed));
        assert_eq!(fs::read(&exe).unwrap(), b"old bytes");
        assert!(!sibling(&exe, ".new").unwrap().exists());
        drop(_held);
        cleanup(&dir);
    }

    #[test]
    fn swap_missing_current_changes_nothing() {
        let dir = temp_dir("missing");
        let exe = dir.join("islora (1).exe");
        assert_eq!(swap(&exe, b"new bytes"), Err(InstallError::Failed));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        cleanup(&dir);
    }

    fn icacls(dir: &Path, args: &[&str]) -> bool {
        Command::new("icacls")
            .arg(dir)
            .args(args)
            .creation_flags(0x0800_0000)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    /// Lifts the deny and removes the temp folder, also when the test panics.
    struct DeniedDir(PathBuf);

    impl Drop for DeniedDir {
        fn drop(&mut self) {
            icacls(&self.0, &["/remove:d", "*S-1-1-0"]);
            cleanup(&self.0);
        }
    }

    #[test]
    fn swap_in_a_folder_that_denies_writing_changes_nothing() {
        let guard = DeniedDir(temp_dir("denied"));
        let dir = &guard.0;
        let exe = exe_in(dir);
        assert!(icacls(dir, &["/deny", "*S-1-1-0:(WD,AD)"]));
        assert_eq!(swap(&exe, b"new bytes"), Err(InstallError::NotWritable));
        assert_eq!(fs::read(&exe).unwrap(), b"old bytes");
        assert!(!sibling(&exe, ".new").unwrap().exists());
        assert!(!sibling(&exe, ".old").unwrap().exists());
    }

    /// A rename that fails on the listed calls (counted from 1).
    fn failing_rename(fail: &'static [u32]) -> impl FnMut(&Path, &Path) -> std::io::Result<()> {
        let mut call = 0;
        move |from, to| {
            call += 1;
            if fail.contains(&call) {
                Err(ErrorKind::PermissionDenied.into())
            } else {
                fs::rename(from, to)
            }
        }
    }

    #[test]
    fn failed_second_rename_puts_the_old_exe_back() {
        let dir = temp_dir("rollback");
        let exe = exe_in(&dir);
        let result = swap_with(&exe, b"new bytes", failing_rename(&[2]));
        assert_eq!(result, Err(InstallError::Failed));
        assert_eq!(fs::read(&exe).unwrap(), b"old bytes");
        assert!(!sibling(&exe, ".new").unwrap().exists());
        assert!(!sibling(&exe, ".old").unwrap().exists());
        cleanup(&dir);
    }

    #[test]
    fn failed_rollback_rename_copies_the_old_exe_back() {
        let dir = temp_dir("rollbackcopy");
        let exe = exe_in(&dir);
        let result = swap_with(&exe, b"new bytes", failing_rename(&[2, 3]));
        assert_eq!(result, Err(InstallError::Failed));
        assert_eq!(fs::read(&exe).unwrap(), b"old bytes");
        assert!(!sibling(&exe, ".new").unwrap().exists());
        cleanup(&dir);
    }

    #[test]
    fn new_is_kept_when_the_original_name_cannot_be_filled() {
        let dir = temp_dir("rollbacklost");
        let exe = exe_in(&dir);
        let mut inner = failing_rename(&[2, 3]);
        let mut call = 0;
        let result = swap_with(&exe, b"new bytes", |from, to| {
            call += 1;
            if call == 3 {
                // A folder in the way makes the copy fail too.
                fs::create_dir(to).unwrap();
            }
            inner(from, to)
        });
        assert_eq!(result, Err(InstallError::Failed));
        assert_eq!(
            fs::read(sibling(&exe, ".new").unwrap()).unwrap(),
            b"new bytes"
        );
        assert_eq!(
            fs::read(sibling(&exe, ".old").unwrap()).unwrap(),
            b"old bytes"
        );
        cleanup(&dir);
    }

    #[test]
    fn restore_brings_old_bytes_back() {
        let dir = temp_dir("restore");
        let exe = exe_in(&dir);
        swap(&exe, b"new bytes").unwrap();
        restore(&exe);
        assert_eq!(fs::read(&exe).unwrap(), b"old bytes");
        assert!(!sibling(&exe, ".old").unwrap().exists());
        // Nothing to restore is harmless.
        restore(&exe);
        assert_eq!(fs::read(&exe).unwrap(), b"old bytes");
        cleanup(&dir);
    }

    #[test]
    fn restore_copies_the_old_exe_back_when_the_rename_fails() {
        let dir = temp_dir("restorecopy");
        let exe = exe_in(&dir);
        swap(&exe, b"new bytes").unwrap();
        restore_with(&exe, failing_rename(&[1]));
        assert_eq!(fs::read(&exe).unwrap(), b"old bytes");
        cleanup(&dir);
    }

    #[test]
    fn closing_the_gate_waits_for_the_swap_under_way_and_stops_later_ones() {
        let gate = Gate::new();
        let (started, running) = mpsc::channel();
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                gate.run(|| {
                    started.send(()).unwrap();
                    std::thread::sleep(Duration::from_millis(200));
                    done.store(true, std::sync::atomic::Ordering::SeqCst);
                    Ok(())
                })
            });
            running.recv().unwrap();
            gate.close(Duration::from_secs(5));
            assert!(done.load(std::sync::atomic::Ordering::SeqCst));
        });
        assert_eq!(gate.run(|| panic!("closed")), Err(InstallError::Failed));
    }

    #[test]
    fn closing_the_gate_is_bounded() {
        let gate = Gate::new();
        let (started, running) = mpsc::channel();
        let (release, held) = mpsc::channel::<()>();
        let gate = &gate;
        std::thread::scope(|scope| {
            scope.spawn(move || {
                gate.run(|| {
                    started.send(()).unwrap();
                    let _ = held.recv();
                    Ok(())
                })
            });
            running.recv().unwrap();
            let start = Instant::now();
            gate.close(Duration::from_millis(100));
            assert!(start.elapsed() < Duration::from_secs(3));
            release.send(()).unwrap();
        });
    }

    #[test]
    fn remove_old_deletes_it_and_tolerates_absence() {
        let dir = temp_dir("removeold");
        let exe = exe_in(&dir);
        remove_old(&exe);
        fs::write(sibling(&exe, ".old").unwrap(), b"x").unwrap();
        remove_old(&exe);
        assert!(!sibling(&exe, ".old").unwrap().exists());
        assert!(exe.exists());
        cleanup(&dir);
    }

    #[test]
    fn relaunch_args_replaces_after_update() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            relaunch_args(&a(&["--after-update", "1", "--x"]), 7),
            a(&["--x", "--after-update", "7"])
        );
        assert_eq!(relaunch_args(&[], 7), a(&["--after-update", "7"]));
        assert_eq!(
            relaunch_args(&a(&["--after-update", "--x"]), 7),
            a(&["--x", "--after-update", "7"])
        );
        assert_eq!(
            relaunch_args(&a(&["--after-update", "--after-update", "3", "--x"]), 7),
            a(&["--x", "--after-update", "7"])
        );
        assert_eq!(
            relaunch_args(&a(&["--after-update", "", "--x"]), 7),
            a(&["", "--x", "--after-update", "7"])
        );
        assert_eq!(
            relaunch_args(&a(&["--x", "--after-update"]), 7),
            a(&["--x", "--after-update", "7"])
        );
    }

    #[test]
    fn launch_passes_the_args_and_reports_failure() {
        let dir = temp_dir("launch");
        let copy = dir.join("islora (1).exe");
        fs::copy(r"C:\Windows\System32\cmd.exe", &copy).unwrap();
        let marker = dir.join("işaret dosyası ğ.txt");
        let args = ["/d", "/c", "copy", "nul", marker.to_str().unwrap()].map(String::from);
        assert!(launch(&copy, &args));
        assert!(!launch(&dir.join("missing.exe"), &[]));
        let start = Instant::now();
        while !marker.exists() && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let created = marker.exists();
        // The child may still hold its exe for a moment.
        while fs::remove_dir_all(dir.parent().unwrap()).is_err()
            && start.elapsed() < Duration::from_secs(15)
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(created, "the child did not get the args");
    }

    #[test]
    fn wait_for_exit_waits_for_a_child_and_ignores_missing_pids() {
        let mut child = Command::new(r"C:\Windows\System32\ping.exe")
            .args(["-n", "2", "127.0.0.1"])
            .creation_flags(0x0800_0000)
            .spawn()
            .unwrap();
        let start = Instant::now();
        wait_for_exit(child.id());
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(child.try_wait().unwrap().is_some());

        let start = Instant::now();
        wait_for_exit(0xFFFF_FFF0);
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}
