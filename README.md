# Islora

A live island for Windows 11. Islora shows what your PC is doing in a small black or glass pill at the top of the screen, and hides when there is nothing to show.

<table>
  <tr>
    <td><img src="assets/screenshots/island.png" alt="Music in the pill with the camera indicator in a bubble beside it"></td>
    <td><img src="assets/screenshots/notch.png" alt="The notch style, attached to the top edge of the screen"></td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/music.png" alt="Expanded music controls"></td>
    <td><img src="assets/screenshots/timer.png" alt="Expanded running timer"></td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/drop.png" alt="Files dragged to the island, over the three places they can go"></td>
    <td><img src="assets/screenshots/phone.png" alt="A QR code for a phone to download a file, with the music that plays meanwhile in a bubble beside it"></td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/glass.png" alt="The glass material, showing the colours behind it"></td>
    <td><img src="assets/screenshots/quick_controls.png" alt="Quick Controls panel with Wi-Fi, Bluetooth, volume, brightness, timer, calendar, and privacy controls"></td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/settings.png" alt="The 7-section Settings window with local search, live preview, theme switcher, and appearance controls"></td>
    <td><img src="assets/screenshots/settings_music.png" alt="Music Player settings with view modes, decorative sound wave styles, and automatic earbud pause"></td>
  </tr>
</table>

> [!NOTE]
> The interface is in English and Turkish: it follows the Windows display language (Turkish, otherwise English) and can be changed under Settings > General. Islora targets 64-bit Windows 11.

## Download

