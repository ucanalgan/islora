<div align="center">

<img src="assets/screenshots/hero.webp" width="100%" alt="A drop of glass comes out of the top of the screen and becomes the island: it shows the song that is playing, a timer joins it, and it opens into the player">

<br>

<a href="https://github.com/ucanalgan/islora/releases/latest/download/islora-setup.exe"><img src="assets/download.svg" height="60" alt="Download the Islora installer for Windows 11, 64-bit"></a>

<sub>or <a href="https://github.com/ucanalgan/islora/releases/latest/download/islora.exe">islora.exe on its own</a>, without installing</sub>

<sub>Free and open source · no administrator rights, no account, no telemetry · English / Türkçe</sub>

[Release notes](https://github.com/ucanalgan/islora/releases/latest) · [Guide](docs/GUIDE.md) · [Report a problem](https://github.com/ucanalgan/islora/issues)

</div>

<details open>
<summary><b>English</b> · click to fold</summary>

### What is going on, in one place

Islora is a live island at the top of your screen. It shows the music that plays, timers, files on their way and what changes on your computer. When there is nothing to show, it hides.

#### Liquid glass

The island drops out of the edge of the screen, spreads, and goes back the same way. It is dark behind the text, clears towards the bottom and bends what is behind it at its rim. The buttons are drops of glass that give way under a press.

| | |
| :---: | :---: |
| <img src="assets/screenshots/liquid.png" alt="The open player in liquid glass over a sunset, with clear glass buttons"> | <img src="assets/screenshots/liquid_vivid.png" alt="The same player with buttons and rim in the orange of the album cover"> |
| **Clear** buttons | **Vivid**, here with the colour of the album cover |

#### Your look

Keep it plain if you like that better. Every surface can float as an island or hang from the edge as a notch.

| | |
| :---: | :---: |
| <img src="assets/screenshots/island.png" alt="The small island in black, with a camera bubble beside it"> | <img src="assets/screenshots/glass.png" alt="The small island in frosted glass over coloured shapes"> |
| **Black** | **Glass**, which is frosted |
| <img src="assets/screenshots/liquid_island.png" alt="The small island in liquid glass over a sunset, with a camera bubble beside it"> | <img src="assets/screenshots/notch.png" alt="The small island as a black notch at the edge of the screen"> |
| **Liquid** | Black as a **Notch** |

You find these under **Settings → Appearance**. The colour of the cover is **Album artwork color** under **Settings → Music Player**.

#### What it does

- **Music and video.** Controls any player that reports to Windows, such as Spotify or YouTube in a browser. A click on the song takes you to the player, and the colours can follow the album cover.
- **Files.** Drag them to the top of the screen to keep them at hand, send them to a phone, or convert pictures.
- **Send to phone.** Scan a code with the phone's camera. No app, no account, and the files stay on your network.
- **Receive from phone.** Choose it in the island's right-click menu, pick a folder and scan the code. Photos and files from the phone go into that folder.
- **Agent sessions.** See what your local Claude Code and Codex sessions are doing, and when Claude waits for you.
- **Timers and calendar.** Countdowns, Windows Focus sessions, and your next event from a private calendar link.
- **Your computer.** Volume, brightness, battery, Bluetooth, network, screenshots, and when the camera or microphone is in use.
- **Notifications.** Windows notifications appear on the island too, once you allow it.

| | |
| :---: | :---: |
| <img src="assets/screenshots/music.png" alt="The open player with cover, progress and playback buttons"> | <img src="assets/screenshots/drop.png" alt="Two files dragged to the island, over the places Shelf, Send to phone and Convert"> |
| Music and video | Drop files here |
| <img src="assets/screenshots/phone.png" alt="A code that a phone scans to download two files"> | <img src="assets/screenshots/timer.png" alt="A running timer with Stop and Pause"> |
| Send to phone | Timers |

<div align="center"><img src="assets/screenshots/quick_controls.png" width="50%" alt="Quick Controls with Wi-Fi, Bluetooth, volume, brightness, timer and calendar"><br>Quick Controls</div>

<br>

<div align="center"><img src="assets/screenshots/settings.png" width="75%" alt="The appearance page of the settings with a preview of the island"><br>Settings</div>

<br>

<sub>The pictures come from Islora's own drawing code, with sample content.</sub>

#### Get started

1. Download `islora-setup.exe` and run it. It installs for your account only and adds Islora to the Start menu. Prefer a single file? Put `islora.exe` in any folder and run that instead.
2. Neither file has a Windows code signature, so SmartScreen may warn you: choose **More info → Run anyway**. You can [check the download](docs/GUIDE.md#check-the-download) first.
3. The settings open by themselves. Pick a look, then play some music.

| To | Do this |
|---|---|
| Open the island | Press `Win+Alt+Space`, or rest the pointer on the middle of the top screen edge |
| Expand or collapse it | Click it |
| Go to the player | Expand the island and click the cover or the title |
| Keep, send or convert files | Drag them to the middle of the top screen edge |
| Open Quick Controls | Expand the island and choose the icon at the upper right |
| Change settings | Use the tray icon, or run Islora again |

To show local agent sessions, open **Settings → Activities → Agent sessions** and turn on Claude, Codex, or both. Both start off.

#### More

<details>
<summary>Privacy</summary>

Islora has no account and no telemetry. On its own it contacts only two places: GitHub, once a day for new versions, which you can turn off, and the calendar address you set.

Apart from agent sessions, if you turn them on, it does not read what you copy or type. It reads Windows notifications only if you allow it, to show them, and does not save or send them. Liquid glass reads the part of the screen behind the island to draw it bent; that picture is never saved or sent. Files you send to a phone or receive from one go directly between the two, over plain HTTP, so use a network you trust.

When you turn on agent sessions, Islora reads the session files that Claude Code and Codex keep in your user profile. Those files contain the conversation. Islora uses only the state, times, project folder and session name. It saves and sends none of that information. The file format is unofficial, so an update to either tool can break this until Islora catches up. Sessions in the browser, in the cloud and in WSL do not appear.

Islora hides during full screen apps, except for a moment when the volume or brightness changes (you can turn that off), and stays out of screenshots, recordings and screen sharing. The [guide](docs/GUIDE.md#privacy-in-detail) has the details.

</details>

<details>
<summary>Updates</summary>

Islora looks for a new version once a day and tells you on the island. Nothing is installed until you press **Update** under **Settings → Updates & Backup**, and only a release with a valid signature is accepted. Coming from 1.0.x, download the new version by hand once.

Already using the single exe? The installer keeps your settings. If the old copy is running or starts with Windows, it also offers to move that file to the Recycle Bin. To remove Islora, use **Windows Settings → Apps → Installed apps**; your settings stay unless you choose to delete them. [More about installing](docs/GUIDE.md#install-move-and-remove)

</details>

<details>
<summary>Good to know</summary>

- Islora needs 64-bit Windows 11.
- The moving sound wave is decorative and has a cost: about half a CPU core at 144 Hz while music plays. You can turn it off under **Settings → Music Player**.
- Liquid glass draws again when something moves behind the island, which costs a few percent of one CPU core. Over a still page it draws nothing.
- Several monitors and unusual display setups have had less testing. If something looks wrong, please [open an issue](https://github.com/ucanalgan/islora/issues) with your Windows version and what you were doing.

More in [known limits](docs/GUIDE.md#known-limits).

</details>

<details>
<summary>Build it yourself</summary>

You need the Rust toolchain pinned in `rust-toolchain.toml` and the Windows SDK.

```powershell
git clone https://github.com/ucanalgan/islora.git
cd islora
cargo test --workspace --locked
cargo build --release --locked
```

The binary is `target\release\islora.exe`. `scripts\release.ps1` also builds the installer and needs Inno Setup 6.7 or later. `crates/island-core` holds the logic without any Windows dependency, and `crates/island-app` the windows, drawing and event sources; see [architecture](docs/ARCHITECTURE.md). Pull requests go to the `dev` branch.

</details>

</details>

<details>
<summary><b>Türkçe</b> · okumak için tıkla</summary>

### Olup biten her şey tek yerde

Islora, ekranının üstünde duran canlı bir ada. Çalan müziği, zamanlayıcıyı, gönderilen dosyaları ve bilgisayarında değişenleri gösterir. Gösterecek bir şey yoksa gizlenir.

#### Sıvı cam

Ada, ekranın kenarından bir damla gibi iner, yayılır ve aynı yoldan geri döner. Yazıların arkasında koyudur, aşağı doğru saydamlaşır ve arkasındaki görüntüyü kenarında büker. Düğmeler, basınca esneyen cam damlalarıdır.

| | |
| :---: | :---: |
| <img src="assets/screenshots/liquid.png" alt="Gün batımının üstünde, saydam cam düğmelerle sıvı cam müzik çalar"> | <img src="assets/screenshots/liquid_vivid.png" alt="Aynı müzik çalar; düğmeleri ve kenarı albüm kapağının turuncusunda"> |
| **Berrak** düğmeler | **Canlı**, burada albüm kapağının rengiyle |

#### Senin görünümün

Sade seversen o da var. Her tasarım ister ada gibi havada durur, ister çentik gibi kenara yapışır.

| | |
| :---: | :---: |
| <img src="assets/screenshots/island.png" alt="Siyah küçük ada, yanında kamera baloncuğu"> | <img src="assets/screenshots/glass.png" alt="Renkli şekillerin üstünde buzlu cam küçük ada"> |
| **Siyah** | **Cam**, buzlu |
| <img src="assets/screenshots/liquid_island.png" alt="Gün batımının üstünde sıvı cam küçük ada, yanında kamera baloncuğu"> | <img src="assets/screenshots/notch.png" alt="Ekranın kenarında siyah çentik olarak küçük ada"> |
| **Sıvı** | **Çentik** olarak siyah |

Bunlar **Ayarlar → Görünüm** sayfasında. Kapağın rengi ise **Ayarlar → Müzik Çalar** sayfasındaki **Albüm kapağı rengi**.

#### Ne işe yarar?

- **Müzik ve video.** Spotify ya da tarayıcıdaki YouTube gibi, Windows'a bilgi veren her oynatıcıyı yönetir. Şarkıya tıklayınca oynatıcıya gidersin; renkler albüm kapağına uyabilir.
- **Dosyalar.** Ekranın üstüne sürükle: elinin altında tut, telefona gönder ya da resimleri dönüştür.
- **Telefona gönder.** Kodu telefonun kamerasıyla okut. Uygulama ve hesap gerekmez, dosyalar kendi ağında kalır.
- **Telefondan al.** Adanın sağ tık menüsünden seç, klasör belirle ve kodu okut. Telefondaki fotoğraf ve dosyalar o klasöre gelir.
- **Ajan oturumları.** Yerel Claude Code ve Codex oturumlarının ne yaptığını ve Claude'un ne zaman seni beklediğini gör.
- **Zamanlayıcı ve takvim.** Geri sayım, Windows odak oturumları ve özel takvim bağlantındaki sıradaki etkinlik.
- **Bilgisayarın.** Ses, parlaklık, pil, Bluetooth, ağ, ekran görüntüsü; kamera ya da mikrofon kullanılınca da haber verir.
- **Bildirimler.** İzin verirsen Windows bildirimleri de adada görünür.

| | |
| :---: | :---: |
| <img src="assets/screenshots/music.png" alt="Kapak, ilerleme ve oynatma düğmeleriyle açık müzik çalar"> | <img src="assets/screenshots/tr/drop.png" alt="Adaya sürüklenen iki dosya; raf, telefona gönder ve dönüştür bölmeleri"> |
| Müzik ve video | Dosyaları buraya bırak |
| <img src="assets/screenshots/tr/phone.png" alt="Telefonun iki dosyayı indirmek için okuttuğu kod"> | <img src="assets/screenshots/tr/timer.png" alt="Durdur ve duraklat düğmeleriyle çalışan zamanlayıcı"> |
| Telefona gönder | Zamanlayıcı |

<div align="center"><img src="assets/screenshots/tr/quick_controls.png" width="50%" alt="Wi-Fi, Bluetooth, ses, parlaklık, zamanlayıcı ve takvimle Hızlı Kontroller"><br>Hızlı Kontroller</div>

<br>

<div align="center"><img src="assets/screenshots/tr/settings.png" width="75%" alt="Ayarların görünüm sayfası ve adanın önizlemesi"><br>Ayarlar</div>

<br>

<sub>Görseller Islora'nın kendi çizim koduyla, örnek içerikle hazırlandı. Uygulama Türkçe de çalışır.</sub>

#### Başlarken

1. `islora-setup.exe` dosyasını indir ve çalıştır. Yalnız senin hesabına kurulur ve Islora'yı Başlat menüsüne ekler. Tek dosya mı istiyorsun? `islora.exe` dosyasını istediğin klasöre koyup onu çalıştır.
2. İki dosyada da Windows kod imzası olmadığı için SmartScreen uyarabilir: **Ek bilgi → Yine de çalıştır**'ı seç. İstersen önce [indirdiğin dosyayı doğrula](docs/GUIDE.md#check-the-download) (İngilizce).
3. Ayarlar kendiliğinden açılır. Bir görünüm seç, sonra müzik aç.

| Ne yapmak istiyorsun? | Nasıl? |
|---|---|
| Adayı açmak | `Win+Alt+Boşluk`'a bas ya da imleci ekranın üst kenarının ortasında beklet |
| Büyütmek ya da küçültmek | Adaya tıkla |
| Oynatıcıya gitmek | Adayı büyüt, kapağa ya da şarkı adına tıkla |
| Dosya saklamak, göndermek, dönüştürmek | Dosyaları üst kenarın ortasına sürükle |
| Hızlı Kontroller'i açmak | Adayı büyüt, sağ üstteki simgeyi seç |
| Ayarları değiştirmek | Bildirim alanındaki simgeyi kullan ya da Islora'yı yeniden çalıştır |

**Ayarlar → Etkinlikler → Ajan oturumları** bölümünden Claude'u, Codex'i veya ikisini birden aç. Başlangıçta ikisi de kapalıdır.

#### Daha fazlası

<details>
<summary>Gizlilik</summary>

Islora hesap istemez ve kullanım verisi toplamaz. Kendiliğinden yalnız iki yere bağlanır: yeni sürüm için günde bir kez GitHub'a (kapatabilirsin) ve senin girdiğin takvim adresine.

Ajan oturumlarını açmadığın sürece kopyaladıklarını ve yazdıklarını okumaz. Windows bildirimlerini yalnız izin verirsen ve göstermek için okur; kaydetmez, göndermez. Sıvı cam, adayı çizmek için ekranın arkada kalan kısmını okur; bu görüntü kaydedilmez ve gönderilmez. Telefona gönderdiğin ya da telefondan aldığın dosyalar şifresiz HTTP ile doğrudan iki cihaz arasında gider, bu yüzden güvendiğin bir ağ kullan.

Ajan oturumlarını açarsan Islora, Claude Code ve Codex'in kullanıcı profilinde tuttuğu oturum dosyalarını okur. Bu dosyalar konuşmayı içerir. Islora yalnızca oturumun durumunu, zaman bilgilerini, proje klasörünü ve oturum adını kullanır. Bu bilgileri kaydetmez ve göndermez. Dosya biçimi resmî olmadığı için bu araçlardan biri güncellendiğinde Islora uyum sağlayana kadar özellik çalışmayabilir. Tarayıcıdaki, buluttaki ve WSL'deki oturumlar görünmez.

Ada tam ekran uygulamalarda gizlenir; ekran görüntüsüne, kayda ve ekran paylaşımına çıkmaz. Ayrıntılar [kılavuzda](docs/GUIDE.md#privacy-in-detail) (İngilizce).

</details>

<details>
<summary>Güncelleme</summary>

Islora günde bir kez yeni sürüme bakar ve adada haber verir. **Ayarlar → Güncelleme ve Yedek** sayfasında **Güncelle**'ye basmadan hiçbir şey kurulmaz ve yalnız geçerli imzası olan sürüm kabul edilir. 1.0.x kullanıyorsan yeni sürümü bir kez elle indir.

Tek exe'yi mi kullanıyorsun? Kurulum ayarlarını korur. Eski kopya çalışıyorsa ya da Windows ile başlıyorsa o dosyayı Geri Dönüşüm Kutusu'na taşımayı da önerir. Islora'yı kaldırmak için **Windows Ayarları → Uygulamalar → Yüklü uygulamalar**'ı kullan; silmeyi seçmezsen ayarların kalır. [Kurulum hakkında daha fazlası](docs/GUIDE.md#install-move-and-remove) (İngilizce)

</details>

<details>
<summary>Bilmen iyi olur</summary>

- 64 bit Windows 11 gerekir.
- Hareketli ses dalgası süs içindir ve bir bedeli var: müzik çalarken 144 Hz ekranda yaklaşık yarım işlemci çekirdeği kullanır. **Ayarlar → Müzik Çalar**'dan kapatabilirsin.
- Sıvı cam, adanın arkasında bir şey hareket edince yeniden çizilir ve bir çekirdeğin yüzde birkaçını kullanır. Hareketsiz sayfada hiç çizmez.
- Birden çok ekran ve alışılmadık ekran düzenleri daha az denendi. Bir sorun görürsen Windows sürümünü ve ne yaptığını yazarak [bildir](https://github.com/ucanalgan/islora/issues).

Tamamı [bilinen sınırlar](docs/GUIDE.md#known-limits) bölümünde (İngilizce).

</details>

<details>
<summary>Kendin derle</summary>

`rust-toolchain.toml` içindeki Rust sürümü ve Windows SDK gerekir.

```powershell
git clone https://github.com/ucanalgan/islora.git
cd islora
cargo test --workspace --locked
cargo build --release --locked
```

Program `target\release\islora.exe` olarak çıkar. `scripts\release.ps1` kurulum dosyasını da üretir ve Inno Setup 6.7 ya da üstünü ister. Kodun düzeni [mimari belgesinde](docs/ARCHITECTURE.md) (İngilizce). Katkılar `dev` dalına gönderilir.

</details>

</details>

<div align="center"><br>

[MIT License](LICENSE) · [Third party notices](THIRD_PARTY_NOTICES.md)

</div>
