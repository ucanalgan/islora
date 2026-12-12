# One-Click Update Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Islora checks GitHub for a signed newer release and installs it with one click (version 1.1.0).

**Architecture:** Pure rules (versions, manifest, signature format, check schedule) live in `island-core`. `island-app` verifies with Windows CNG, downloads with WinRT `HttpClient` on a worker thread, swaps its own exe, and relaunches. The release is signed locally by Umut with one script.

**Tech Stack:** Rust 2024, `windows` 0.62 (`Web_Http`, `Win32_Security_Cryptography`, both already enabled), PowerShell 5.1, `openssl` from Git for Windows. No new crate.

**Spec:** `docs/superpowers/specs/2026-12-11-one-click-update-design.md`

## Global Constraints

- Work in a new worktree on branch `feat/one-click-update` from `origin/main`; commit the spec and this plan first. No AI attribution lines in commits or PRs.
- No new dependency. `island-app` depends on `island-core`, never the reverse.
- Nothing is run or installed unless its manifest signature, size and SHA-256 all verify.
- Install happens only on the user's click.
- Automatic check: default **on**, at most once per 24 h, notice once per version.
- With the setting off and no click, no request is made.
- Release URLs: `https://github.com/ucanalgan/islora/releases/latest/download/update.txt` and `.../update.sig`. Release builds accept HTTPS only.
- Limits: manifest and signature 4 KB, exe 50 MB. User-Agent `Islora/<version>`; nothing else about the user is sent.
- `--second-copy` copies and debug builds never check automatically and never install. Only exception: a **debug** build given both `ISLORA_UPDATE_URL` and `ISLORA_UPDATE_KEY` (test override; compiled out of release).
- All UI text in Turkish and English through `tf(lang, en, tr)`.
- Gate for every task: `cargo test --workspace --locked`, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`.
- Test copies follow the `islora-safe-testing` skill.

## Review Focus

1. Offline, GitHub down, or a captive-portal HTML page returned with 200: status "could not check", no notice, no crash (Task 3).
2. A truncated or altered download: nothing is swapped, `.new` is removed (Task 4).
3. Leftover `.new`/`.old` from an earlier crash, or `.old` locked by a scanner: install still works or fails with the current exe untouched (Task 4).
4. Clock moved back, or garbage in `update_last_check`: the check still happens (Task 1).
5. Exe path with spaces and Turkish letters: swap and relaunch work (Task 4).

---

### Task 1: Update rules in island-core

**Files:** Create `crates/island-core/src/update.rs`; modify `crates/island-core/src/lib.rs` (`pub mod update;`).

**Produces:**
```rust
pub struct Version { pub major: u32, pub minor: u32, pub patch: u32 }   // derives Ord, Display "1.2.3"
impl Version { pub fn parse(text: &str) -> Option<Version> }            // digits only, exactly three parts
pub struct Manifest { pub version: Version, pub size: u64, pub sha256: [u8; 32] }
pub fn parse_manifest(text: &str) -> Option<Manifest>
pub const MAX_EXE_BYTES: u64 = 50 * 1024 * 1024;
pub fn der_to_raw_signature(der: &[u8]) -> Option<[u8; 64]>             // openssl ECDSA P-256 DER -> r || s
pub fn parse_public_key(hex: &str) -> Option<[u8; 64]>                  // 128 hex chars, X || Y
pub fn check_due(now_unix: u64, last_unix: Option<u64>) -> bool
pub enum UpdateStatus { Idle, Checking, UpToDate, Available(Version), Downloading(Version), Failed, NotWritable(Version) }
```
Manifest format, exactly these three keys, one per line, LF or CRLF:
```
version=1.1.0
size=4599296
sha256=<64 hex>
```

- [ ] Write failing tests:
```rust
assert!(Version::parse("1.10.0") > Version::parse("1.9.9"));
for bad in ["1.1", "v1.1.0", "1.1.0-beta", "", "1.1.0.1"] { assert_eq!(Version::parse(bad), None); }
assert!(parse_manifest("<!DOCTYPE html>").is_none());
// missing key, duplicate key, unknown key, size=0, size > MAX_EXE_BYTES, 63-char sha256: all None
assert!(check_due(100, None));
assert!(!check_due(86_399 + 100, Some(100)));
assert!(check_due(86_400 + 100, Some(100)));
assert!(check_due(50, Some(100)));            // clock moved back
// der_to_raw_signature: a fixed openssl signature with a leading 0x00 on r and a short s;
// truncated input and trailing bytes give None
```
- [ ] Run `cargo test -p island-core update`; expect compile failure.
- [ ] Implement; run again, expect PASS.
- [ ] Commit `Add update version, manifest and signature rules`.

### Task 2: Signature verification and release scripts

**Files:** Create `crates/island-app/src/platform/update_verify.rs`, `scripts/new-signing-key.ps1`, `scripts/sign-update.ps1`; modify `platform/mod.rs`, `scripts/release.ps1`.

**Produces:**
```rust
pub fn sha256(bytes: &[u8]) -> Option<[u8; 32]>
pub fn verify(public_key: &[u8; 64], message: &[u8], der_signature: &[u8]) -> bool
pub const RELEASE_PUBLIC_KEY: &str   // 128 hex; all zeros until Umut's key exists (verifies nothing)
```
`verify`: BCrypt `ECDSA_P256`, public blob magic `BCRYPT_ECDSA_PUBLIC_P256_MAGIC`, key length 32, SHA-256 of `message`.

- [ ] Make a throwaway test key with `openssl` and commit only fixtures (public key hex, message, DER signature) as test constants. The private test key is not committed.
- [ ] Failing tests: valid fixture is `true`; one changed message byte, one changed signature byte, another key, empty signature, all-zero key are each `false`; `sha256(b"abc")` equals the known `ba7816bf…15ad`.
- [ ] Implement, tests PASS.
- [ ] `new-signing-key.ps1 [-Path $env:USERPROFILE\.islora\update-key.pem]`: refuses to overwrite; `openssl` EC P-256 key encrypted with AES-256 (openssl itself prompts for the password; the script never reads it); refuses a path inside the repository; prints the 128-hex public key and a reminder to back the file up.
- [ ] `release.ps1`: also write `update.txt` (version from `Cargo.toml`, size, SHA-256) next to `SHA256SUMS.txt`.
- [ ] `sign-update.ps1 <version> [-Stage target\release-stage]`: check `update.txt` version equals the argument and hash/size match the staged exe; sign the **local** `update.txt` (openssl prompts); verify the signature against `RELEASE_PUBLIC_KEY` read from the source file and stop if it does not match; then `gh release upload v<version> update.txt update.sig`, `gh release edit v<version> --draft=false --latest`. The release must already exist as a draft with `islora.exe` and `SHA256SUMS.txt`. Do not merge `2>&1` into native commands (PowerShell 5.1 turns stderr into a terminating error).
- [ ] Verify the scripts end to end with a temporary key and `-WhatIf`-style switch `-NoUpload`: sign, then `verify` accepts the output.
- [ ] Commit `Verify release signatures and add the signing scripts`.
- [ ] **Umut step:** he runs `new-signing-key.ps1` in his own terminal, backs up the file, and gives the printed public key; put it in `RELEASE_PUBLIC_KEY` and commit.

### Task 3: Download and check

**Files:** Create `crates/island-app/src/platform/http_get.rs`, `crates/island-app/src/sources/update.rs`; modify `sources/calendar.rs` (use `http_get`), `mod.rs` files.

**Consumes:** Task 1 and 2.
**Produces:**
```rust
// http_get.rs: moved from calendar.rs (wait_with_progress + bounded read), behaviour unchanged
pub fn get_bytes(url: &str, user_agent: Option<&str>, timeout: Duration, max_bytes: usize) -> windows::core::Result<Vec<u8>>
// sources/update.rs
pub const MSG_UPDATE: u32 = WM_APP + 31;
pub struct Source { pub base_url: String, pub public_key: [u8; 64] }
pub fn source() -> Option<Source>                         // None where checking/installing is not allowed (Global Constraints)
pub enum CheckResult { UpToDate, Available(Manifest), Failed }
pub fn check(source: &Source, current: Version) -> CheckResult   // verify signature first, parse second
pub fn download(source: &Source, manifest: &Manifest) -> Option<Vec<u8>>   // None unless size and sha256 match
```
`base_url` is `https://github.com/ucanalgan/islora/releases/latest/download/`. The exe is `<base_url>islora.exe`. The calendar URL rules stay in `calendar.rs`; `get_bytes` itself refuses non-HTTPS except under the debug override.

