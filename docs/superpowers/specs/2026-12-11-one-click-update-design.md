# Tek tıkla güncelleme: tasarım (hedef sürüm 1.1.0)

## Neden
Islora'yı kullananların her yeni sürümde GitHub'a girip `islora.exe`'yi indirip elle değiştirmesi zor. Kullanıcı uygulamadan tek düğmeyle güncel sürüme geçebilmeli.

## Hedefler
- Ayarlar > Genel'de "Güncellemeleri denetle"; yeni sürüm varsa "Güncelle".
- Varsayılan **açık** "Yeni sürümleri haber ver" ayarı (kullanıcı kapatabilir). Açıkken günde en çok bir kez denetler ve adada sürüm başına bir kez "Yeni sürüm hazır" der.
- Kurulum yalnız kullanıcı "Güncelle"ye basınca olur.
- İmzası doğrulanmayan hiçbir dosya kurulmaz ve çalıştırılmaz.
- Güncelleme yarıda kalırsa eski sürüm çalışır durumda kalır.

## Hedef olmayanlar
- Sessiz ya da kendiliğinden kurulum.
- Kurulum paketi (Inno/MSIX), kod imzalama sertifikası. Windows'un "tanınmayan uygulama" uyarısı bu işin konusu değil.
- Eski sürüme dönme, parça (delta) indirme, beta kanalı.
- Anahtar değiştirme mekanizması.

## Başarısızlık sayılacaklar
- Ayar kapalıyken, düğmeye basılmadan yapılan ağ isteği.
- Kullanıcının uygulamasız kalması.
- Deneme kopyasının ya da geliştirme derlemesinin gerçek sürümü değiştirmesi.

## Yaklaşımlar
1. **Uygulama içi indirme, imza doğrulama, exe değiştirme (seçildi).** Kullanıcı için tek tık. Yeni bağımlılık yok: indirme WinRT `HttpClient`, doğrulama Windows CNG (ikisinin de Cargo özellikleri açık).
2. Yalnız "denetle" düğmesi, sürüm sayfasını açar. Küçük iş, ama indirme zahmeti kalır.
3. winget. Uygulamaya kod eklemez, ama sıradan kullanıcı terminal kullanmaz.

Ayrı bir güncelleyici program ya da hazır güncelleme çatısı, tek dosyalık taşınabilir uygulama için gereksiz bulundu.

## Umut'un kararları
- Tek tıkla güncelleme.
- Düğmeye ek olarak otomatik denetim, **varsayılan açık**.
- İmza anahtarı parolalı dosyada, bir yedeği Umut'ta. Parolayı yalnız Umut yazar.
- Yayında Umut'un işi tek hazır komut olsun: komutu Augusto verir, Umut çalıştırıp parolayı yazar.

## Tasarım

### Sürümle birlikte yüklenen dosyalar
`islora.exe` ve `SHA256SUMS.txt` aynen kalır. İki dosya eklenir:
- `update.txt`: sürüm numarası, exe boyutu, exe'nin SHA-256'sı. Küçük, satır satır `anahtar=değer`.
- `update.sig`: `update.txt`'nin ECDSA P-256 / SHA-256 imzası.

İmza exe'ye değil `update.txt`'ye atılır; böylece sürüm numarası da imzalıdır ve eski, açığı olan bir sürüm "yeni" diye sunulamaz.

### Denetim
- Adres: `https://github.com/ucanalgan/islora/releases/latest/download/update.txt` ve `.../update.sig`. GitHub API'si ve JSON ayrıştırma gerekmez.
- Yalnız HTTPS. Boyut sınırları: `update.txt` ve imza 4 KB, exe 50 MB.
- Sıra: imzayı doğrula, sonra içeriği ayrıştır. Sürüm, çalışan sürümden **büyük** değilse güncelleme yoktur.
- İstekte yalnız `Islora/<sürüm>` kimliği gider; kullanıcıya ait bilgi gönderilmez.

