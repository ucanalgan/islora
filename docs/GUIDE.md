# Islora guide

Everything the [README](../README.md) leaves out. Names of buttons and pages are those of the English interface; Islora follows the Windows display language (Turkish, otherwise English), and you can change it under **Settings > General**.

- [Check the download](#check-the-download)
- [Install, move and remove](#install-move-and-remove)
- [What it shows](#what-it-shows)
- [Using it](#using-it)
- [Updates](#updates)
- [Settings file](#settings-file)
- [Privacy in detail](#privacy-in-detail)
- [System load](#system-load)
- [Known limits](#known-limits)

## Check the download

Each release has a `SHA256SUMS.txt`. Compare it with the result of this command, run where you saved the file:

```powershell
Get-FileHash -Algorithm SHA256 .\islora-setup.exe
```

For the single exe, use `.\islora.exe` instead.

## Install, move and remove

`islora-setup.exe` installs Islora for your Windows account only, in `%LOCALAPPDATA%\Programs\Islora`, and adds it to the Start menu. It needs no administrator rights. It contains the same `islora.exe` that is offered on its own, and both update themselves the same way.

**If Islora is running,** the setup asks it to close and waits. It never ends it by force; if it does not close, the setup tells you and changes nothing.

**If you use the single exe,** your settings are kept, and if Islora starts with Windows, that entry now starts the installed copy. The setup shows where the old exe is when it is running or starts with Windows, and moves it to the Recycle Bin unless you clear the box. An exe it does not find stays where it is.

**To remove Islora,** open **Windows Settings > Apps > Installed apps**. This removes the program, the Start menu entry and its startup entry. You are asked whether to delete your settings too; the answer is No unless you change it. To remove the single exe, turn off starting with Windows under **Settings > General**, quit Islora and delete the file.

An older setup does not replace a newer installed version.

## What it shows

- **Music and video:** cover, title, artist, progress and playback buttons for any player that reports to Windows. You can seek, shuffle and repeat when the player allows it. Where a player has no previous or next, as for a single video, the buttons beside play jump 10 seconds back and 30 forward. Click the cover, the title or the artist in the open view to go to the player: its window comes to the front, and in Chrome the tab with that title is selected if there is one. Songs are told from videos by what comes with them, such as an album, a square cover, the controls on offer and the title, not by which app or site plays them. So a new song is announced and the next video is not. With **Album artwork color** on, the sound wave and the progress bar take their colour from the cover.
- **Timers:** Islora's own countdown, Windows Focus sessions in both directions, and running timers from the Clock app. Clock timers are read-only, as Windows offers no public way to create them.
- **Calendar:** events from a private iCal address, as a bubble 30 minutes before they start, in the pill 5 minutes before, and as an alert when they begin.
- **Files:** drag files to the top of the screen and three places open.
  - **Shelf** keeps them at hand to drag somewhere else later.
  - **Send to phone** shows a code that a phone camera scans to download files and folders over your network. Folders download as ZIPs. If you send multiple items, the page also offers **Download all (ZIP)**. A phone browser can resume an interrupted single-file download while the same code is active if the file is unchanged. Interrupted ZIP downloads start over. When the phone and the computer share no Wi-Fi, choose **No shared Wi-Fi**: the computer opens a small Wi-Fi network of its own, and needs no internet or router for it. The phone joins it with the first code (1/2) and downloads with the second (2/2). With Windows' Mobile Hotspot on, it serves the files there instead. If no phone has opened the page after 45 seconds, the code suggests this, as some networks keep their devices apart. If the computer's network address changes while the send is waiting, scan the new code to continue. If the connection is lost, the send waits for a network while the transfer is still active.
  - **Receive from phone**, in the right-click menu, asks for a folder and shows a code. The phone opens a page with it and asks to connect; allow it on the computer, then choose photos or files on the phone. A file can have up to 100 GiB, one session up to 1,000 files and 200 GiB. Keep the phone awake while it sends a large file. A file with the same name is kept, and the new one gets a number. An interrupted file is removed. Both devices must be on the same Wi-Fi, and a file may take as long as it needs. The code waits 10 minutes for a phone. After that one scan is enough until you are finished: press **Done** on the phone, or send nothing more for 2 minutes after everything has come, and the session closes by itself. You can stop it on the computer too. With files still to send it waits up to an hour.
  - **Convert** saves pictures as JPG or PNG, or makes them smaller, next to the original.
- **System changes:** volume, brightness, Caps Lock, Num Lock, charger, low battery, Energy Saver, Bluetooth, supported wireless earbuds (battery of each bud, and a pause when one is removed), sound output, microphone, camera, internet, Wi-Fi, VPN, airplane mode, USB drives, displays, screenshots and screen clips, copied items, keyboard language, and high CPU or RAM load.
- **Windows notifications:** Windows asks once whether Islora may read them. If you allow it, Islora shows notifications from any app that posts them to the Windows Notification Center, with the app's icon and the text if there is any. Click one to open what it is about, such as the chat in an open WhatsApp Web tab. If the app cannot be told about the click, as with apps from the Microsoft Store, only the app opens. Right-click one to mute that app in Islora. They respect Do Not Disturb, Privacy Mode in Quick Controls and `private_apps`, and wait while the session is locked. Islora looks for new ones about every five seconds and does not save their text to disk.
- **Accessibility:** screen reader support and full keyboard navigation in Settings and Quick Controls, Windows High Contrast colours, and the Windows text size.

Two things can run at once: the main one sits in the pill and the second in a bubble beside it. A focus session, timer or file send keeps to the bubble by default while music plays, and volume or brightness never covers an open code or panel.

## Using it

| To | Do this |
|---|---|
| Open the island | Press `Win+Alt+Space`, or rest the pointer on the middle of the top screen edge. If that shortcut is taken, `Ctrl+Shift+Alt+Space` is used instead. |
| Expand or collapse it | Click the pill. Moving the pointer away also collapses it. |
| Switch to the second thing | Click the bubble. |
| Keep, send or convert files | Drag them to the middle of the top screen edge, or onto the island, and drop them on one of the three places. Files on the shelf wait in a bubble beside the island: click it to drag them out again. |
| Open Quick Controls | Expand an activity and select the controls icon at the upper right. |
| Start a timer or see your next events | Open Quick Controls and choose Timer or Calendar. Pressing the shortcut twice opens the home view. |
| Use Quick Controls with the keyboard | Tab or the arrow keys move, Enter or Space selects, Escape closes. Right-click Wi-Fi or Bluetooth for its page in Windows Settings. |
| Change how tasks share the island with music | **Settings > Activities**, under Layout. |
| Choose the display | **Settings > General**. If that display is disconnected, Islora uses the primary one until it returns. |
| Change settings | Run Islora again from the Start menu or its exe, use the gear in the home view, or the tray menu. |

The settings window has a search box, resets for each section and for everything, and a backup you can export and import. The backup is a JSON file with a checksum; it leaves out secrets and settings that belong to one computer.

## Updates

From 1.1.0 on, Islora can update itself with one click. If you use 1.0.x, download the newest version by hand once.

While it runs, Islora asks GitHub once a day whether there is a newer version, and says so on the island once a day until you update; the menu of the tray icon offers it too. Click either to open **Settings > Updates & Backup**. There, press **Update**: Islora downloads the new exe, puts it where the old one was and restarts. **Check for updates** on the same page looks right away.

Nothing is installed without that click. A release is accepted only if its description carries a valid signature from the Islora release key and its version is newer than yours, and the downloaded exe only if its size and SHA-256 match that description. If Islora cannot write to its folder, it says so and opens the release page instead.

To stop the daily check, turn off **Tell me about new versions** on the same page. See also the [release policy](RELEASE_POLICY.md).

## Settings file

Changes in the settings window apply at once. They are stored in `%APPDATA%\Islora\config.toml`, which you can also edit by hand; choose **Reload calendar & settings** under **Settings > Updates & Backup** afterwards.

Before replacing settings, Islora keeps the previous complete version in `config.toml.bak`. If the main file is missing after an interrupted write, it restores that backup. Both files can contain your private calendar address, so do not share them.

| Setting | Meaning | Default |
|---|---|---|
| `language` | `en` or `tr`. | Windows display language |
| `settings_theme` | Settings window theme: `system`, `dark` or `light`. High Contrast overrides it. | `system` |
| `material` | `liquid` for glass that clears towards the bottom and bends what is behind it at its rim, `glass` for a frosted view, or `black`. Both kinds of glass turn black in Battery Saver, with the high savings of Energy Saver and with Windows transparency off. Where the screen cannot be read, liquid looks like `glass`. | `black` |
| `liquid_look` | `clear` or `vivid`, under Buttons in Appearance when Surface is Liquid. `vivid` colours the buttons, and while music plays the rim takes the colour of the cover; `clear` leaves them clear. | `clear` |
| `island_style` | `island` floats below the top edge, `notch` is attached to it. | `island` |
| `ui_density` | `minimal`, `balanced` or `detailed`. | `balanced` |
| `reduced_motion` | `on` minimizes transitions and keeps the sound wave still. | `off` |
| `visible_idle` | `on` keeps a compact clock visible while nothing else is active. | `off` |
| `monitor` | The display that shows the island. | primary display |
| `indicator_style` | How volume, battery and other levels look: `ring`, `edge` or `context`. | `edge` |
| `suppress_native_osd` | `on` hides the Windows volume and brightness flyout on Windows builds where that was checked. If anything fails, the flyout comes back. | `on` |
| `fullscreen_levels` | `on` shows volume and brightness on the island for a moment over full screen apps, and nothing else. The Windows flyout shows instead when this is `off`, and in games that have the screen for themselves alone. | `on` |
| `notices_off` | Islora notices to hide, separated by commas, including `volume` and `brightness`. The file lists the names. | `cpu, memory` |
| `media_layout` | Music view: `compact`, `standard` or `informative`. | `standard` |
| `album_artwork_color` | `on` colours the sound wave and the progress bar like the album cover. Covers without a clear colour stay white. | `off` |
| `sound_wave` | `off` removes the decorative music wave. Battery Saver and the high savings of Energy Saver hide it too. | `on` |
| `wave_shape` | `classic_bars`, `fluid_wave`, `pulse_dots` or `micro_spectrum`. | `fluid_wave` |
| `wave_pattern` | `breathe`, `drift` or `ripple`. | `drift` |
| `wave_style` | The wave's pace and height: `calm`, `normal` or `lively`. | `normal` |
| `airpods_ear_pause` | `on` pauses media when a supported wireless earbud is removed and resumes when it is put back. | `on` |
| `task_layout` | How focus, timers or a file send share the island with music: `bubble` puts the task in a bubble, `shared` shows both in one pill, `front` gives the pill to the task. | `bubble` |
| `progress_style` | How the open view shows a send to a phone: `ring`, `edge` or `fill`. | `ring` |
| `timer_presets` | The four durations in the home view, in minutes. | `5, 10, 15, 25` |
| `start_mode` | What those buttons start: `focus` for a Windows Focus session, `timer` for Islora's own countdown. | `focus` |
| `claude_sessions` | Show local Claude Code sessions in the island. | `off` |
| `codex_sessions` | Show local Codex sessions in the island. | `off` |
| `calendar_ics_url` | Private iCal address of your calendar. Treat it like a password. | empty |
| `windows_notifications` | `on` shows Windows notifications on the island. Windows asks for access the first time. | `on` |
| `suppress_native_toast` | `on` hides the Windows notification banner while the island can show notifications. Without access, the banners stay. | `on` |
| `focus_hides_notifications` | `on` holds notifications back during a focus session or Do Not Disturb. | `on` |
| `muted_apps` | Windows app IDs whose notifications Islora does not show, separated by commas. | empty |
| `private_apps` | Windows app IDs whose notifications show only the app's name. | empty |
| `high_priority_apps` | Windows app IDs whose notifications stay longer (8 to 12 seconds). | empty |
| `quick_controls_timeout` | Seconds before Quick Controls closes by itself: `5`, `8`, `15`, `30` or `60`; `0` keeps it open. | `8` |
| `autostart` | `on` starts Islora with Windows. | `on` |
| `update_check` | `off` stops the daily look for a new version and its notice. Islora keeps the time of the last check and the newer version it found in the same file. | `on` |

A Claude or Codex installed while Islora runs is found when Settings is opened. Sessions in a terminal are listed, but a click cannot open them.

### Liquid glass

![Liquid glass on a wallpaper, a white and a dark page: pill, bubble, notch and open view](../assets/screenshots/liquid_surfaces.png)

A drop comes out of the edge of the screen, spreads into the island and goes back the same way:

![The island dropping in, opening and leaving](../assets/screenshots/liquid_motion.png)

For comparison, this is `glass`:

![The island in glass](../assets/screenshots/glass.png)

## Privacy in detail

On its own Islora makes two kinds of network request:

- It downloads the calendar address you set, every 15 minutes.
- Once a day it downloads two small files, the description of the latest release and its signature, from Islora's releases on GitHub. The only thing Islora says about itself is its name and version (`User-Agent: Islora/<version>`); it sends no cookies and nothing about you or your computer, though GitHub sees your IP address as with any download. You can [turn this off](#updates).

The new exe itself is downloaded only when you press **Update**.

While you send files to a phone, and only then, Islora runs a small web server on your computer that only devices on the same network can reach. It answers only at an address with a one-time code in it, which the QR code carries, offers only the files you dropped, and stops once they are downloaded or after 5 minutes without a download. The files go straight from your computer to the phone and never through the internet. With **No shared Wi-Fi**, Islora also opens a Wi-Fi network of its own for the same time, with a new random password each time that only the code carries. The computer's internet is not shared over it, and the computer stays on its own network meanwhile. To tell whether a phone can get through, Islora reads Windows' firewall settings and the rules that name it. It never changes the firewall.

Receiving works the same way in the other direction: the server runs only while **Receive from phone** is open, only the one browser you allowed can upload, and files are written only into the folder you chose.

These transfers use unencrypted HTTP. The temporary code limits access, but someone able to observe traffic on the network could see the code and the files. Use a trusted network for sensitive files.

To start with Windows, Islora adds itself to your account's startup list, the one Task Manager shows, and nothing else.

The shelf keeps where your files are, never copies, and forgets them when Islora quits. Converted pictures are saved next to the original, which is left as it was.

Islora never reads what you copy, only whether it was text, an image or a file, and it skips copies marked by password managers. Of the keyboard it notices only Caps Lock, Num Lock, the language shortcut and the screen clip shortcuts, and keeps nothing you type. From the Clock app's settings it reads the timers and nothing else. When you click a Windows notification on the island, Islora looks up what the click should open in the list of notifications Windows keeps on your computer. It reads that one entry, stores nothing and sends nothing.
Liquid glass reads the part of the screen behind the island to draw it bent. It does so on your graphics card, only while the island is visible. The picture is never saved or sent.

## System load

Islora is written in Rust with no runtime or web view. Almost every source waits for a Windows event, and shape animations run in the Windows compositor, so the app itself does no work per frame. With nothing to show, version 0.4.0 used 0 ms of CPU over 15 seconds and about 8 MB of private memory; newer versions have not been measured this way yet. The web server for a phone and the picture work run only while they are needed.

There are exceptions:

- The **sound wave** is a decorative animation, not an analysis of the audio. Because it loops, the compositor (`dwm.exe`) redraws it on every frame, which costs about half a CPU core at 144 Hz. Turn it off under **Settings > Music Player**; it also disappears in Battery Saver and with the high savings of Energy Saver.
- **Liquid glass** is drawn again when something moves behind the visible island, which costs a few percent of one CPU core. Over a still page it draws nothing.
- **CPU and RAM alerts** use one timer every 5 seconds, only while at least one of the two notices is on.
- **Windows notifications**, when turned on, are looked for about every 5 seconds.

## Known limits

- Moving between several displays, and reconnecting them, needs more testing on real hardware.
- Windows shows volume and brightness in one shared window, so the two flyouts can only be hidden together.
- The first time you send to a phone, Windows asks whether Islora may use the network. Allow it, or the phone cannot connect. If the firewall turns phones away on the network you are on, the open code says so. Click that line to open Windows' list of allowed apps and tick Islora for that kind of network. The line goes away by itself once it is allowed.
- **No shared Wi-Fi** needs Wi-Fi turned on and a Wi-Fi card that supports Wi-Fi Direct, as most laptops have. The phone shows that its network has no internet while it is joined, which is expected. With Windows' Mobile Hotspot on, the phone has to be on the hotspot already, as Islora cannot read its password to offer a code for joining it.
- Telling songs from videos rests on what each site sends. A page that sends nothing counts as a video, and an odd title can be misread.
- A screen clip shows a preview only when the Snipping Tool saves it as a file. Otherwise the island says it was copied.
- Converting HEIC pictures needs Microsoft's HEIF Image Extensions, and AVIF the AV1 Video Extension, both free in the Microsoft Store.
- Some notices are unit tested but have not been checked against real events yet.
