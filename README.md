# TermHub

Rust ile yazılmış, hızlı ve hafif bir masaüstü SSH istemcisi ve terminal. Pencere ve arayüz
[egui/eframe](https://github.com/emilk/egui) ile çiziliyor, SSH tarafı tamamen Rust
([russh](https://github.com/Eugeny/russh)); Electron ya da tarayıcı motoru yok. Tek bir
yaklaşık 12 MB'lık `.exe`.

*A fast, lightweight desktop SSH client and terminal written in Rust (egui + russh). UI text is Turkish.*

## Özellikler

- **Kasa (sunucu listesi):** SSH ve Uzak Masaüstü (RDP) sunucularını gruplara ayırma, renk, arama; çift tıkla bağlan.
  RDP sunucuları üstte, SSH sunucuları altta ayrı bölümlerde durur; bölüm ve grup başlıklarının solundaki **+**
  kutusuna tıklayıp PNG logo eklenir; sunucunun kendi logosu düzenleme panelinden seçilir.
- **Hızlı SSH (Ctrl+Shift+S, üst çubuktaki SSH):** `kullanıcı@adres[:port]` yazıp
  sunucuyu kaydetmeden bağlanma. Bu bağlantılar sadece "Son bağlantılar" listesinde durur. Yalnız adres
  yazılırsa kullanıcı adı sorulur (son kullanılan ad hazır gelir).
  Arama kutusuna `kullanıcı@adres` ya da `ssh kullanıcı@adres -p 2222` yazmak da aynı işi görür.
- **Kimlik doğrulama:** şifre, özel anahtar (şifreli anahtarlar dahil), keyboard-interactive.
  Sunucu anahtarı ilk bağlantıda sorulur ve hatırlanır, değişirse uyarı verilir.
- **Eski sunucular:** ssh-rsa / ssh-dss sunucu anahtarı, SHA-1 anahtar değişimi, CBC şifreleme
  ve hmac-sha1 de destekleniyor; bunlar listenin en sonunda, modern sunucularda güvenli olanlar seçilir.
- **Yerel terminal (Ctrl+Shift+T):** PowerShell ya da ayarlardan seçilen kabuk (ConPTY). İsteğe bağlı olarak
  program açılınca kendiliğinden bir sekme açılır (Ayarlar → Açılışta yerel terminal, varsayılan açık).
  PowerShell'de boş satırda Ctrl+D ile çıkılır. **Terminal +** düğmesine basınca ne açılacağı sorulur: cmd ya da
  PowerShell, normal ya da yönetici olarak. PowerShell 7 için Ayarlar → Yerel kabuk'a `pwsh.exe` yazılır.
- **Yönetici terminali:** **Terminal +** menüsündeki "cmd yönetici" ve "PowerShell yönetici" ile Windows izin sorar, kabuk
  aynı pencerede kırmızı işaretli bir sekmede açılır. TermHub'ın kendisi normal haklarla çalışır; kabuğu, yönetici
  olarak başlatılan penceresiz bir TermHub yardımcısı çalıştırır ve sekme kapanınca o da kapanır. Her sekme için ayrı
  izin sorulur. Yönetici sekmesi açıkken bu pencereye yazabilen her program yönetici haklarına ulaşabilir; işiniz
  bitince sekmeyi kapatın.
- **Uzak Masaüstü (RDP):** sunucu kaydında bağlantı türü "Uzak Masaüstü" seçilir; oturum SSH gibi bir sekmede
  açılır (Windows'un kendi Uzak Masaüstü bileşeni, `mstscax.dll`). Kullanıcı adı ya da parola kayıtlı değilse sekmede
  sorulur. Pencere boyutu değişince uzak masaüstü de uyum sağlar. Bağlantı kurulamazsa "Ayrı pencerede aç" ile
  mstsc kullanılabilir; o zaman parola yalnız o oturum için Windows kimlik bilgilerine (`TERMSRV/adres`) konur.
- **Hızlı RDP (Ctrl+Shift+R, üst çubuktaki RDP):** `adres` ya da `kullanıcı@adres[:port]` yazıp kaydetmeden bağlanma.
- **Kısayollar (Kasa → Kısayollar):** cmd, PowerShell, yönetici terminalleri, SSH, RDP, bölmeler ve kasadaki her
  sunucu için klavye kısayolu atanır. README'de yazan tuşlar ilk ayarlardır.
- **Sekmeler:** sürükleyerek sıralama, çift tıkla yeniden adlandırma, çoğaltma, orta tıkla kapatma.
- **Bölmeler:** sınırsız sayıda sağa (Ctrl+Shift+D) ve aşağı (Ctrl+Shift+E) bölme, çizgileri
  sürükleyerek boyutlandırma. `exit` yazılan bölme kendiliğinden kapanır, klavye yandakine geçer.
- **Terminal:** seçince kopyalar; sağ tık yapıştırır; Shift+sağ tık menüyü açar; çift tık kelimeyi,
  üç tık satırı seçer; seçim kaydırınca metnin üzerinde kalır ve kenara sürükleyince ekran kayar.
  Kaydırma çubuğu, fare tekerleği, Shift+PageUp/PageDown. Ctrl+tekerlek yazı boyutu.
- **Geçmişten öneri:** daha önce çalıştırılan bir komut silik olarak görünür, **→** ya da **End**
  ile tamamlanır. **Tab** her zaman kabuğa gider (normal Linux tamamlama). Şifre gibi ekrana
  yansımayan girişler hatırlanmaz; boşlukla başlayan komutlar ve parola/token içeren komutlar
  (`mysql -pX`, `PGPASSWORD=…`, `Authorization:` …) da geçmişe yazılmaz.
- **SFTP:** iki panelli dosya aktarımı (yerel ↔ sunucu); silmeden önce onay sorar, klasörleri
  içindekilerle birlikte siler (bağlantıların hedefine dokunmaz).
- **Port yönlendirme**, **komut parçaları (snippets)**, **bilinen sunucular**, **kayıtlar**.
- **Görünüm:** terminalle birlikte menü ve panellere de uygulanan 22 koyu renk teması, yazı tipi seçimi (bilgisayardaki eş aralıklı fontlar + yerleşik Hack).
- **Yedekleme ve taşıma:** kasanın tamamı (parolalar ve anahtar dosyaları dahil) yedek parolasıyla
  şifreli tek bir dosyaya; klasör Google Drive'da seçilirse her değişiklikten sonra kendiliğinden
  yedeklenir, öbür bilgisayarda "İçe aktar" ile alınır. Ayrıntılar aşağıda.

## İndirme

Hazır `termhub.exe`: [Releases](https://github.com/a1is3n/TermHub/releases) sayfası (Windows 10/11, x64).
Kurulum gerekmez. Exe imzasız olduğu için Windows SmartScreen ilk açılışta uyarabilir:
"Ek bilgi" → "Yine de çalıştır".

## Derleme

Gerekenler: [Rust](https://rustup.rs) 1.95 ve üstü (2024 sürümü; eframe 0.37 bunu istiyor). Windows'ta MSVC araç takımı.

```powershell
cargo build --release
# program: target\release\termhub.exe
cargo test
cargo clippy -- -D warnings
```

GitHub Actions (`.github/workflows/build.yml`) her push'ta Windows'ta clippy, test ve derleme
çalıştırır; `termhub.exe` iş akışının çıktılarına (artifact) eklenir.
`v*` biçiminde bir etiket (ör. `v0.1.0`) push edilince aynı iş akışı GitHub Release'i açar ve
`termhub-<sürüm>-windows-x64.exe` ile `SHA256SUMS.txt` dosyalarını ekler; release notu etiketin mesajından alınır.

`cargo build` (dev profili) de tam optimizasyonla derler, böylece açılan sürüm de hızlıdır.
Uygulama simgesi `assets/` içinde hazır; yeniden çizmek için `python tools/make_icon.py assets`.

Asıl hedef Windows. Kod Linux/macOS'ta da derlenecek şekilde yazıldı (şifre koruması orada
yalnızca Windows'ta DPAPI ile yapılıyor), ama bu platformlarda denenmedi.

## Veriler nerede

Kodla birlikte **hiçbir kişisel veri yok**. Program çalışırken şunları kullanıcının klasörüne yazar:

| Dosya | İçerik |
|---|---|
| `%APPDATA%\TermHub\data.json` | sunucular, anahtarlar, komut parçaları, yönlendirmeler, bilinen sunucular, kayıtlar, ayarlar, son hızlı bağlantılar |
| `%APPDATA%\TermHub\icons\` | kasa başlıklarına ve sunuculara eklenen logolar |
| `%APPDATA%\TermHub\history.txt` | komut geçmişi (silik öneriler için) |

Kayıtlı şifreler ve anahtar şifreleri Windows DPAPI ile (o kullanıcıya bağlı) şifrelenir.
Windows dışında DPAPI yok: orada şifreler `data.json` içinde **şifrelenmeden** (hex) durur.

`data.json` bozuksa program onu silmez: `data.json.bozuk-<tarih>` adıyla kenara alır, boş kasa
ile açılır ve bunu bir uyarıyla söyler. Dosya hiç okunamıyorsa (örneğin izin hatası) o oturumda
hiçbir şey kaydedilmez.

## Yedekleme ve başka bilgisayara taşıma

Kayıtlı parolalar DPAPI ile yalnızca o bilgisayara ve o Windows kullanıcısına bağlı olduğu için
`data.json` başka bir bilgisayara kopyalanınca parolalar açılmaz. Bunun yerine **Ayarlar → Yedekleme**:

1. Bir **yedek parolası** girin (en az 8 karakter). Bu parola bilgisayarda yine DPAPI ile saklanır;
   yedek dosyası yalnızca onunla açılır, unutulursa geri alınamaz.
2. **Yedek klasörü** seçin. "Google Drive'ı bul" düğmesi Google Drive for desktop'ın klasörünü
   (`G:\Drive'ım`, `G:\My Drive` …) bulur ve içinde bir `TermHub` klasörü önerir. OneDrive, USB
   bellek ya da herhangi bir klasör de olur.
3. **Şimdi yedekle** ya da "Her değişiklikten sonra kendiliğinden yedekle" (son değişiklikten 5 sn
   sonra ve program kapanırken; içerik değişmediyse dosya yeniden yazılmaz).
4. Öbür bilgisayarda: **İçe aktar** → `TermHub-kasa.thbak` dosyası + yedek parolası.

Yedekte: sunucular ve parolaları, anahtar dosyalarının **içeriği** ve parolaları, komut parçaları,
port yönlendirmeleri, bilinen sunucular; isteğe bağlı görünüm ayarları. Kayıtlar, komut geçmişi,
son hızlı bağlantılar, logolar ve kısayollar yedeğe girmez.

İçe aktarma birleştirir, hiçbir şey silmez: aynı `kullanıcı@adres:port` sunucusu güncellenir, yeniler
eklenir; anahtar dosyaları `%APPDATA%\TermHub\keys\` altına yazılır. Bilinen bir sunucunun anahtarı
yedektekinden farklıysa bu bilgisayardaki korunur ve söylenir. Öncesinde `data.json`'un bir kopyası
`data.json.ice-aktarma-oncesi-<tarih>` olarak alınır.

Dosya biçimi: JSON başlık + Argon2id (64 MiB, 3 tur) ile yedek parolasından türetilen anahtarla
AES-256-GCM. Başlıkta adres, kullanıcı adı ya da parola görünmez.

## Kod yapısı

| Dosya | Ne yapar |
|---|---|
| `src/main.rs` | Başlangıç, pencere ayarları, `--screenshot` ve `--probe` seçenekleri |
| `src/app/mod.rs` | Uygulama durumu (`App`), sekme/bölme türleri, oturum açma, ana çizim döngüsü ve kısayollar |
| `src/app/topbar.rs` | Sekme çubuğu (sürükleme, yeniden adlandırma, bağlam menüsü), yan menü, hızlı SSH kutusu |
| `src/app/vault.rs` | Kasa ekranları: sunucular ve düzenleyici, anahtarlar, port yönlendirme, komut parçaları, bilinen sunucular, kayıtlar; silme onayı |
| `src/app/settings.rs` | Görünüm ve Ayarlar ekranları, renk/yazı tipi yan paneli |
| `src/app/backup_ui.rs` | Ayarlar'daki Yedekleme kartı, otomatik yedekleme, içe aktarma |
| `src/app/term_tab.rs` | Terminal sekmesi: bölmeler, bağlantı soruları, yeniden bağlan çubuğu |
| `src/app/sftp_tab.rs` | SFTP sekmesi (iki panel) |
| `src/app/rdp_tab.rs` | Uzak Masaüstü sekmesi: giriş formu, oturum görünümünün yeri ve klavye odağı |
| `src/app/shortcuts.rs` | Klavye kısayolları: sayfası, atama ve yakalama |
| `src/app/logos.rs` | Kasa başlıkları, sunucu ve başlık PNG logoları |
| `src/app/layout.rs` | Bölme ağacı (`Layout2`) |
| `src/app/widgets.rs` | Ortak küçük parçalar: düğmeler, kartlar, dosya listesi, parola/anahtar ve onay pencereleri |
| `src/app/screenshot.rs` | `--screenshot` kipi senaryoları |
| `src/term.rs` | Terminal bileşeni: vt100 ekranını çizer, tuşları baytlara çevirir, seçim, kaydırma, geçmiş önerisi |
| `src/session.rs` | SSH (russh) ve yerel kabuk (portable-pty) oturumları, sunucu anahtarı kontrolü, giriş, algoritma listesi (`legacy_friendly`) |
| `src/elevate.rs` | Sekmedeki yönetici terminali: UAC ile başlatılan yardımcı ve onunla konuşulan kanal (named pipe) |
| `src/rdp.rs` | Pencere içindeki Uzak Masaüstü bileşeni (ActiveX, yalnız Windows) |
| `src/sftp.rs` | SFTP oturumu ve dosya işlemleri |
| `src/forward.rs` | Yerel port yönlendirme (direct-tcpip) |
| `src/store.rs` | Kayıtlı veriler (`data.json`), ayarlar, DPAPI şifreleme |
| `src/winsys.rs` | Windows yardımcıları: yerel kabuk listesi, Uzak Masaüstü (.rdp dosyası + kimlik bilgisi) |
| `src/backup.rs` | Kasa yedeği: toplama, şifreleme (Argon2id + AES-256-GCM), birleştirerek içe aktarma, Google Drive klasörünü bulma |
| `src/theme.rs`, `src/schemes.rs` | Arayüz renkleri, terminal temaları, yazı tipleri |
| `build.rs` | Windows programına simge ve sürüm bilgisini gömer |

Arayüz egui ile her karede yeniden çizilir; ağır işler (ağ, kabuk okuma) ayrı iş parçacıklarında
ve tokio üzerinde çalışır, ekranla `Arc<Mutex<Shared>>` üzerinden konuşur.

## Test ve tanılama seçenekleri

- `termhub.exe --screenshot cikti.png` — pencereyi odak almadan (Windows'ta diğer pencerelerin
  arkasında) açar, yaklaşık 120 kare çizer, resmini kaydeder ve kapanır. Bu kipte örnek (demo)
  veriler kullanılır, gerçek `data.json` okunmaz.
  Ek senaryolar ortam değişkenleriyle açılır:
  `TERMHUB_SHOT_LOCAL` (yerel terminal açar; `=cmd.exe` gibi bir değerle o kabuğu), `TERMHUB_SHOT_SPLIT` (2 sağa 1 aşağı bölme),
  `TERMHUB_SHOT_TWO` (iki sekme), `TERMHUB_SHOT_EXIT` (`exit` yazar; `=ctrld` ise Ctrl+D),
  `TERMHUB_SHOT_SCROLL` (300 satır yazıp geri kaydırır), `TERMHUB_SHOT_SEL` (seçim + kaydırma),
  `TERMHUB_SHOT_GHOST` (geçmiş önerisi), `TERMHUB_SHOT_QUICK` (hızlı SSH kutusu; `=user` ise kullanıcı adı sorusu),
  `TERMHUB_SHOT_PANEL`, `TERMHUB_SHOT_SETTINGS`, `TERMHUB_SHOT_CONFIRM` (silme onayı),
  `TERMHUB_SHOT_BACKUP` (Yedekleme kartı), `TERMHUB_SHOT_RDP` (RDP sunucusu ve düzenleyicisi), `TERMHUB_SHOT_NOADMIN` (yönetici olarak çalışsa da normal pencere gibi çizer), `TERMHUB_NO_BOTTOM`.
- `termhub.exe --probe adres [port]` — sunucuya bağlanır, anahtar değişimini yapar, sunucu
  anahtarını gösterir ve şifre adımında durur (şifre göndermez). Algoritma uyumluluğunu denemek için.

## Lisans

[MIT](LICENSE)
