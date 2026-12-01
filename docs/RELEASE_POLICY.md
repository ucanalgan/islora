# Islora Release & Update Policy

## Versioning

- Islora follows Semantic Versioning (`MAJOR.MINOR.PATCH[-prerelease]`).
- Published GitHub releases and tags are immutable: a published version is never
  renamed, re-tagged, or overwritten in place.

## Distribution & Integrity

- Primary distribution for v1.0 is a standalone, statically CRT-linked 64-bit
  Windows 11 executable (`islora.exe`) published on GitHub Releases alongside a
  `SHA256SUMS.txt` manifest.
- Release builds are produced with `--locked` using the pinned toolchain in
  `rust-toolchain.toml` and `--remap-path-prefix` so build-machine paths are
  not embedded in the binary.
- Before any release binary is uploaded, `scripts/release.ps1` verifies that no
  personal strings (`USERPROFILE`, `USERNAME`) appear in UTF-8 or UTF-16LE
  encodings inside the executable and generates `SHA256SUMS.txt`.
- Users can verify a download in PowerShell:
  ```powershell
  Get-FileHash -Algorithm SHA256 .\islora.exe
  ```
  and compare the output against `SHA256SUMS.txt`.

## Update Strategy (No Silent Auto-Update)

- Islora **never** performs silent background update checks, silent downloads,
  or silent self-replacement.
- Because Islora is designed with zero telemetry and makes no unsolicited
  network requests (the only periodic network call is the user-configured
  calendar feed), updates remain strictly user-initiated:
  - Users download new releases manually from GitHub Releases and replace
    `islora.exe`.
  - Any future in-app "Check for updates" button must remain explicitly
    opt-in (triggered only on click) and must open the release page rather than
    silently executing downloaded binaries.

## Installer Strategy

- **v1.0:** Portable standalone `islora.exe` (no administrator elevation
  required; user-scoped `%APPDATA%\Islora\config.toml` and optional HKCU Run
  startup entry).
- **Post-v1.0 roadmap:** Optional per-user installer (Inno Setup / MSIX) once
  code-signing is available, while keeping the portable binary supported.
- Unsigned binaries may trigger Windows SmartScreen on first run; this is
  documented honestly in `README.md`.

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
