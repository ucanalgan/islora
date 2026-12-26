# Islora Release & Update Policy

## Versioning

- Islora follows Semantic Versioning (`MAJOR.MINOR.PATCH[-prerelease]`).
- Published GitHub releases and tags are immutable: a published version is never
  renamed, re-tagged, or overwritten in place.

## Distribution & Integrity

- Every release has a standalone, statically CRT-linked 64-bit Windows 11
  executable (`islora.exe`) published on GitHub Releases alongside a
  `SHA256SUMS.txt` manifest. From v1.5.0 it also has `islora-setup.exe`, a
  per-user installer around that same exe. From v1.1.0 a release also carries `update.txt`
  (version, exe size, exe SHA-256) and `update.sig` (its ECDSA P-256 / SHA-256
  signature), which the in-app updater reads.
- Release builds are produced with `--locked` using the pinned toolchain in
  `rust-toolchain.toml` and `--remap-path-prefix` so build-machine paths are
  not embedded in the binary.
- Before any release binary is uploaded, `scripts/release.ps1` verifies that no
  personal strings (`USERPROFILE`, `USERNAME`) appear in UTF-8 or UTF-16LE
  encodings inside the executable and the installer, and generates
  `SHA256SUMS.txt` and `update.txt` in `target\release-stage`. Compression would
  hide such a string in the installer, so an uncompressed twin is scanned too.
- Users can verify a download in PowerShell:
  ```powershell
  Get-FileHash -Algorithm SHA256 .\islora-setup.exe, .\islora.exe
  ```
  and compare the output against `SHA256SUMS.txt`.

## Update Strategy (Checked Daily, Installed Only on Click)

- Islora looks for a newer release at most once a day while it runs. The check
  is on by default, can be turned off under **Ayarlar > Genel**, and sends
  nothing about the user; the only identifying header is
  `User-Agent: Islora/<version>`.
- Islora **never** downloads the new exe or replaces itself on its own. That
  happens only when the user presses **Güncelle**.
- No file is installed or run unless the signature of `update.txt` verifies
  against the public key built into the app, its version is newer than the
  running one, and the downloaded exe matches its size and SHA-256. Requests are
  HTTPS only.
- The running exe is renamed to `.old` before the new one takes its name. If the
  swap or the start of the new exe fails, the old one is put back.
- Second copies (`--second-copy`) and debug builds do not use the real release
  address.
- Users of 1.0.x have no updater and download v1.1.0 by hand once.

## Publishing a Release

The updater reads `releases/latest/download/`, so a release must never be
"latest" without its signature: it stays a draft until it is signed.

1. With the version set in `Cargo.toml`, run `.\scripts\release.ps1`. It needs
   Inno Setup 6.7 or later.
2. Create a **draft** release `v<version>` with `islora.exe`,
   `islora-setup.exe` and `SHA256SUMS.txt` from `target\release-stage`.
3. The key owner runs `.\scripts\sign-update.ps1 <version>` and types the key
   password when `openssl` asks. The script checks that the release is a draft,
   that `update.txt` and `SHA256SUMS.txt` describe the staged files and that the
   three uploaded files are those same files, signs, verifies the signature against the key in the
   source, uploads `update.txt` and `update.sig`, and publishes the draft as
   latest.

Do not rebuild between steps 1 and 3: the script refuses files that differ from
the uploaded ones.

## Signing Key

- Created once with `.\scripts\new-signing-key.ps1`: ECDSA P-256, encrypted
  with AES-256, by default at `%USERPROFILE%\.islora\update-key.pem`. `openssl`
  asks for the password itself, and an existing key is never overwritten.
- The public half is `RELEASE_PUBLIC_KEY` in
  `crates/island-app/src/platform/update_verify.rs`.
- The private key file is **never** committed to the repository. Keep a backup
  of it, and remember the password.
- If the key or its password is lost, installed copies can no longer be updated
  from inside the app: a release signed with a new key fails their check. A new
  key has to be built into a new release, which every user downloads by hand
  once. There is no key rotation mechanism.
- If someone gets both the key and its password, and also control of the GitHub
  releases, they can offer a false update.

## Installer Strategy

- `installer/islora.iss` (Inno Setup) builds a per-user installer that needs no
  administrator elevation. The standalone `islora.exe` stays supported.
- The installer never downloads anything. Installed copies update from inside
  the app like standalone ones; at its next start the app corrects the version
  that Windows lists under Installed apps. An older setup refuses to replace a
  newer installed version.
- `AppId` in `installer/islora.iss` never changes.
- A running Islora is asked to close as its own Quit does, and is never ended by
  force.
- Uninstalling keeps `%APPDATA%\Islora` and `%LOCALAPPDATA%\Islora` unless the
  user chooses to delete them, and leaves the startup entry of another copy.
- CI installs, upgrades, migrates and uninstalls the built setup on a throwaway
  machine with `scripts/test-installer.ps1`, which refuses to run elsewhere.
- Neither file has a paid Windows code signature, and the installer does not
  change that: both may trigger Windows SmartScreen, as `README.md` says.
  `update.sig` covers `islora.exe` only; the installer is covered by
  `SHA256SUMS.txt`.

## Real-Device Release Gate Checklist

Nothing is called release-ready while a critical item below remains open or
unverified on real Windows 11 hardware:

- [ ] **Phase B config migration acceptance gate:** currently `BLOCKED` pending
      real-UI verification of remaining scenarios in
      `docs/CONFIG_MIGRATION_ACCEPTANCE.md`.
- [ ] **Multi-monitor & hot-plug:** moving island between monitors, monitor
      disconnect/reconnect fallback to primary display.
- [ ] **DPI scaling:** 100%, 125%, 150%, and 175% display scales across both
      the Island pill/Quick Controls and Settings window.
- [ ] **Fullscreen apps & games:** borderless and exclusive fullscreen hide/show
      without stealing focus or expiring held completions.
- [ ] **Sleep / wake & lock / unlock:** calendar refresh, media session
      recovery, notification privacy redaction while locked.
- [ ] **Explorer restart:** `TaskbarCreated` tray icon and fullscreen appbar
      re-registration.
- [ ] **Accessibility:** Narrator / NVDA navigation and invocation on Settings
      and Quick Controls, Windows High Contrast, and 150% `TextScaleFactor`.
- [ ] **Performance budgets:** real-hardware `scripts/measure.ps1` idle and
      wave CPU/memory/DWM measurements under explicit user approval.