- [ ] Failing tests with the local test-server pattern already in `calendar.rs` tests: good manifest+signature, newer → `Available`; same or older version → `UpToDate`; HTML 200 → `Failed`; bad signature → `Failed`; 404 → `Failed`; oversize manifest → `Failed`; `download` with a short body or wrong hash → `None`.
- [ ] Implement; calendar tests still PASS.
- [ ] Commit `Check for a signed newer release`.

### Task 4: Swap the exe and relaunch

**Files:** Create `crates/island-app/src/platform/update_install.rs`.

**Produces:**
```rust
pub enum InstallError { NotWritable, Failed }
pub fn swap(current_exe: &Path, new_bytes: &[u8]) -> Result<(), InstallError>
pub fn restore(current_exe: &Path)                 // put .old back after a failed launch
pub fn remove_old(current_exe: &Path)              // best effort, called at startup
pub fn relaunch_args(args: &[String], pid: u32) -> Vec<String>   // keeps args, replaces any "--after-update <pid>"
pub fn launch(current_exe: &Path, args: &[String]) -> bool
pub fn wait_for_exit(pid: u32)                     // at most 10 s
```
Names are `<file name>.new` and `<file name>.old` beside the running exe. `swap`: delete stale `.new`/`.old`, write and flush `.new`, rename current to `.old`, rename `.new` to current; if the last rename fails, rename `.old` back. If a stale `.old` cannot be deleted, return `Failed` before touching anything.