### Kurulum
1. Exe'yi çalışan dosyanın yanına `<ad>.new` olarak indir.
2. Boyut ve SHA-256 `update.txt` ile aynı mı bak; değilse sil.
3. Çalışan dosyayı `<ad>.old` yap, `<ad>.new` dosyasını asıl ada taşı. İkinci adım başarısızsa eskiyi geri al.
4. Yeni exe'yi "güncelleme sonrası" bayrağıyla başlat; bayrak eski sürecin kapanmasını beklemesini söyler (tek kopya kilidi yüzünden). Başlatılamazsa eski dosyayı geri al.
5. Yeni sürüm açılışta `<ad>.old` dosyasını siler.

Dosya adı sabit varsayılmaz (çalışan exe'nin yolu kullanılır), bu yüzden başlangıç kaydı ve kısayollar bozulmaz. Klasöre yazılamıyorsa kullanıcıya söylenir ve sürüm sayfası açılır.

### Arayüz (TR ve EN)
- Genel sayfasında: "Güncellemeleri denetle" düğmesi, "Yeni sürümleri haber ver" anahtarı, bir durum satırı ("Güncelsin", "1.1.1 hazır", "İndiriliyor…", "Denetlenemedi"). Yeni sürüm varken düğme "Güncelle" olur; yanında sürüm notları bağlantısı.
- Ada bildirimi: "Yeni sürüm hazır"; tıklayınca Ayarlar > Genel açılır.
- İndirme arka planda yapılır, arayüz donmaz.
- Ayar `config.toml`'da; son denetim zamanı ve bildirilen sürüm de saklanır.

### Yayın tarafı
- Anahtarı Umut kendi terminalinde bir kez üretir (Git ile gelen `openssl`, parolalı PEM; parolayı `openssl` kendisi sorar). Dosya depoya girmez; Umut bir yedeğini alır.
- Açık anahtar kaynak koda gömülür.
- `scripts/release.ps1` `update.txt`'yi üretir. Umut tek bir hazır komut çalıştırır (`scripts/sign-update.ps1`): parola sorulur, `update.sig` yazılır, imza açık anahtarla doğrulanır ve `update.txt` ile birlikte release'e yüklenir. Derleme, tarama, release notları ve `dist` Augusto'da kalır.
- Release imzasız "Latest" olarak yayınlanmaz: taslak olarak hazırlanır, imza yüklendikten sonra yayınlanır. Böylece güncelleyici hiçbir an yarım bir release görmez.
- `RELEASE_POLICY.md` ve README güncellenir: "indirilen dosya çalıştırılmaz" kuralı "yalnız kullanıcı tıklayınca ve imza doğrulanınca" olur. Islora'nın "istemeden ağa çıkmaz" sözü değişir: günlük sürüm denetimi (kapatılabilir) ağ bölümüne açıkça yazılır.

### Güvenli test
- `--second-copy` kopyaları güncelleme kuramaz.
- Debug derlemeler gerçek GitHub adresinden kurulum yapmaz; yalnız aşağıdaki deneme yoluyla kurar.
- Yalnız debug derlemede: deneme adresi ve deneme açık anahtarı dışarıdan verilebilir. Yayın derlemesinde bu yol yoktur.
- Birim testleri: sürüm karşılaştırma, `update.txt` ayrıştırma, imza doğrulama (doğru, bozuk, başka anahtar), geçici klasörde dosya değiştirme ve geri alma.
- Uçtan uca: geçici klasördeki debug kopyası, yerel deneme sunucusundan güncellenir.

## Bilinen sınırlar
- 1.1.0 öncesi sürümleri kullananlar bir kez daha elle indirir.
- Anahtar ve yedeği kaybolursa mevcut kullanıcılar bir kez elle indirmek zorunda kalır.
- Anahtar ve parolası çalınırsa saldırgan, GitHub hesabını da ele geçirirse sahte güncelleme dağıtabilir.
- İmzasız exe'yi virüs tarayıcıları kendini değiştirirken engelleyebilir; gerçek cihazda denenmeden bilinmez.

## Yapıcıya bırakılanlar
Modül bölünmesi (saf mantık `island-core`'da), imza biçiminin dönüştürülmesi, tam metinler ve yerleşim ölçüleri, denetimin açılıştan ne kadar sonra yapılacağı.