Get `islora.exe` and `SHA256SUMS.txt` from the [latest release](https://github.com/ucanalgan/islora/releases/latest), put `islora.exe` in any folder and run it. There is no installer, and **nothing is installed without your click** (see [Updates](#updates)).

Verify the download in PowerShell before running:

```powershell
Get-FileHash -Algorithm SHA256 .\islora.exe
```

The exe has no Windows code signature, so SmartScreen may warn you the first time. Choose **More info**, then **Run anyway**.

## Updates

From 1.1.0 on, Islora can update itself with one click. If you use 1.0.x, download 1.1.0 by hand once.

While it runs, Islora asks GitHub once a day whether there is a newer version, and says so on the island once a day until you update; the menu of the tray icon offers it too. Click either to open **Ayarlar > Genel**. There, press **Güncelle**: Islora downloads the new exe, puts it where the old one was and restarts. **Güncellemeleri denetle** on the same page looks right away.

Nothing is installed without that click. A release is accepted only if its description carries a valid signature from the Islora release key and its version is newer than yours, and the downloaded exe only if its size and SHA-256 match that description. If Islora cannot write to its folder, it says so and opens the release page instead.

To stop the daily check, turn off **Yeni sürümleri haber ver** on the Genel page. Islora then asks GitHub only when you press **Güncellemeleri denetle** (see [release policy](docs/RELEASE_POLICY.md)).

## What it shows

- **Music and video:** cover, title, artist, progress and playback buttons for any player that reports to Windows, such as Spotify, or YouTube and YouTube Music in a browser. You can seek, shuffle and repeat when the player allows it. Where a player has no previous or next, as for a single video, the buttons beside play jump 10 seconds back and 30 forward. Songs are told from videos by what comes with them, such as an album, a square cover, the controls on offer and the title, not by which app or site plays them, so a new song is announced and the next video is not.
- **Timers:** Islora's own countdown, Windows Focus sessions in both directions, and running timers from the Clock app. Clock timers are read-only, as Windows offers no public way to create them.
- **Calendar:** events from a private iCal address, as a bubble 30 minutes before they start, in the pill 5 minutes before, and as an alert when they begin.
- **Files:** drag files to the top of the screen and three places open. **Raf** keeps them at hand to drag somewhere else later. **Telefona gönder** shows a code that a phone camera scans to download them over your network, with no app or account on the phone. When the phone is on another network, **Doğrudan bağlan** has the computer open a small Wi-Fi network of its own: the phone joins it with one code and downloads with a second, or, with Windows' Mobile Hotspot on, serves the files there. If no phone has opened the page after 45 seconds, the code suggests it, as some networks keep their devices apart. With Wi-Fi off and nothing else connected, the send waits and makes its code once Wi-Fi is back. **Dönüştür** saves pictures as JPG or PNG, or makes them smaller, next to the original.
- **System changes:** volume, brightness, Caps Lock, Num Lock, charger, low battery, Energy Saver, Bluetooth, supported wireless earbuds (per-bud battery levels and automatic pause when an earbud is removed), sound output, microphone, camera, internet, Wi-Fi, VPN, airplane mode, USB drives, displays, screenshots and screen clips, copied items, new songs, keyboard language, and CPU/RAM load alerts.
- **Windows notifications:** opt in under **Ayarlar > Sistem ve Bildirimler** and allow Windows access. Islora follows notifications from any app that posts them to Windows Notification Center, without an app list. It shows the sender's app icon and available message text; notifications without readable text still show their app name. Click to open the source app, or right click to mute that app in Islora. For WhatsApp Web in Chrome, a click selects an existing WhatsApp tab when available. Notifications respect Windows Do Not Disturb, manual Privacy Mode in Quick Controls, and per-app privacy (`private_apps`); while the session is locked the island stays hidden and they wait until it is unlocked. With the standalone exe, Islora checks for new notifications about every five seconds; it does not save their text to disk. Windows' own notification remains in Notification Center. Clicking Islora's preview opens the app, not the exact message.
- **Settings & backup:** a 7-section resizable Settings window with a collapsible sidebar, `System`/`Dark`/`Light` theme, local Turkish-aware search (`Ayar ara...`), live hover preview, override indicators, two-step confirmed resets, an Adaptive Health Dashboard, and SHA-256 verified portable JSON export/import (Smart Merge, excluding secrets and device-specific keys).
- **Accessibility:** server-side Windows UI Automation providers and live screen-reader announcements for Settings and Quick Controls, Windows High Contrast palette override, Windows Text Scale Factor support, and full keyboard navigation.

Two things can run at once: the main one sits in the pill and the second in a bubble beside it. A focus session, timer or file send keeps to the bubble by default while music plays, so the music stays where it was, and volume or brightness never covers an open code or panel.

The island hides during fullscreen apps and leaves itself out of screenshots, screen recordings and screen sharing.

Under **Ayarlar > Düzen**, choose which connected display shows the island. If that display is disconnected, Islora uses the primary display until it returns.

## Using it

| To | Do this |
|---|---|
| Open the island | Press `Win+Alt+Space`, or move the pointer to the middle of the top screen edge. If that shortcut is taken, `Ctrl+Shift+Alt+Space` is used instead. |
| Expand or collapse it | Click the pill. Moving the pointer away also collapses it. |
| Switch to the second thing | Click the bubble. |
| Keep, send or convert files | Drag them to the middle of the top screen edge, or onto the island, and drop them on one of the three places. Files on the shelf wait in a bubble beside the island: click it to drag them out again. |
| Open Quick Controls | Expand an activity and select the controls icon at the upper right. The panel offers Wi-Fi, Bluetooth, volume, brightness, timer and calendar controls. |
| Start a timer or see your next events | Open Quick Controls and choose Timer or Calendar. The home view remains available by pressing the shortcut twice. |
| Navigate Quick Controls | Use Tab or arrow keys to move focus, Enter or Space to select, and Escape to close. Right-click a control for its native menu. |
| Choose how focus, timers or a send share the island with music | On the settings window's Düzen page: **Baloncukta**, **Yan yana** or **Öne çıkar**. The picture shows a send as an example and changes with each choice. |
| Change settings | Open Islora again from the Start menu or its exe, or use the gear in the home view or the tray menu. The window works with the keyboard too: Tab and the arrows move, Enter or Space press, Esc closes. |

## Settings

The settings window opens by itself on first run, and changes apply at once. Everything in it is stored in `%APPDATA%\Islora\config.toml`, which you can also edit by hand. After editing the file, choose **Takvimi ve ayarları yenile** on the window's Genel page.

Before replacing settings, Islora keeps the previous complete version in `config.toml.bak`. If the main file is missing after an interrupted update, it restores that backup. The backup can contain the private calendar address as well.

| Setting | Meaning | Default |
|---|---|---|
| `calendar_ics_url` | Private iCal address of your calendar. Treat it like a password. | empty |
| `timer_presets` | The four durations in the home view, in minutes. | `5, 10, 15, 25` |
| `start_mode` | What those buttons start: `focus` for a Windows Focus session, `timer` for Islora's own countdown. | `focus` |
| `material` | `black`, or `glass` for a frosted view of what is behind the pill. Glass turns black in Energy Saver and with Windows transparency off. | `black` |
| `island_style` | `island` floats below the top edge, `notch` is attached to it. | `island` |
| `notices_off` | Islora notices to hide, separated by commas. This includes `volume` and `brightness`. The file lists the names. | empty |
| `task_layout` | How focus, timers or a file send share the island with music: `bubble` keeps the music in the pill and the task in the bubble beside it, `shared` shows both in one pill, `front` gives the pill to the task. | `bubble` |
| `progress_style` | How the open view shows a send to a phone: `ring`, `edge` for light running along the island's edge, or `fill`. | `ring` |
| `sound_wave` | `off` removes the decorative music wave from the small pill. It is state-driven (not audio analysis). Energy Saver hides it too, restoring your choice when it ends. | `on` |
| `wave_shape` | Decorative wave shape: `classic_bars`, `fluid_wave`, `pulse_dots` or `micro_spectrum` (state-driven, not audio analysis). | `fluid_wave` |
| `wave_pattern` | Decorative wave motion pattern: `breathe`, `drift` or `ripple`. | `drift` |
| `wave_style` | The moving wave's pace and height: `calm`, `normal` or `lively`. | `normal` |
| `reduced_motion` | `on` minimizes transitions and keeps the sound wave still. Also available under **Genel**. | `off` |
| `visible_idle` | `on` keeps the compact clock pill visible while nothing else is active (still hides on fullscreen, lock, or display off). Also available under **Genel**. | `off` |
| `high_priority_apps` | Comma-separated Windows app IDs whose notifications get high priority (8–12 s duration and overflow protection). | empty |
| `private_apps` | Comma-separated Windows app IDs whose notification title, body, and logo are hidden (shows only the app name and `"Yeni bildirim"`). | empty |
| `suppress_native_osd` | `on` enables guarded suppression of the Windows 11 volume/brightness flyout on verified builds (fail-open; single shell host means volume and brightness cannot be suppressed separately). | `off` |
| `ui_density` | Interface density: `minimal`, `balanced`, or `detailed`. Also available under **Görünüm**. | `balanced` |
| `quick_controls_timeout` | Inactivity before Quick Controls closes: `5`, `8`, `15`, `30`, or `60` seconds; `0` keeps it open. Also available under **Genel**. | `8` |
| `settings_theme` | Settings window theme: `system`, `dark`, or `light` (overridden automatically when Windows High Contrast is active). | `system` |
| `airpods_ear_pause` | `on` pauses media when a supported wireless earbud is removed and resumes when put back. Also available under **Müzik Çalar**. | `on` |
| `autostart` | `on` starts Islora with Windows. A new copy turns it on by itself until you turn it off on the Genel page. | `on` |
| `update_check` | `off` stops the daily look for a new version and its notice. Also available under **Genel** as **Yeni sürümleri haber ver**. Islora keeps the time of the last check and the newer version it found in the same file. | `on` |

## Privacy

Islora has no account and no telemetry. On its own it makes two kinds of network request:

- It downloads the calendar address you set, every 15 minutes.
- Once a day it downloads two small files, the description of the latest release and its signature, from Islora's releases on GitHub. This is on by default. The only thing Islora says about itself is its name and version (`User-Agent: Islora/<version>`); it sends no cookies and nothing about you or your computer, though GitHub sees your IP address as with any download. Turn off **Yeni sürümleri haber ver** on the Genel page to stop it.

The new exe itself is downloaded only when you press **Güncelle**.

While you send files to a phone, and only then, Islora runs a small web server on your computer that only devices on the same network can reach. It answers only at an address with a one-time code in it, which the QR code carries, offers only the files you dropped, and stops once they are downloaded or after 5 minutes without a download. The files go straight from your computer to the phone and never through the internet. With **Doğrudan bağlan**, Islora also opens a Wi-Fi network of its own for the same time, with a new random password each time that only the code carries. The computer's internet is not shared over it, and the computer stays on its own network meanwhile. To tell whether a phone can get through, Islora reads Windows' firewall settings and the rules that name it. It never changes the firewall.

These local transfers currently use unencrypted HTTP. The temporary code limits access, but someone able to observe traffic on the network could see the code and file contents. Use a trusted network for sensitive files.

To start with Windows, Islora adds itself to your account's startup list, the one Task Manager shows, and nothing else.

The shelf keeps where your files are, never copies, and forgets them when Islora quits. Converted pictures are saved next to the original, which is left as it was.

Islora never reads what you copy, only whether it was text, an image or a file, and it skips copies marked by password managers. Of the keyboard it notices only Caps Lock, Num Lock, the language shortcut and the screen clip shortcut, and keeps nothing you type. From the Clock app's settings it reads the timers and nothing else.

## System load

Islora is written in Rust with no runtime or web view. Almost every source waits for a Windows event, and shape animations run in the Windows compositor, so the app itself does no work per frame. With nothing to show, 0.4.0 used 0 ms of CPU over 15 seconds and about 8 MB of private memory, as 0.0.3 did. The web server for a phone and the picture work run only while they are needed.

Two explicit exceptions apply:
- The **sound wave** in the small pill while music plays is a decorative, state-driven animation (not audio analysis). Because it loops, the compositor (`dwm.exe`) redraws it on every frame, which costs about half a CPU core at 144 Hz (new shapes like `fluid_wave` and `micro_spectrum` still need real-hardware DWM measurements). Turn off **Ses dalgası** in Settings to hide it; it also disappears while Windows Energy Saver is on.
- **CPU and RAM threshold alerts** (`cpu` and `memory` in `notices_off`) use a single 5-second Win32 timer (`GetSystemTimes` / `GlobalMemoryStatusEx`) only while at least one of the two notices is enabled. Turning both off cancels the timer completely (0 polling).

## Known limits

- Notification access requires permission in Windows; real-time events require Windows package identity (MSIX), so an unpackaged `.exe` uses a bounded 5-second poll while enabled. Windows toast banners are not suppressed by `UserNotificationListener`.
- Display selection is available, but reconnect and multi-monitor behavior still
  need broader hardware validation.
- Windows volume and brightness flyout suppression (`suppress_native_osd`) is opt-in and guarded by a Windows 11 build allowlist with automatic fail-open. Because Windows 11 hosts both volume and brightness in one shell window (`XamlExplorerHostIslandWindow`), per-event volume-versus-brightness suppression is not possible without Explorer injection.
- The first time you send to a phone, Windows asks whether Islora may use the network. Allow it, or the phone cannot connect. The open code says so when the firewall turns phones away on the network you are on.
- **Doğrudan bağlan** needs a Wi-Fi card that supports Wi-Fi Direct, as most laptops have. The phone shows that its network has no internet while it is joined, which is expected. With Windows' Mobile Hotspot on, the phone has to be on the hotspot already, as Islora cannot read its password to offer a code for joining it.
- Telling songs from videos rests on what each site sends. A page that sends nothing counts as a video, and an odd title can be misread.
- A screen clip shows a preview only when the Snipping Tool saves it as a file. Otherwise the island says it was copied.
- Converting HEIC pictures needs Microsoft's HEIF Image Extensions, and AVIF the AV1 Video Extension, both free in the Microsoft Store.
- Some notices are unit tested but have not been checked against real events yet. The [release notes](https://github.com/ucanalgan/islora/releases/latest) list them.

## Building

You need the pinned Rust toolchain (`rust-toolchain.toml`) and the MSVC build tools with the Windows SDK.

```powershell
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --release --locked
```

For a path-remapped, privacy-scanned release binary with `SHA256SUMS.txt`, run `.\scripts\release.ps1`. The binary is `target\release\islora.exe`. `crates/island-core` holds the logic and has no Windows dependency, so it can be tested on its own. `crates/island-app` holds the windows, settings UI, drawing and event sources. See [architecture](docs/ARCHITECTURE.md) for the boundary between them. `spikes` keeps the early experiments and is not part of the build.

## License

Licensed under the [MIT License](LICENSE).