- [ ] Failing tests in a temp folder named `Çağrı test klasörü`, exe named `islora (1).exe`: success leaves new bytes at the name and old bytes in `.old`; stale `.new` and `.old` are replaced; an `.old` held open without delete sharing gives `Failed` with the current file unchanged; a read-only parent or a missing current file gives an error with nothing changed; `restore` brings the old bytes back; `relaunch_args(["--after-update","1","--x"], 7) == ["--x","--after-update","7"]`.
- [ ] Implement, PASS.
- [ ] Commit `Replace the running exe with a verified download`.

### Task 5: Settings and the General page

**Files:** Modify `crates/island-core/src/settings.rs` (add `update_check` to `Feature::General` keys and the typed settings), `settings_search.rs` (entry for it), `crates/island-app/src/settings_view.rs`.

**Produces:** config keys `update_check` (`on`/`off`, missing = on), `update_last_check` (unix seconds), `update_notified` (version). `Action::{CheckForUpdate, InstallUpdate, UpdateCheck, UpdateNotes}`. `SettingsState { update_check: bool, update: UpdateStatus }`.

General page, below the backup row: switch "Yeni sürümleri haber ver" / "Tell me about new versions"; one button, "Güncellemeleri denetle" / "Check for updates", which reads "Güncelle" / "Update" (`InstallUpdate`) when `Available`; "Sürüm notları" / "Release notes" beside it only when a version is known; a status caption: "Güncelsin" / "Up to date", "{v} hazır" / "{v} is available", "İndiriliyor…" / "Downloading…", "Denetlenemedi" / "Could not check", "Klasöre yazılamıyor" / "The folder is not writable". Nothing may overlap the configuration status lines at `MIN_WINDOW_HEIGHT`.

- [ ] Failing tests: default of `update_check` is true; reset of General restores it and leaves `update_last_check`; for each `UpdateStatus` the view has the expected button action and caption; all controls of the General page fit within `MIN_WINDOW_HEIGHT` with the longest status lines.
- [ ] Implement, PASS; look at the page in a trial copy.
- [ ] Commit `Add update controls to the General page`.

### Task 6: Wire it into the app

**Files:** Modify `crates/island-app/src/app.rs`, `crates/island-core/src/activity.rs` (field `pub opens_update: bool`), `config_notice.rs` or a new notice helper next to it.

**Consumes:** Tasks 3-5.

- Startup, **before** the `Local\Islora` mutex: with `--after-update <pid>`, `wait_for_exit(pid)`. After the app is up: `remove_old`.
- Automatic check: 30 s after start and then hourly, run when `update_check` is on, `source()` is some and `check_due`; store `update_last_check` for every finished automatic check.
- Check and download run on a worker thread that posts `MSG_UPDATE`; one at a time.
- A new version found automatically and not equal to `update_notified`: island notice "Yeni sürüm hazır" / "A new version is ready", detail = version, `opens_update: true`, 6 s; store `update_notified`. A click on it opens Settings on General. Respect Do not disturb and fullscreen as other notices do.
- `InstallUpdate`: download → `swap` → `launch(relaunch_args(..))` → quit through the same path as `Action::Quit`. Launch failure → `restore`, status `Failed`. `NotWritable` → status and open the release page.
- `UpdateNotes` opens `https://github.com/ucanalgan/islora/releases/tag/v<version>` the way `tray::open_release_notes` does (`ShellExecuteW`); give that function a version-taking sibling in `platform/tray.rs`.

- [ ] Failing tests for the pure decisions (extract as functions): whether to check automatically (setting, second copy, debug, due) and whether to notify (`update_notified`).
- [ ] Implement, gate clean.
- [ ] End to end: serve a signed fake release (test key) from `127.0.0.1`; run a debug copy from a temp folder with the override variables, temp `APPDATA`/`LOCALAPPDATA` and the trial flags; click through check → update; confirm the new exe is running, `.old` is gone, and a tampered exe is refused.
- [ ] Commit `Check for updates daily and install on click`.

### Task 7: Documents and review

**Files:** `README.md` (network section: the daily check, how to turn it off, how to update), `docs/RELEASE_POLICY.md` (replace the no-self-replacement rule; document draft → sign → publish and the key), `docs/releases/v1.1.0.md`.

- [ ] Update the documents; state that users of 1.0.x download 1.1.0 by hand once.
- [ ] Independent security review of the whole branch (signature before parse, no override in release, downgrade, redirect, path handling, failure leaves a working exe); fix findings.
- [ ] Gate clean, open the PR. Merge and the v1.1.0 release need Umut's go-ahead; the release is created as a draft and Umut runs `scripts\sign-update.ps1 1.1.0`.
