<p align="center"><img src="assets/logo-wordmark.svg" alt="Sözlük" width="520"></p>

# Sözlük (tdk-sozluk-rs)

> [!IMPORTANT]
> **Bu program neden var?**
>
> Türk Dil Kurumunun Güncel Türkçe Sözlük'ü, Türkçenin başvuru kaynağıdır; ama sitesi bu işi
> göremiyor. sozluk.gov.tr sık sık yanıt vermiyor, verdiğinde de bir sözcük için yarım dakika
> bekletebiliyor. Alt yazı çevirirken, yazarken ya da bir sözcüğün doğru yazılışına bakmak
> isterken bu, işi durdurur. Bir dilin resmî sözlüğü, ona en çok ihtiyaç duyulduğu anda
> erişilemez olmamalı.
>
> Sözlük bu yüzden yazıldı. Bütün maddeleri bilgisayarınızda tutar; TDK'nin sitesi çökse de
> sözcük aramak, satır denetlemek ve eş anlamlılara bakmak kesintisiz sürer. Maddeler TDK'nin
> kendi yanıtlarından alınır ve her gün güncellenir; sözlüğün içeriği değiştirilmez. TDK'nin
> öbür on üç sözlüğü de, atasözlerinden kişi adlarına, aynı biçimde maddelerin altında durur.
>
> Sözlük bağımsız bir programdır; Türk Dil Kurumu ile bir bağı yoktur, kurum tarafından
> desteklenmez ya da onaylanmaz. Maddelerin bütün hakları Türk Dil Kurumuna aittir.

TDK Güncel Türkçe Sözlük'ün masaüstü istemcisi: sözcük arayın, alt yazı satırlarını sözlüğe göre
denetleyin, bir maddenin eskiden nasıl yazıldığını görün. Çevrim dışı çalışır; 97.483 maddenin
listesi programın içindedir, tam maddeler ise indirilir ve kendiliğinden güncel kalır. TDK'nin
listeye sonradan eklediği maddeler indirilen sözlükten alınır.

Bu depo uygulamanın kendisini (Rust), Windows kurulum paketini, Linux AppImage ve macOS DMG
paketlemesini ve geçmiş arşivini üreten `tools/build-history.py` betiğini içerir. Arayüz
[markdown-shared-rs](https://github.com/Kaan88/markdown-shared-rs) ile çizilir (`1641f1e`
sürümüne sabit); bu yüzden mdview ve mdedit gibi görünür ve devinir. Arayüz öntanımlı olarak
Türkçedir; İngilizceye Ayarlar sekmesinden tek tıkla geçilir.

![Geniş görünümde bir madde: solda sabitlenenler ve son bakılanlar, ortada madde, sağda alt yazı araçları](docs/screenshots/tam-gorunum.png)

## İçindekiler

