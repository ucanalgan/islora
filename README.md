<h1 align="center">Islora</h1>

<p align="center">
  <b>A live island for Windows 11.</b><br>
  Music, timers, files and system changes in a small pill at the top of your screen.<br>
  It hides when there is nothing to show.
</p>

<p align="center">
  <img src="assets/screenshots/island.png" width="620" alt="The island with the song that is playing, and a bubble beside it that says the camera is in use">
</p>

<p align="center">
  <a href="https://github.com/ucanalgan/islora/releases/latest"><b>Download for Windows 11</b></a>
  &nbsp;·&nbsp; <a href="docs/GUIDE.md">Guide</a>
  &nbsp;·&nbsp; <a href="https://github.com/ucanalgan/islora/issues">Report a problem</a>
</p>

One small exe, free and open source. No installer, no account, no telemetry. In English and Turkish.

## What it does

<table>
  <tr>
    <td width="50%"><img src="assets/screenshots/music.png" alt="Expanded music controls with cover, progress and playback buttons"></td>
    <td width="50%"><img src="assets/screenshots/drop.png" alt="Two files dragged to the island, over the places Shelf, Send to phone and Convert"></td>
  </tr>
  <tr>
    <td><b>Music and video.</b> Control any player that reports to Windows, such as Spotify or YouTube in a browser. The colours can follow the album cover.</td>
    <td><b>Files.</b> Drag files to the top of the screen to keep them at hand, send them to a phone, or convert pictures.</td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/phone.png" alt="A QR code that a phone scans to download two files"></td>
    <td><img src="assets/screenshots/timer.png" alt="A running timer with Stop and Pause"></td>
  </tr>
  <tr>
    <td><b>Send to phone.</b> Scan a code with the phone's camera. No app, no account, and the files stay on your network.</td>
    <td><b>Timers and calendar.</b> Countdowns, Windows Focus sessions, and your next event from a private calendar link.</td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/quick_controls.png" alt="Quick Controls with Wi-Fi, Bluetooth, volume, brightness, timer and calendar"></td>
    <td><img src="assets/screenshots/liquid.png" alt="The island in liquid glass, clearing towards the bottom"></td>
  </tr>
  <tr>
    <td><b>Quick Controls.</b> Wi-Fi, Bluetooth, volume, brightness, timer and calendar in one place.</td>
    <td><b>Your look.</b> Black, glass or liquid glass, floating or attached to the screen edge, with four sound wave shapes.</td>
  </tr>
</table>

It also tells you about volume and brightness, battery and charger, Bluetooth devices, network changes, screenshots, copied items, and when the camera or microphone is in use. Windows notifications appear on the island too, once you allow it in Windows.

## Get started

1. Download `islora.exe` from the [latest release](https://github.com/ucanalgan/islora/releases/latest) and put it in any folder.
2. Run it. The exe has no Windows code signature, so SmartScreen may warn you the first time: choose **More info**, then **Run anyway**. You can [check the download](docs/GUIDE.md#check-the-download) first.
3. The settings open by themselves. Pick a look, then play some music.

| To | Do this |
|---|---|
| Open the island | Press `Win+Alt+Space`, or rest the pointer on the middle of the top screen edge |
| Expand or collapse it | Click it |
| Keep, send or convert files | Drag them to the middle of the top screen edge |
| Open Quick Controls | Expand the island and choose the icon at the upper right |
| Change settings | Use the tray icon, or run Islora again |

Islora hides during full screen apps, and stays out of screenshots, recordings and screen sharing.

## Updates

Islora looks for a new version once a day and tells you on the island. Nothing is installed until you press **Update** under **Settings > Updates & Backup**, and only a release with a valid signature is accepted. Coming from 1.0.x, download the new version by hand once.

## Privacy

Islora has no account and no telemetry. On its own it contacts only two places: GitHub, once a day for new versions, which you can turn off, and the calendar address you set. It does not read what you copy or type. It reads Windows notifications only if you allow it, to show them, and does not save or send them. Files you send to a phone go directly to it, over plain HTTP, so use a network you trust.

The [guide](docs/GUIDE.md#privacy-in-detail) has the details.

## Good to know

- Islora needs 64-bit Windows 11.
- The moving sound wave is decorative and has a cost: about half a CPU core at 144 Hz while music plays. You can turn it off under **Settings > Music Player**.
- Several monitors and unusual display setups have had less testing. If something looks wrong, please [open an issue](https://github.com/ucanalgan/islora/issues) with your Windows version and what you were doing.

More in [known limits](docs/GUIDE.md#known-limits).

## Build it yourself

You need the Rust toolchain pinned in `rust-toolchain.toml` and the Windows SDK.

```powershell
cargo test --workspace --locked
cargo build --release --locked
```

The binary is `target\release\islora.exe`. `crates/island-core` holds the logic without any Windows dependency, and `crates/island-app` the windows, drawing and event sources; see [architecture](docs/ARCHITECTURE.md). Pull requests go to the `dev` branch.

## License

[MIT](LICENSE)