- [Kurulum](#kurulum)
- [Neler yapar](#neler-yapar)
- [Nasıl çalışır](#nasıl-çalışır)
- [Görünüm](#görünüm)
- [Tuşlar ve fare](#tuşlar-ve-fare)
- [Renkler, simge, derleme](#renkler)

## Kurulum

| Sistem | Nasıl |
|---|---|
| Windows 10 1809 ve sonrası | [Sürümler](https://github.com/Kaan88/tdk-sozluk-rs/releases/latest) sayfasından `Sozluk-Setup-<sürüm>.exe`: kullanıcıya kurulur, yönetici izni istemez. Sonraki sürümleri Sözlük kendisi kurar ([güncelleme](#windows-ve-linux-güncelleme)); [mdhub](https://github.com/Kaan88/mdhub) da sunar. |
| Linux | Aynı sayfadan `Sozluk-<sürüm>-x86_64.AppImage`; çalıştırılabilir yapıp açın. Açıldığında kendini simgesiyle uygulama menüsüne ekler (`~/.local/share/applications/sozluk.desktop`; AppImage taşınırsa bir sonraki açılışta yeni yerini yazar). Sonraki sürümleri Sözlük kendisi kurar ([güncelleme](#windows-ve-linux-güncelleme)). |
| macOS | Aynı sayfadan `Sozluk-<sürüm>.dmg`; Sözlük'ü **Uygulamalar** klasörüne sürükleyin. Paket noter onaylı değildir ([ilk açılış](#macos-ilk-açılış-ve-güncelleme)). Sonraki sürümleri Sözlük kendisi kurar. |

Linux ve macOS paketlerinde nelerin denenmediği [TODO.md](TODO.md) dosyasında yazar.

### macOS: ilk açılış ve güncelleme

**İlk açılış.** Paket yalnızca "ad-hoc" imzalıdır ve Apple'ın noter onayından geçmemiştir; bu
yüzden macOS onu ilk açışta engeller. macOS 15'ten beri sağ tıklayıp **Aç** demek bu engeli
aşmıyor: Sözlük'ü bir kez açmayı deneyin, uyarıyı kapatın, ardından **Sistem Ayarları →
Gizlilik ve Güvenlik** bölümünde aşağı inip Sözlük için **Yine de Aç** düğmesine basın.
Terminalden de olur: `xattr -dr com.apple.quarantine /Applications/Sözlük.app`.

**Güncelleme.** macOS'ta Sözlük kendini günceller. Her açılışta GitHub'daki son sürüme bakar;
**Ayarlar → Uygulama güncellemesi** bölümünde bu **"Açılışta yeni sürümü denetle"** anahtarıyla
kapatılır, **"Güncellemeleri denetle"** düğmesi de elle bakar. Yeni sürüm varsa **Güncelle** onu
indirir; boyutunu, SHA-256 sağlamasını, imzasının bütünlüğünü ve uygulama kimliğini denetler,
eskisinin yerine koyar ve Sözlük'ü yeniden başlatır. Bir şey ters giderse eski sürüm olduğu gibi
kalır. Bunun için Sözlük'ün Uygulamalar klasöründe (ya da yazabildiğiniz başka bir klasörde)
durması gerekir: disk görüntüsünün içinden ya da taşınmadan indirildiği yerden açılan kopya
güncellenemez ve bunu söyler. İmza ad-hoc olduğu için indirilenin kaynağının tek güvencesi,
HTTPS ile gelen bildirim dosyasındaki sağlama değeridir.

**v0.6.1 ve önceki sürümlerde güncelleyici yoktur:** güncelleyicisi olan ilk sürümü bir kez
`.dmg` ile elle kurmanız gerekir. Güncellenmiş kopyanın gerçek bir Mac'te nasıl açıldığı henüz
denenmedi ([TODO.md](TODO.md)).

### Windows ve Linux: güncelleme

Kurulum paketiyle kurulan Windows kopyası ve AppImage de kendini günceller; anahtar ve düğmeler
macOS'takilerle aynıdır (**Ayarlar**). Yeni sürüm varsa **Güncelle** onu indirir, boyutunu ve
HTTPS ile gelen bildirim dosyasındaki (`sozluk-update.txt`) SHA-256 sağlamasını denetler:

- **Windows**'ta indirilen şey kurulum paketidir. Sözlük kapanır, paket sessizce çalışır, Sözlük
  kapanınca eskisinin üstüne kurar ve Sözlük'ü yeniden açar. Yönetici izni istemez. Kurulum
  tamamlanmazsa eski sürüm açılır ve Ayarlar'da bunu, günlük dosyasının yeriyle birlikte söyler.
  Kurulum paketi olmadan, elle bir klasöre kopyalanmış `sozluk.exe` kendini güncelleyemez.
- **Linux**'ta yeni AppImage eskisinin yanına indirilir, çalıştırılabilir yapılır ve tek adımda
  eskisinin yerine konur; Sözlük yeniden açılır. AppImage'ın bulunduğu klasöre yazılamıyorsa ya da
  çalışan dosya doğrulanamıyorsa güncelleme yapılmaz; Ayarlar bunu söyler ve indirme sayfasına
  bir düğme verir.

Bir şey ters giderse eski sürüm olduğu gibi kalır. `cargo` ile derlenip `target` klasöründen
çalışan kopya ve `--demo` güncelleme önermez. Bu güncelleyici, bildirim dosyasını yayımlayan
ilk sürümden sonraki sürümleri getirir.

## Neler yapar

### Ara

Arama kutusuna yazın; eşleşmeler yazdıkça listelenir. Türkçe harfler olmadan yazmak da olur:
`kagit` yazınca `kâğıt` bulunur. Yukarı/Aşağı ile seçilir, Enter ile açılır.

![Arama sonuçları: «kagit» yazınca kâğıt bulunur](docs/screenshots/arama-sonuclari.png)

Tam madde anlamları sözcük türleriyle, ilk örneği ve yazarını, kökeni, birleşik sözcükleri ve
deyimleri gösterir. TDK'nin özel ad olarak işaretlediği maddelerde "isim" yerine "özel isim"
yazılır. Göndermeler (`► nişanlı`) tıklanınca hedefini açar. Yazım farkları
(`yeraltı` / `yer altı`, `hala` / `hâlâ`) sayfanın üstünde "TDK'de ayrıca" satırıyla ve
yan bölmede "TDK'deki öteki yazımlar" ile gösterilir. Başlıkta sabitleme yıldızı ve kopyalama
düğmesi bulunur; Geri ve İleri düğmeleri açılan maddeler arasında gezdirir.

### TDK'nin öbür sözlükleri

Güncel Türkçe Sözlük'ün yanında TDK'nin ozel.sozluk.gov.tr'deki on üç sözlüğü: Atasözleri ve
Deyimler, Kişi Adları, Derleme, Yeni Derleme, Tarama, Eren Türk Dilinin Etimolojik Sözlüğü, Köken
Bilgisi, Karşılaştırmalı Türk Lehçeleri, Bilim ve Sanat Terimleri, Osmanlıca, Türkçede Batı Kökenli
Kelimeler Sözlüğü, TDK Lehçe Sözlükleri ve TDK Tarihî Sözlükler. Son ikisi birkaç sözlüğü bir
arada sunar; her maddenin üstünde geldiği sözlüğün adı yazar (örneğin Türkçe-Tatarca Sözlük,
Lügat-i Naci).

**Ayarlar → TDK'nin öbür sözlükleri → İndir ve maddelerin altında göster** öntanımlı olarak
kapalıdır; kapalıyken ne bir şey indirilir ne de Ara sayfası değişir. Açınca `ozel.sqlite`
indirilir ve günde bir kez denetlenir.

**Ne hazır, ne yolda:**

- **Atasözleri ve Deyimler** (13.603 söz) ile **Kişi Adları** (10.686 ad) dosyayla birlikte gelir;
  ilk günden çevrim dışı çalışır. Ayarlar kartındaki **Hazır** satırı bunları gösterir.
- Öbür on bir sözlük, sunucu TDK'ye sözcük sözcük sorup doldurdukça dosyaya girer. TDK istekleri
  yavaşlattığı için bu aylar sürer (on üç sözlüğün hepsi için yaklaşık altı ay); **TDK'den alınan
  söz** satırı ne kadarının geldiğini gösterir. O zamana kadar bu sözlüklerin çoğu yanıtı canlı
  sorgudan gelir.
- Dosyada henüz olmayan bir söz, siz baktığınızda TDK'ye bir kez sorulur ve bu bilgisayarda
  saklanır. TDK'nin bu yanıtları yarım dakikayı bulabilir; TDK yanıt vermezse
  **ozel.sozluk.gov.tr'de aç** bağlantısı çıkar.

**Ara** sayfasında, Birleşik sözcükler ve Değişiklikler'in ardından, sonuç veren sözlükler
sayılarıyla sıralanır. Satırlar başta kapalıdır; oklarına tıklayınca açılır. Aranan söz Güncel
Türkçe Sözlük'te yoksa (örneğin **sakla samanı, gelir zamanı** gibi bir atasözü) sayfanın başında
“Bu söz Güncel Türkçe Sözlük'te yok” notu çıkar ve sonuç veren satırlar açık gelir. Eski
derlemeden gelenler **Eski TDK verisi** diye işaretlenir. TDK'ye o an ulaşılamıyorsa bu, tek
satırlık “TDK'ye şu an ulaşılamıyor.” notuyla söylenir; dosyadaki sonuçlar yine görünür.

Arama kutusunun sağındaki **Tümü** düğmesiyle (ya da kutudayken **Alt+↓**) yalnızca Güncel Türkçe
Sözlük'ü, yalnızca öbür sözlükleri veya tek bir sözlüğü seçin. Oklarla gezinip Enter'a basın;
Esc menüyü kapatır. **Öbür sözlükler** görünümünde sözlükler açık ve ayrı bölümlerdir. Tek sözlük
görünümünde, örneğin, atasözleri ve deyimler ayrı başlıklar altında toplanır. Daraltılmış arama,
**Son bakılanlar**'a `kalem · ADS` biçiminde eklenir. **✕** veya **Tümünde ara** kapsamı kaldırır;
uygulama yeniden açıldığında kapsam yine **Tümü**'dür.

**Tümü** ve **Öbür sözlükler** önerilerinde `ozel_words`, yani dosyadaki TDK ortak sözcük listesi
de kullanılır. Arap harfli sözcükler önerilmez. Bu listede hangi sözcüğün hangi sözlüğe ait olduğu
yazmadığı için tek sözlük kapsamında yalnızca o sözlükte bulunduğu bilinen başlıklar önerilir.
Öneriyi tıklamak veya oklarla seçip Enter'a basmak onu açar. Tek sözlükte veya **Öbür sözlükler**
kapsamında öneri seçmeden Enter'a basmak yazılan sözü arar. Ayarlar'da hangi sözlüklerin
gösterileceğini seçebilirsiniz; Osmanlıca başta gizlidir. 0.12.0'da gelen üç sözlük (Batı
Kökenli Kelimeler, Lehçe Sözlükleri, Tarihî Sözlükler), önceden on sözlüğün hepsini gösteren
kurulumlarda kendiliğinden açılır; başka bir seçim yapmış olanlar onları Ayarlar'dan açabilir. Aynı kartta **Hazır** satırı dosyayla
gelen atasözü ve ad sayılarını, **TDK'den alınan söz** satırı sunucunun TDK'den aldığı ve toplam
söz sayılarını gösterir. İndirme sırasında ilerleme
çubuğu indirilen baytları gösterir. **Şimdi denetle** yalnızca bu dosyayı denetler. **Dosyayı sil**,
özellik kapalıyken de `ozel.sqlite` ve ona ait indirme dosyalarını temizler; başka bir sözlüğü
ya da saklanan canlı yanıtları silmez.

İstenen söz önce indirilen dosyada, başlıkta göründüğü yazımla aranır. Dosyada “bulunamadı” kaydı
varsa o sözlük için hiçbir şey gösterilmez ve TDK'ye tekrar sorulmaz. Kayıt yoksa Atasözleri ve
Deyimler ya da Kişi Adları'nın eski derlemesine bakılır: Türkçe küçük harfe indirgenen ve düzeltme
işaretleri katlanan sorgu, `search_text` alanındaki tam sözcüklerle karşılaştırılır; anlamlar
aranmaz. Bu tam sözcük kuralı yalnızca eski derleme için geçerlidir; indirilen ve canlı TDK
yanıtlarındaki kayıtlar ayıklanmaz. Sonra saklanan canlı yanıtlara bakılır. Canlı sorgu Türkçe
küçük harfle gider, yanıt başlıktaki yazımla saklanır. Boş canlı yanıtlar bir gün, öteki canlı
yanıtlar yenileriyle değiştirilene kadar saklanır. TDK yanıt vermezse **ozel.sozluk.gov.tr'de aç**
bağlantısı çıkar.
Anahtar kapalıyken bu özelliğin hiçbir isteği yapılmaz.

### Dar ve geniş görünüm

**Dar** görünüm, alt yazı düzenleyicisinin yanında durmak için 420 × 660'lık bir penceredir
(başlık çubuğundaki raptiyeyle "hep üstte" yapılabilir). **Geniş** görünüm üç bölmelidir: solda
sabitlenenler ve son bakılanlar, ortada madde, sağda alt yazı araçları.

![Dar görünümde bir madde](docs/screenshots/kompakt-madde.png)

Görünüm düğmesi ya da Ctrl+M ile değişir. Pencere en son bırakıldığı yerde açılır; geniş görünüm
boyutunu da hatırlar.

### Alt yazı için yan bölme

Geniş görünümde sağdaki bölme, açık sözcüğün anlamlarında TDK'nin verdiği **eş anlamlıları**
harf sayıları ve açık sözcüğe göre farklarıyla listeler (CPS kısaltması için), sözcüğün öteki
yazımlarını gösterir ve "Kopyala" düğmesi sunar. Dar görünümde eş anlamlılar maddenin altında
düğmeler olarak çıkar.

![Yan bölmede «hala» için eş anlamlılar ve öteki yazım «hâlâ»](docs/screenshots/yan-panel-hala.png)

### Denetle

Bir satır yazın, yapıştırın, kopyalayın ya da bir `.srt` (ya da metin) dosyasını pencereye
bırakın (1 MB'tan büyük dosyalar okunmaz). Her sözcük, kökü de dahil sözlükte aranır
(`kâğıdı` → `kâğıt`, `görünüyordu` → `görünmek`). Sonuç, satırların altında bulgular olarak
listelenir:

- TDK yazımları tek tıkla düzeltilir; **"Düzelt (2) ve kopyala"** hepsini düzeltip sonucu
  panoya koyar (Ctrl+Enter).
- İki biçimi de sözlükte olan çiftler ("hala mı, hâlâ mı?") iki anlamıyla birlikte size
  bırakılır: **"Bunu yaz"** ya da **"Böyle kalsın"**.
- Konuşma dilindeki yazımlar da yakalanır: `burda` → `burada`, `yapıyosun` → `yapıyorsun`,
  `gelicem` → `geleceğim`, `napıyorsun` → `ne yapıyorsun`.
- Ek almamış fiil kökleri (`Şunu sök.`) emir olarak doğru sayılır.
- Bilinmeyen sözcükler tıklanınca bundan sonrası için özel ad sayılır. Kayıtlı özel adlar
  **Ayarlar → Özel adlar** bölümünde listelenir; oradan eklenir, düzeltilir ya da silinir.
- **"Kopyaladığımı denetle"** açıkken panoya kopyaladığınız metin kendiliğinden denetlenir
  (Ctrl+Shift+V panodakini bir kez denetler).
- Windows'ta **Ctrl+Alt+K** (Ayarlar'da açılır) herhangi bir uygulamada seçili sözcüğü arar,
  daha uzun bir seçimi denetler. Seçim kopyalanıp okunur, pano sonra eski hâline döner: metin,
  biçimli metin, resim ve dosyalar korunur (`Ankara'da` gibi kesme işaretli eklerin eki atılır).
  Konsol ve terminal pencerelerinde çalışan komutu durdurmamak için kopyalamaz, yalnızca
  Sözlük'ü öne getirir.

![Denetle sekmesi: üç bulgu, düzeltme düğmeleri ve «Kopyaladığımı denetle» anahtarı](docs/screenshots/denetle-tam.png)

Dar görünümde aynı sekme:

![Denetle sekmesi dar görünümde](docs/screenshots/denetle.png)

### Sabitlenen ve son bakılan

Yıldıza ya da Ctrl+D'ye basarak bir sözcüğü sabitleyin. Sabitlenenler ve son bakılan sözcükler
(en çok 50) kapatıp açınca da kalır; **Sabitlenen** sekmesi onları ilk anlamlarıyla listeler.

![Sabitlenen sekmesi](docs/screenshots/sabitlenen.png)

### Anlamdan: anlatarak sözcük bulma

"Anlamdan" sekmesinde üstteki kutuya aklınıza gelmeyen sözcüğü anlatın ("açık yerde duyulan
korku"); anlamı buna uyan maddeler sıralanır. Arama kutusuna yazılmış bir anlatım sekmeye geçince
orada aranır; bir sonuca tıklamak ya da Enter onu açar. Sözcük türüyle (isim, sıfat,
fiil, zarf, özel isim) daraltılabilir. Yalnızca başka bir sözcüğe gönderen maddeler
(`agorafobi` → `alan korkusu`) gönderdikleri sözcüğün yanında görünür. Arama çevrim dışı
sözlükten yapılır: sekme ilk açıldığında ve sözlük her değiştiğinde Sözlük anlamların dizinini
(`reverse.sqlite`, veri klasöründe) bir kez kurar (tam sözlükte birkaç saniye).

![Anlamdan sekmesi: «kitap okumayı çok seven kişi» için sonuçlar](docs/screenshots/anlamdan.png)

**Model olmadan** anlattığınız sözcükler anlamlarda aranır; sözcükler ilk beş harfleriyle, Türkçe
harfler sadeleşerek eşleşir (`kemiklerin` → `kemik`).

**Anlam modeliyle** başka sözcüklerle anlatılanlar da bulunur. Model **Ayarlar → Anlam
modeli**'nden indirilir, istenince silinir; kendiliğinden hiçbir şey indirilmez. Model bu bilgisayarda
çalışır, yazdıklarınız bir yere gönderilmez. 55 gündelik anlatımla yapılan denemede doğru sözcük ilk
on sonuçta şu kadar kez çıktı (ayrıntılar:
[docs/REVERSE-SEARCH-PLAN.md](docs/REVERSE-SEARCH-PLAN.md)):

| Arama | İlk onda | İndirme (Windows) | Diskte |
|---|---|---|---|
| Sözcüklerle | 20 / 55 | yok | yok |
| Modelle | 36 / 55 | 110 MB | 154 MB |

Linux ve macOS'ta indirme yaklaşık 6 MB daha büyüktür. Intel işlemcili Mac'lerde model çalışmaz;
Apple silikonlu olanlarda macOS 14 ya da daha yenisi gerekir.
Windows'ta Microsoft Visual C++ 2015-2022 x64 çalışma zamanının güncel bir sürümü gerekir; yoksa
sekme bunu söyler ve sözcüklerle arar. Model sekme açılınca yüklenir ve 250-300 MB
bellek kullanır; üç dakika kullanılmayınca ya da
pencere gizlenince bellekten çıkar. Dosyalar bu deponun `anlamdan-1` sürümündedir;
`tools/build-reverse-model.py` yapar, program yalnızca içine yazılı SHA-256 sağlamasına uyanı kabul
eder. Kullanılanlar: [multilingual-e5](https://huggingface.co/intfloat/multilingual-e5-base) ve
[ONNX Runtime](https://github.com/microsoft/onnxruntime), ikisi de MIT
([bildirimler](docs/ANLAMDAN-LICENSES.md)).

### Çevrim dışı sözlük ve günlük denetim

Tam maddeler sunucudan Sözlük'ün kendisi tarafından indirilir: TDK'nin yeni arayüzünün yanıtları
(`gtsy.sqlite`, `/gts-yeni`). Eski arayüzün dosyası (`gts.sqlite`, `/gts`) artık yayımlanmaz ve
okunmaz; eski bir sürümden kalmışsa açılışta silinir. Ayarlar
sekmesinde indirilen madde sayısı, bulunanlar ve bulunamayanlar görünür; **"Günde bir kez denetle,
yenisi varsa indir"** anahtarı ve **"Şimdi denetle"** düğmesi vardır. Ayrıntılar
[Nasıl çalışır](#nasıl-çalışır) bölümünde.

![Ayarlar sekmesi: görünüm, tam maddeler ve çevrim dışı sözlük](docs/screenshots/ayarlar.png)

### `/gts-yeni` ile gelenler

- **Anlamlar söz türüne göre gruplanır** (isim, sıfat…): tür bir başlık olur, anlam satırlarında
  yinelenmez. Numaralar maddede baştan sona sürer. TDK'nin kaldırdığı bir maddenin son hâli
  (`replaced.sqlite`) eski biçimdedir; onda gruplar yoktur, madde eskisi gibi görünür.
- **TDK'nin kendi eş ve karşıt anlamlıları** anlamın altında "Eş anlamlı: …" ve "Karşıt anlamlı: …"
  satırlarıdır. İkisi de yan bölmedeki **"Alt yazı için"** kutusuna girer: eş anlamlılar, anlam
  metinlerinden çıkarılanlarla birlikte üstte; karşıt anlamlılar bir çizginin altında, "Karşıt
  anlamlılar (TDK)" başlığıyla ve "karşıt" yazısıyla, eş anlamlılardan ayrı durur. Dar görünümde
  ikinci bir sıra olarak maddenin altına gelir.
- Yalnızca bir başka sözcüğe gönderen anlam (`anlamReferans`) eskisi gibi `→ sözcük` olarak
  görünür ve tıklanır; birden çok hedef yan yana sıralanır.
- **Birleşik sözcükler** ve **atasözleri ve deyimler** (`birlesikKelimeler`, `atasozleri`) eskisi
  gibi tıklanır. Köken, `lisan` ve `lisanKoken`'in birleşimidir (`Arapça ḳalem`).
- **Heceleme** ve **fonemik** yazılış, TDK verdiyse, başlığın altındaki satırda ("isim · 9 anlam ·
  ka-lem · 5 harf") görünür. `ozelMi` olan bir maddenin türü "özel isim" yazılır.

### Söyleniş

GTS maddelerinde başlığın yanında (birden çok madde varsa her maddenin adının yanında) küçük bir
**hoparlör** düğmesi vardır; kopyala düğmesinin boyunda ve renginde, üzerine gelince aynı vurguyla.
Tıklayınca TDK'nin sesi (`https://api.sozluk.gov.tr/ses/<seskod>.wav`) indirilir ve çalınır; dosya
`.wav` adını taşısa da MP3'tür, bu yüzden türü baytlarına bakılarak anlaşılır. `seskod` `gtsy.sqlite`'ten ya
da canlı bir `/gts-yeni` yanıtından gelir; TDK vermemişse düğme gösterilmez. Eski biçimdeki
maddelerin (`replaced.sqlite`'in, kaldırıldı notunun altında gösterilenler) `seskod`'u yoktur, bu
yüzden onlarda düğme yoktur ve ses için hiçbir istek yapılmaz.
Öbür sözlükler maddelerindeki eski üçgen de aynı hoparlörle değişti.

### Eksik maddeyi sozluk.gov.tr'ye sorma

İndirilmemiş bir madde (iki dosyada da olmayan) istenirse Sözlük `api.sozluk.gov.tr/gts-yeni`'ye
teker teker sorar ve yanıtı yeni biçimde saklar (boş liste `[]` "TDK'de yok" demektir; eski `/gts`
yanıtları `live-cache.sqlite`'ta çalışmaya devam eder; istek sitenin kendi başlıklarını taşır)
(Ayarlar'daki **"Eksik madde için sozluk.gov.tr'ye sor"** anahtarıyla kapatılır). Sorgu Türkçe
küçük harfle gider (`Buzul Çağı` → `buzul çağı`). 429 (hız sınırı) yanıtı canlı aramaları 90 sn
durdurur. Anahtar kapalıyken sayfa, maddenin indirilmediğini ve sorulmadığını söyler.

### Geçmiş notları: "Değişiklikler" kutusu

Bir maddenin altındaki **Değişiklikler** kutusu, 2007, 2019, 2023 ve 2024 sözlük kopyalarını
karşılaştırır. Bir anlamın eski ve yeni karşılıkları sıraya göre değil, metinleri karşılaştırılarak
eşleştirilir. Örneğin: "1. anlam 2007–2019 arasında yeniden yazıldı." Eşleştirme kesin değilse
"3. anlam 2007–2019 arasında eklendi ya da baştan yazıldı" der; tahminî bir eski metin göstermez.
Artık bulunmayan bir anlam için "2007 baskısındaki bir anlam bugün yok: …" der, ne zaman
çıkarıldığını varsaymaz. Wayback sayfaları yalnızca görülen bir metinle tarih aralığını daraltabilir;
sayfada bulunmayan bir anlam, yok sayılmaz. Kutuda en çok dört satır görünür;
sığmayanlar "…ve N değişiklik daha" diye sayılır. Notlar Ayarlar'daki **"Geçmiş notları"**
anahtarıyla kapatılır; geçmiş dosyası yoksa hiç not gösterilmez.

"Yeniden yazıldı" satırlarının sonunda küçük bir ok vardır: **tıklayınca eski söylenişi** satırın
altında, alıntı gibi bir çizginin yanında gösterir; yeniden tıklayınca kapanır. Fareyle
üzerine gelince satır hafifçe aydınlanır. Hiçbir şey kendiliğinden açılmaz; açık satırlar
başka bir sözcüğe geçince kapanır.

![Kapalı bir «yeniden yazıldı» satırı](docs/screenshots/degisiklikler-kapali.png)

![Açılmış satır: 2007'deki eski söylenişi gösterir](docs/screenshots/degisiklikler-acik.png)

### Eski yazım çubuğu

TDK'nin artık yazmadığı bir biçimi (`yeşilbiber`) arayınca Sözlük, eski yazımın görüldüğü baskıyı,
bugünkü yazımı ve değişikliğin bilinen son sınırını söyler: "2019 baskısında “yeşilbiber” diye
yazılıyordu; en geç 2023'te değişti." **Aç** ile yenisine geçilir.

![«yeşilbiber» için eski yazım çubuğu](docs/screenshots/eski-yazim.png)

### TDK'de artık olmayan maddeler

Sunucunun, TDK'nin değiştirdiğini ya da kaldırdığını gördüğü maddeler (`replaced.sqlite`),
kaldırılmışsa "TDK'de artık yok. Son görülme: …; kaldırılma: …." uyarısıyla ve sunucunun son
gördüğü haliyle gösterilir. Değiştirilen maddelerin eski hali "Değişiklikler" notlarında en
yeni sürüm olarak sayılır.

### Sistem tepsisi

Windows, Linux ve macOS'ta Ayarlar'da iki anahtar vardır (ikisi de öntanımlı olarak kapalıdır):
**"Kapatınca tepsiye gönder"** ve **"Küçültünce tepsiye gönder"**. Simgeye tıklamak pencereyi geri getirir ya da gizler; simgenin
menüsünde Göster/Gizle ve Çık vardır. Tepsi kurulamazsa (ya da sistem desteklemiyorsa) anahtarlar
soluk görünür ve kapat/küçült her zamanki gibi çalışır. Kurulamayan tepsi, istendiği sürece
gittikçe seyrek (2 sn'den başlayıp dakikada bire dek) yeniden denenir: oturum açılırken Linux'ta
tepsi Sözlük'ten sonra gelebilir. Tepsi gelince anahtarlar kendiliğinden çalışır olur.

macOS'ta simge menü çubuğundadır: tek renkli bir kitaptır ve menü çubuğunun rengini alır.
Simgeye tıklamak pencereyi getirir ya da gizler; menü sağ tıkla (iki parmakla ya da
Control-tıkla) açılır. Tepsideki pencere, Dock simgesine tıklamakla, Finder'dan ya da
`open -a` ile uygulamayı yeniden açmakla da geri gelir. ⌘Q ve uygulama menüsündeki Çık her
zaman çıkar. Gerçek bir Mac'te denenmemiştir (bkz. [TODO.md](TODO.md)).

Tepsi bölümündeki **"Oturum açılınca başlat"** anahtarı (öntanımlı olarak kapalı) Sözlük'ü
oturum açılınca `--tray` ile başlatır: pencere açılmaz, Sözlük tepside bekler. Tepsi yoksa ya da
pencere gizlenemiyorsa (Wayland) pencere her zamanki gibi açılır. Anahtar sistemin kaydını
gösterir (Windows'ta `Run` değeri, macOS'ta LaunchAgent, Linux'ta XDG autostart girdisi): kayıt
Görev Yöneticisi'nde, Giriş Öğeleri'nde ya da masaüstünün kendi listesinde kapatılmışsa anahtar
kapalı görünür ve altında bunu söyleyen bir satır çıkar; anahtarı açmak kaydı yeniden açar.
Başka bir Sözlük kopyasının kaydı varsa ilk tıklama onun yolunu gösterip sorar ("Başka bir kopya
kayıtlı: … Yerine koymak için yeniden tıklayın."); kayıt ancak ikinci tıklamada değişir. Kayıt bir
yan iş parçacığında okunup yazılır; o sırada anahtar son bilinen durumu gösterir. Olmayan bir
açma ya da kapama, anahtarın altında uyarı renginde söylenir.
macOS'ta yalnızca Uygulamalar klasöründeki `Sözlük.app` ile çalışır. Gerçek bir oturum açılışında
denenmemiştir (bkz. [TODO.md](TODO.md)).

Pencere simge durumundayken ya da tepsideyken Sözlük çizim tamponlarını ve veritabanı
önbelleklerini geri verir; pencere dönünce yeniden kurar. Bellekteki kazanç yalnızca Windows'ta
ölçülmüştür.

### Tek pencere

Sözlük tek kopya çalışır. Açıkken yeniden başlatmak ikinci bir pencere açmaz: açık pencere,
tepside gizli ya da simge durumunda olsa da, öne gelir ve yeni komutun seçeneklerini uygular.

```sh
sozluk --word kalem        # açık pencere "kalem" maddesini gösterir
```

| Seçenek | Açık pencerede |
|---|---|
| (yok) | Yalnızca öne gelir. |
| `--word W` | Ara sekmesinde W maddesini açar (Geri önceki maddeye döner). |
| `--search Q` | Ara sekmesinde Q için eşleşmeleri listeler. |
| `--reverse ANLATIM` | Anlamdan sekmesinde bu anlatıma uyan sözcükleri listeler. |
| `--check METİN` | Metni denetler; başka bir sayfa istenmemişse Denetle sekmesini gösterir. |
| `--tab lookup\|check\|pinned\|reverse\|settings` | O sekmeye geçer. |
| `--theme`, `--lang`, `--full`, `--compact` | Ayarı değiştirir; açılıştaki gibi, sonraki kayıtta kalıcı olur. |

`--demo` açılışları ayrı sayılır: bir demo penceresi olağan Sözlük'e hiçbir şey devretmez, ondan
da almaz (`--demo` ve `--demo-switch` devredilen komutta okunmaz). Çöken ya da zorla kapatılan bir
Sözlük sonraki açılışı engellemez. Açık pencereye ulaşılamazsa (yanıt vermiyorsa ya da yönetici
olarak çalışıyorsa) yeni bir pencere açılır. Linux'ta Wayland bir pencerenin kendini öne
getirmesine izin vermez: seçenekler uygulanır, pencere yalnızca dikkat ister.

Kullanıcı başına bir Sözlük vardır. Tek kopya kilidi, pencere sınıfı (Wayland uygulama kimliği) ve
uygulama menüsündeki `sozluk.desktop` aynı sabit `sozluk` adını kullanır; ayrı bir beta ya da deneme
kanalı yoktur. Bu yüzden iki farklı Sözlük (ör. iki AppImage ya da AppImage ile kendi derlemeniz)
aynı kullanıcıda yan yana açılmaz: ikincisi komutunu açık olana devreder. Menüdeki kayıt da en son
açılan AppImage'ı gösterir.

### Tema ve arka plan

![Koyu temada geniş görünüm](docs/screenshots/koyu-tam-gorunum.png)

Tema Sistem, Açık (öntanımlı) ya da Koyu'dur; Ctrl+T ile sıradaki seçilir. Sistem seçiliyken
Windows'un kendi ayarı anında izlenir. Windows 11'de **Mica** ve **Akrilik** arka planı
başlık satırının, çubukların ve yan bölmelerin arkasına konur (Ctrl+B ya da Ayarlar); okuma
alanı düz kalır.

![Ayarlar sekmesi koyu temada](docs/screenshots/ayarlar-koyu.png)

### Metin kutularında düzenleme

Arama ve denetleme kutularında fareyle sürükleyerek seçilir, çift tıkla sözcük, üç tıkla tümü
seçilir; sağ tık **Kes, Kopyala, Yapıştır, Tümünü seç** menüsünü açar (Türkçe).

![Arama kutusunda sağ tık menüsü](docs/screenshots/duzenleme-menusu.png)

## Nasıl çalışır

### Parçalar ve kim ne yapar

- **Bu depo** ([Kaan88/tdk-sozluk-rs](https://github.com/Kaan88/tdk-sozluk-rs)): uygulama,
  Windows kurulum paketi (`installer/sozluk.iss`), Linux AppImage ve macOS DMG paketlemesi ile
  güncellemelerin bildirim dosyaları (macOS zip'i ile `sozluk-update-macos.txt`, Windows ve Linux için `sozluk-update.txt`; `.github/workflows/package.yml`) ve geçmiş arşivini üreten `tools/build-history.py`. Arşivin
  dosya biçimi bu depoya aittir.
- **Tarama deposu** (`kaan/tdk-gts-crawl`, yazarın kendi Forgejo sunucusunda; özel
  `Kaan88/tdk-gts-crawl` GitHub deposuna yansıtılır): sözlüğü güncel tutan taramayı ve sunucuyu
  çalıştırır. Sunucu tarafının ayrıntıları o deponun README'sindedir; burada tekrarlanmaz.
  GitHub'daki yansısı özel olduğu için herkese açık bir bağlantısı yoktur.
- **Sunucu** (`https://sozluk.kweb.ovh`): yalnızca bu uygulamaya yanıt verir (istekler
  `Sozluk/<sürüm>` adıyla gelir) ve yaklaşık altı saatte bir yeni görüntü yayımlar.

### Sunucudan neler inip ne zaman

Dört dosya vardır; hepsi isteğe bağlıdır ve uygulama onları **yalnızca okur**:

| Dosya | İçeriği |
|---|---|
| `gtsy.sqlite` | TDK'nin güncel sözlüğü, yeni arayüzün (`/gts-yeni`) biçiminde; herkese, öbür anahtardan bağımsız indirilir. `status.json`'daki `gtsy.complete` sunucudaki taramanın bitip bitmediğini söyler; uygulama ona bakmaz, yayımlanan dosyayı indirir. |
| `replaced.sqlite` | TDK'nin 2026-11-28'den beri değiştirdiği ya da kaldırdığı maddeler ("TDK'de artık yok" uyarısı ve Değişiklikler notları), eski (`/gts`) biçimde. |
| `history.sqlite` | Tam kopyalardan alınan eski sürümler, yazım değişiklikleri ve ayrı bir tabloda Wayback gözlemleri. Sunucuda `tools/build-history.py` ile üretilir. Yeni dosya eski Sözlük sürümlerinde de okunur; yeni Sözlük, sayfa ve kopyaları karıştıran eski arşivden not üretmez. |
| `ozel.sqlite` | TDK'nin on özel sözlüğü ve iki tarihî derleme. Yalnızca anahtar açıkken, öteki dosyalardan sonra indirilir. |

Sözlük açılırken ve açık kaldığı sürece günde en çok bir kez (Ayarlar'daki "Günde bir kez
denetle" anahtarı açıkken) sunucunun `status.json` dosyasına bakar. Bir dosya, ancak sunucudaki
kopyanın SHA-256 sağlaması değişmişse indirilir; indirilen dosya açılıp denetlenir ve ancak
sağlam çıkarsa yerine konur (`gtsy.sqlite` bellek yerine dosyaya açılır, kendi dosyalarından
başkasına dokunulmaz). Otomatik bir
denetim başarısız olursa bir sonrakisi altı saat bekler; "Şimdi denetle" düğmesi hemen çalışır.
Geçmiş dosyalarının veya `ozel.sqlite` dosyasının bir hatası öteki sözlük dosyalarını etkilemez.
`ozel.sqlite.gz` bellek yerine dosyaya açılır ve açılmış dosyanın 1 GiB'ı aşmasına izin verilmez.
`--demo` ile kendiliğinden hiçbir şey indirilmez.

**Göç.** Eski sözlük dosyası (`gts.sqlite`) indirilmez ve okunmaz. Sözlük her açılışta eski bir
sürümden kalan `gts.sqlite`, `.prev`, `.new` ve `.new.json` dosyalarını, `gts-snapshot.json`
kaydını ve `live-cache.sqlite`'taki eski arayüzün yanıtlarını (`gts` tablosu) siler; programın
yanına elle konmuş bir `gts.sqlite` de silinir. Yarım kalmış `gts.sqlite.download` öbür yarım
indirmelerle birlikte temizlenir. `replaced.sqlite` kalır. Bu silme koşulsuzdur: klasörde
`gtsy.sqlite` yoksa (ör. 0.10.0'dan doğrudan güncellenen ve yeni dosyayı hiç indirmemiş bir
kurulumda) bir denetim onu indirene kadar çevrim dışı sözlük yoktur ve eksik maddeler canlı
sorulur. Anahtar açıksa bu denetim açılışta hemen yapılır, kapalıysa "Şimdi denetle" ile.
Açılamayan ya da maddeleri okunamayan bir `gtsy.sqlite` de yokmuş gibi sayılır ve yeniden
indirilir. `status.json`'dan yalnızca `gtsy` bloğu okunur (tarih için `newest_fetch`, o boşsa üst
düzeydeki `written`); üst düzeydeki `sha256` ve `counts` eski dosyanındır.

### Uygulamanın yazdıkları

Sözlük yukarıdaki dosyaların içine yazmaz; yalnızca açıp okur, yenileri indiğinde dosyanın
tamamı değişir. Anlamdan sekmesinin `reverse.sqlite` dizini ve `anlamdan` klasörü (indirilen model)
dışında, veri klasöründe kendi yazdığı iki dosya vardır: `settings.ini` (ayarlar,
sabitlenenler, son bakılanlar) ve `live-cache.sqlite` (eksik bir madde istenince sozluk.gov.tr'den
ve öbür sözlüklerin özel API'sinden alınan yanıtlar ayrı tablolarda).

### Veri klasörü

| Sistem | Klasör |
|---|---|
| Windows | `%LOCALAPPDATA%\sozluk` |
| macOS | `~/Library/Application Support/sozluk` |
| Linux | `~/.local/share/sozluk` (`$XDG_DATA_HOME/sozluk`) |

`gtsy.sqlite` sırayla `$SOZLUK_GTSY_DB`'de, programın yanında ve veri klasöründe; `history.sqlite`
sırayla `$SOZLUK_HISTORY`'de, veri klasöründe ve programın yanında aranır.

### Madde listesi ve tarama

- Madde listesi: `data/gts-headwords.txt` (sozluk.gov.tr/data/autocomplete.json, 2026-12-20);
  programın içine gömülüdür, bu yüzden arama dosyasız ve ağsız çalışır.
- TDK listeye o günden beri madde ekledi ve sunucudaki tarama TDK'nin bugünkü listesini sorar.
  Sözlük, indirilen `gtsy.sqlite`'ın madde bulduğu (`ok`) ama gömülü listede olmayan sözcükleri
  açılışta ve her yeni sözlük dosyasında listeye katar: arama, denetim ve fiil kökleri onları da
  bilir. Ayarlar'daki "Madde listesi" satırı kaçının sözlükten geldiğini söyler. Bu okuma yaklaşık
  0,1 sn sürer ve yalnızca dosya değişince yapılır.
- "İndirilen" satırının yüzdesi taramanın kapsadığı sözcük sayısına göredir (`status.json`'daki
  `gtsy.words`; yoksa dosyadaki satır sayısı, o da gömülü listeden azsa gömülü liste); %100'ü geçmez.
  Önceden gömülü listeye bölünüyordu ve TDK'nin listesi büyüyünce %120'ye çıkıyordu.
- Gömülü listeyi yenilemek için `python -I -X utf8 tools/refresh-headwords.py` (sitenin
  `autocomplete.json`'ını indirir; `--json KOPYA` kaydedilmiş bir kopyayı, `--gtsy gtsy.sqlite`
  sözlük dosyasının `ok` sözcüklerini okur). Eklenen ve düşen sözcük sayısını yazar.
- Tam maddeler: sunucudaki taramanın `gtsy.sqlite` dosyası (`/gts-yeni`), salt okunur açılır.
- `tools/tdk-crawl.py` `/gts-yeni`'yi tarar (`data/gtsy.sqlite`, uygulamanın okuduğu biçim;
  denemek için `SOZLUK_GTSY_DB`). TDK eski `/gts` arayüzünü kaldırdı. Tarama birkaç makineye
  bölünebilir (`--shard i/n`); parçalar `--merge` ile birleşir.

### Geçmiş arşivini çevrim dışı denetleme

Dört kaynak kopyasını ayrı bir önbelleğe alın. Betik `--offline` ile hiçbir dosya indirmez ve
önbellekteki kopyaların SHA-256 sağlamaları uyuşmazsa durur. Canlı sözlük dosyasıyla çalışırken
uygulamanın veri klasöründeki dosyayı değiştirmeyin; aşağıdaki örnek ayrı bir kopya kullanır.

```sh
python -I -X utf8 tools/build-history.py --no-wayback --offline --cache KOPYALAR --out history.sqlite
python -I -X utf8 -m unittest discover -s tests -p "test_history_*.py"
python -X utf8 tools/history-gate.py --gtsy gtsy-kopya.sqlite --history history.sqlite \
  --published eski-yayin.sqlite --quick eski-yayinin-kopya-yapimi.sqlite --cache KOPYALAR --out denetim \
  --replaced replaced-kopya.sqlite
```

Yayın denetimi Rust 1.100.0 ile uygulamanın kendi not kodunu, uygulamanın okuduğu sözlük dosyasını
(`gtsy.sqlite`) okuyarak çalıştırır. `gate-report.md`
sonuçları, `old-app-diff.jsonl` eski uygulamanın not farklarını, `sample-50-per-kind.md` ise
her türden sabit tohumla seçilen 50 görünür notu ("eklendi" ve "eklendi ya da baştan yazıldı" notları yalnızca birden çok anlamlı maddelerden), güncel ve eski metinleriyle verir. Gerçek
sayfa/liste gözlemleri olmadan tarih daraltma yalnızca test verisiyle doğrulanır. Yayın için
ayrıca örneğin bir insan tarafından gözden geçirilmesi gerekir: `--review` ile örnek dosyasının
`sample_sha256` değerini, `reviewer` adını ve onaylanan 250 örnek kimliğini `accepted` dizisinde
içeren bir JSON dosyası verilir. Bu denetim, tüm anlam eşleştirmelerinin doğru olduğunu kanıtlamaz.

## Görünüm

- **Üç aşamalı tema:** seçici kayar; penceredeki her renk tek karede değişmek yerine yeni temaya
  süzülür (360 ms, Fluent'ın noktadan noktaya eğrisi).
- **Mica ve Akrilik** yalnızca pencere etkinken ve yüksek karşıtlık kapalıyken görünür (araç
  takımının kuralı); buzlu kısımlar tema değişirken onunla birlikte süzülür.
- **Devinim:** sayfalar solarak ve kayarak gelir, sekme alt çizgisi ve liste seçimi yayla
  kayar, üzerine gelince renkler yumuşakça değişir, arama kutusunun vurgu çizgisi ortadan
  büyür, bildirimler yükselip iner. Windows'ta "Animasyon efektleri" kapalıysa hepsi anında
  olur (araç takımının kuralı).

## Tuşlar ve fare

| Tuş | İşlev |
|---|---|
| Ctrl+K, Ctrl+L, F3 | Ara |
| Alt+↓ (arama kutusunda) | Arama kapsamı (öbür sözlükler açıksa) |
| Menü tuşu, Shift+F10 (metin alanında) | Düzenleme menüsünü aç |
| Ctrl+Z, Ctrl+Y veya Ctrl+Shift+Z (metin alanında) | Metin düzenlemesini geri al veya yinele |
| Yukarı, Aşağı, Enter, Esc | Eşleşme seç, aç, listeyi kapat ya da temizle |
| Herhangi bir yerde yazmak | Aramayı başlatır |
| Ctrl+1 … Ctrl+5 | Ara, Denetle, Sabitlenen, Anlamdan, Ayarlar |
| Alt+Sol, Alt+Sağ, fare geri/ileri | Geri, ileri |
| Backspace (Ara sekmesinde) | Geri |
| Ctrl+D | Sözcüğü sabitle ya da sabitlemeyi kaldır |
| Ctrl+Shift+C | Sözcüğü kopyala |
| Ctrl+Shift+V | Panodakini denetle |
| Ctrl+Enter (Denetle) | Tümünü düzelt ve kopyala |
| Ctrl+T | Sonraki tema |
| Ctrl+M | Dar ya da geniş görünüm |
| Ctrl+B | Sonraki arka plan (Kapalı, Mica, Akrilik); yalnızca Windows'ta |
| Tab, Shift+Tab, Aşağı, Yukarı (Ayarlar) | Sonraki ya da önceki ayara geç; odak halkası gösterir |
| Boşluk, Enter (Ayarlar) | Odaktaki anahtarı aç ya da kapat, düğmeye bas; tema ve dilde sonraki seçenek |
| Sol, Sağ (Ayarlar) | Tema, arka plan ve dilde önceki ya da sonraki seçenek |
| Esc (Ayarlar) | Odak halkasını kaldır |
| Yukarı, Aşağı, PageUp, PageDown (Anlamdan) | Sonuçları kaydır |
| PageUp, PageDown, Home | Sayfayı kaydır |

## Renkler

TDK'nin kendi renkleri, sozluk.gov.tr'nin stil dosyasından: kırmızı `#c62828`, kâğıt
`#f7f5ec`, arduvaz `#2c3e50`, sözcük türleri için toprak kızılı `#a0522d`; koyu temada lacivert
`#1a1a2e`, kartlar `#24243e` ve altın `#daa520`. Küçük yazıda 4,5:1 karşıtlığa ulaşmak için
iki ton kendi ailesi içinde kaydırıldı (bkz. `src/theme.rs`).

## Simge

`assets/logo.svg` ve `assets/logo-wordmark.svg`; `tools/make_icon.py` aynı kutucuğu
`assets/icon.ico` (exe'nin içine `build.rs` koyar), PNG'ler ve pencere ile görev çubuğu
simgelerinin ham pikselleri olarak çizer. Kutucuk TDK kırmızısıdır; açık kitabın üstünde ğ'nin
kısalık işareti durur.

## Derleme

```sh
cargo run --release
cargo test
```

`--demo` ayarları okumadan ve yazmadan başlatır; onunla birlikte `--word W`, `--tab check`,
`--check "metin\ndaha"`, `--search q`, `--theme light|dark|system`, `--lang tr|en`, `--full`,
`--compact`, `--scroll 380` ilk ekranı belirler (ekran görüntüleri için). `--demo-switch` temayı
açılıştan 1,5 sn sonra değiştirir. Aynı seçenekler `--demo` olmadan da geçerlidir; Sözlük açıksa
[açık pencereye uygulanır](#tek-pencere), açık bir demo penceresi varsa yeni `--demo` açılışı da
ona devredilir.

Öbür sözlüklerin çevrim dışı demosu için `python tools/ozel-fixture.py <geçici-klasör>` ile örnek
dosyaları üretin. `--sample <ozel.sqlite>` verirseniz gerçek örnek dosya geçici klasöre kopyalanır;
asıl dosya değişmez. Windows'ta `LOCALAPPDATA`'yı bu klasöre, `SOZLUK_GTSY_DB`'yi altındaki
`sozluk/gtsy.sqlite` dosyasına yöneltin ve `sozluk --demo --demo-ozel --full --word kalem` çalıştırın.
`--demo-ozel-pending` eksik bir söz için beklemeyi, `--demo-ozel-progress` Ayarlar'daki örnek
indirme ilerlemesini ağsız gösterir. Yalnızca demoda, `--demo-shot <yol.png>` açılan pencerenin
görüntüsünü dosyaya yazar ve pencereyi kapatır. `--demo-action settings-tab-N` Ayarlar'da Tab'a N kez basar (odak halkasının
görüntüsü için), `--demo-action model-card` Anlam modeli kartına gider.

`--install-update` pencere açmadan yeni sürümü kurar (macOS, Windows ve AppImage). `SOZLUK_UPDATE_MANIFEST` başka bir
bildirim dosyasının (yalnızca `https`) adresini verir; sürüm derlemesi onu yalnızca
`--install-update` ile ya da pencere için `--update-manifest-env` verilince okur (hata ayıklama
derlemesi her zaman okur). `tests/mac-update.sh` ve `tests/linux-update.sh` güncellemeyi uçtan
uca dener; yalnızca GitHub'ın macOS ve Linux koşucularında çalışırlar (`ci` iş akışını elle
başlatınca). Windows kurulum paketi `--update-failed` bağımsız değişkenini, güncelleme
tamamlanmadığında Sözlük'ü yeniden açarken ekler.

## Açık işler

Şu an düzeltilemeyen ya da denenemeyen şeyler [TODO.md](TODO.md) dosyasındadır.

## Lisans

MIT, bkz. [LICENSE](LICENSE). Madde listesi ve maddeler TDK'nindir (sozluk.gov.tr).
