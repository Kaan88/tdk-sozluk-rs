# Açık işler / Open items

Things that cannot be fixed or checked right now. Each is a fact about today, not a promise.

## macOS

- The system's three buttons are not centred in the title row: AppKit places them for its own
  28 pt title bar, about 6 pt above the middle of the 40 px row. The toolkit's host leaves them
  there; moving them takes native calls, which belong in the toolkit.

## Linux

- Single instance: the hand-over's transport is tested on CI, but a second launch has never been
  seen reaching a window, on X11 or Wayland. On Wayland the window cannot take the focus or come
  back from minimised by itself; it asks for attention only. The activation token of the second
  launch is not passed on (winit has no call to activate an existing window with it).
- Single instance: an instance whose window hangs still acknowledges a hand-over (its listener is
  a thread of its own), so the second launch ends with nothing shown. Windows does not have this:
  there the launch opens a window of its own.
- The tray has not been tried against a real tray, and it does not register itself again when
  the StatusNotifierWatcher restarts (both in the toolkit, roadmap W10).
- A tray that cannot be made is tried again from the UI thread (2 s, doubling, a minute at most).
  On Linux a watcher that is on the bus but does not answer holds each try up to five seconds.
  At a toolkit pin with `Tray::new_background` (toolkit main has it), use that instead: it
  registers on its own thread and keeps retrying by itself.
- The AppImage has only run on the CI runner (Ubuntu 22.04 under Xvfb), not on a desktop.

## Açılışta başlatma / Start at login

- The "Oturum açılınca başlat" / "Start at sign-in" switch (Settings › Tepsi) is built on
  toolkit `mdshared_app::autostart` (#326, merged); pinned to toolkit main `1641f1e` (2026-12-20; the
  autostart module did not change since `1855f9c`). #326's
  only change after the head first used (`7fb58a23`) is internal: entries are written with mode
  0644 and flushed, as launchd requires. The API is the same.
- Consider the toolkit's `single_local` (also from #326) for the Linux and macOS single
  instance in place of today's hand-over. Not done: only a candidate.
- Nothing has been tried at a real sign-in on any system: not the Windows Run value (nor Task
  Manager's Startup apps turning it off), not the macOS LaunchAgent (nor Login Items), not a GNOME
  or KDE session reading the XDG entry. Only the entry written, read and removed is tested (in a
  temporary folder, and on Linux through the real `state`/`set` in a temporary `HOME`).
- Started at sign-in where the tray is not up yet (Linux: the StatusNotifierWatcher starts after
  Sözlük), the window opens, and the tray is tried again; when it comes and nothing has been
  pressed in the window yet, the window goes to it. On Wayland a window cannot be hidden: there
  it stays open.
- The Windows uninstaller does not remove the Run value; a Run value left behind starts nothing.

## Kendini güncelleme / Self-update

- Windows'ta ve Linux AppImage'ında da Sözlük kendini günceller (`sozluk-update.txt`); bu
  dosyayı yayımlayan ilk sürüme kadar bu kopyalara hiçbir şey önerilmez. 0.10.0'dan beri paket iş
  akışı kurulum paketini (`Sozluk-Setup-<sürüm>.exe`) ve `hub.txt`'yi de kendisi derleyip sürüme
  ekler; `hub.txt`'nin notu sürüm metnindeki `hub-notes: …` satırıdır. / Windows and the Linux
  AppImage now update themselves too (`sozluk-update.txt`); until a release publishes that file,
  those copies are offered nothing. Since 0.10.0 the package workflow also builds the setup
  (`Sozluk-Setup-<version>.exe`) and `hub.txt` on a Windows runner and attaches them; hub.txt's
  note is the release body's `hub-notes: …` line. Sahibi kendini güncellemenin Windows'ta ve macOS'ta gerçek kullanımda çalıştığını
  gördü. / The owner has seen self-update work on Windows and macOS in real use.
- Linux: `tests/linux-update.sh` güncellemeyi CI koşucusunda dener (extract-and-run ile; FUSE
  yok); bir masaüstünde FUSE ile bağlanmış bir AppImage'ın güncellenmesi denenmedi. / Linux:
  `tests/linux-update.sh` tries the update on the CI runner (extract-and-run; no FUSE there); a
  FUSE-mounted AppImage updating on a desktop has not been tried.

## Genel kısayol / Lookup shortcut

- Ctrl+Alt+K (seçili sözcüğü her yerden ara) yalnızca Windows'ta var; öbür sistemlerde anahtar
  gösterilmez, başlanmadı. macOS: Carbon `RegisterEventHotKey` ya da bir CGEventTap, kopyalamak
  için `CGEventPost` ile Cmd+C, Erişilebilirlik izni gerekir. Linux: X11'de tuşu yakalayıp
  PRIMARY seçimini okumak (kopyalama gerekmez); Wayland'de portal dışında genel kısayol yok. /
  Ctrl+Alt+K (look up the selected word anywhere) exists only on Windows; the switch is not
  shown elsewhere and none of this is started. macOS: Carbon `RegisterEventHotKey` or a
  CGEventTap, Cmd+C through `CGEventPost`, needs the Accessibility permission. Linux: on X11
  grab the key and read the PRIMARY selection (no copy needed); Wayland has no global
  shortcuts outside the portal.
- Kısayol panodaki her biçimi saklayıp geri koyar (metin, HTML, RTF, resim, dosyalar). Geri
  konmayanlar: OLE'nin canlı nesnesi (gömülü nesne yapıştırılırken kopyalayan uygulamaya
  bağlanamaz, içeriği gelir), CF_PALETTE ve özel aralıktaki biçimler; 256 MB'ı aşan veri. Pano
  geçmişi (Win+V) kopyalanan sözcüğü tutar. Konsol ve terminallerde (conhost, Windows Terminal,
  mintty, PuTTY, ConEmu, WezTerm) Ctrl+C gönderilmez, Sözlük yalnızca öne gelir; sınıf adı
  tanınmayan terminaller (Electron tabanlı Hyper, Tabby) tanınmaz. UI Automation ile seçimi
  kopyalamadan okumak denenmedi: COM gerekir, `windows-sys` bunu bağlamaz. / The shortcut saves
  and puts back every clipboard format (text, HTML, RTF, images, files). Not put back: OLE's
  live object (an embedding pastes its content but cannot reach the copying application),
  CF_PALETTE and the private ranges, and data past 256 MB. The clipboard history (Win+V) keeps
  the copied word. In consoles and terminals (conhost, Windows Terminal, mintty, PuTTY, ConEmu,
  WezTerm) no Ctrl+C is sent and Sözlük only comes forward; terminals whose window class is not
  known (Electron-based Hyper, Tabby) are not recognised. Reading the selection through UI
  Automation without a copy is not tried: it is COM, which `windows-sys` does not bind.
- 2. aşama, belki, başlanmadı: seçim olmadan imlecin altındaki sözcüğü almak. Windows'ta UI
  Automation (TextPattern `RangeFromPoint`), olmazsa Windows.Media.Ocr; macOS'ta AX + Vision. /
  Stage 2, maybe, not started: take the word under the pointer with nothing selected. Windows:
  UI Automation word-at-point (TextPattern `RangeFromPoint`) with a Windows.Media.Ocr fallback;
  macOS: AX + Vision.

## Paketler / Packages

- The `.dmg` is not notarised or signed with a Developer ID (that needs a paid Apple developer
  account); the AppImage is not signed either.
- mdhub (`hub.txt`) has no entries for the AppImage and the `.dmg`. macOS does not need one:
  the application updates itself.

## Windows

- Typing in the check field sometimes plays the Windows error sound on every key (issue #15).
  Not reproduced yet. An Alt-context `WM_SYSCHAR` reaching `DefWindowProcW` beeps, and Sözlük
  cannot answer that message itself: the window procedure is winit's, under the toolkit's host.
  The next step is to catch the native messages while it happens.

## Bellek / Memory

- Releasing memory while minimised or in the tray has only been measured on Windows at 100%
  scale. On Linux less goes (the toolkit's `Config::release_when_hidden` says what), macOS has
  only been compiled.
- The toolkit's label cache keeps one layout per colour (its roadmap GC1): about half of its
  entries after some use were the same label in another colour.

## Geçmiş / History

- The full build with the web archive (34,927 sightings, 2007–2024 copies) passed
  `tools/history-gate.py` and is live (2026-11-30). The archive only narrows dates. The person's
  review of the fixed-seed sample (check 7) is still unsigned; the owner exempted it for release.
- Removal lines (“…bugünkü maddede yok”) are not shown in this release (`SHOW_REMOVALS` in
  `src/history.rs`): about 3% were still false after three rounds of review, and word overlap
  cannot settle it. The code, its tests and the gate's removal checks stay. They return only
  after a person has read all of them (590 in the last gate run) against their forms.
- Installed older apps can still read the new archive, but still use their old inference and
  wording. The archive alone cannot fix their note logic.

## Öbür sözlükler / Other dictionaries

- No automated test calls TDK or the crawl server. Downloads from the server work (owner,
  2026-11-30). Sound cannot be heard while TDK does not answer.
- Windows screenshots were taken from the application's renderer with scripted demo states;
  physical mouse and keyboard interaction, including the OS's Alt+Down delivery, was not checked.
- The public list has no dictionary membership and contains `Aba` but not `aba`, the exact key
  of the positive Tarama row. Known snapshot and seed headwords supplement the list; a single
  scope uses only locally known headwords for that dictionary. The list includes mixed Latin/Arabic
  strings as well as entirely Arabic words; neither is offered as a suggestion.
- The `kalem` ADS snapshot shows all 17 records, including `bukalemun` and `kâğıt kaleme sarılmak`.
  Live ADS answers also keep every record; only historical seed searches use whole-word matching.
- The answer shapes of `bati`, `ls` and `hts` (added 2026-12-14) come from the owner's
  description, not from a recorded answer: `bati` {sozcuk, kistdil, dilacik, anlam}; `ls` and
  `hts` one record per source dictionary {sozluk_id, sozluk_ad, writer, year, column_order,
  madde, anlam, …}, where `column_order` names the extra fields. Whether `column_order` comes as
  a list or as text, and which other fields carry a meaning, is unverified; both forms are read.
  Settings saved by 0.11.0 or older have no `ozel_dicts`: their mask is of ten dictionaries, and
  the three new ones are switched on only where all ten were on (1023; owner's choice, not for
  the old default 959).
- Köken Bilgisi and Osmanlıca have no positive sample rows, so their generic rendering remains.
  Tarama `resim` is a reference (`1_1` in the sample), not an image URL; its resolution and
  which dictionaries actually return `seskod` remain unverified.

## gts-yeni geçişi / gts-yeni migration

- 0.11.0'da göç bitti: `gts.sqlite` ne indirilir ne okunur; `status.json`'dan
  yalnızca `gtsy` bloğu okunur (`download::parse_status`). Kalan iki parça:
  - Eski `/gts` ayrıştırıcısı (`dict::entry_old`) yalnızca `replaced.sqlite` için kalır (eski
    biçimde; `Replaced::versions` ve `Replaced::removed`). `replacedy` gelince kaldırılabilir.
    `history.sqlite` TDK yanıtı değil, anlam metinleri tutar; ayrıştırıcıyı kullanmaz.
  - `download::remove_old` her açılışta eski sürümden kalan `gts.sqlite`, `.prev`, `.new`,
    `.new.json`, `gts-snapshot.json` dosyalarını ve `live-cache.sqlite`'ın `gts` tablosunu siler
    (tablo önce salt okunur aranır, kilit beklenmez); `remove_old_beside_program` programın
    yanındaki `gts.sqlite`'ı. Ucuzdur; 0.10.0'dan doğrudan güncellenen bir kurulum kalmayana kadar
    durmalı. Koşulsuzdur: `gtsy.sqlite` olmayan bir kurulum, bir denetim onu indirene kadar
    çevrim dışı sözlüksüz kalır (anahtar açıksa açılışta hemen indirilir). Okunamayan bir
    `gtsy.sqlite` (`dict::gtsy_reads`) da yokmuş gibi sayılır.
  / Since 0.11.0 the migration is done: `gts.sqlite` is neither fetched nor
  read, and only the `gtsy` block of `status.json` is read. Two pieces remain: the old `/gts`
  parser (`dict::entry_old`), kept for `replaced.sqlite` alone (old shape; `Replaced::versions`
  and `Replaced::removed`) until `replacedy`; `history.sqlite` holds meaning texts, not TDK answers,
  and does not use it. And `download::remove_old`, which deletes what an older version left of
  the old dictionary and the cache's `gts` table at every start (the table is looked for
  read-only first, and no lock is waited for), with `remove_old_beside_program` for a
  `gts.sqlite` beside the program; cheap, and it should stay while an install could still update
  straight from 0.10.0. It is unconditional: an install without `gtsy.sqlite` has no offline
  dictionary until a check downloads one (at start when the switch is on). A `gtsy.sqlite` that
  does not read (`dict::gtsy_reads`) counts as missing too.
- Sunucu: `status.json`'ın üst düzeyindeki `counts` hiçbir sürümce okunmaz, şimdi kaldırılabilir.
  Üst düzeydeki `sha256` (eski dosyanın) 0.11.0 kullanımdaki en eski sürüm olunca kaldırılabilir:
  0.10.0'ın `parse_status`'u üst düzeydeki `sha256` ve `written` olmadan `None` döner ve `gtsy`
  dahil hiçbir şey indirmez. Üst düzeydeki `written` her durumda kalmalı: öbür sözlüklerin kaydı
  onu okur, bu sürüm de `gtsy.newest_fetch` yoksa ya da boşsa tarih olarak onu kullanır.
  / Server: the top-level `counts` is read by no version and can go now. The top-level `sha256`
  (the old file's) can go once 0.11.0 is the oldest in use: 0.10.0's `parse_status` returns
  `None` without the top-level `sha256` and `written`, and then fetches nothing, `gtsy` included.
  Keep the top-level `written` in any case: the other dictionaries' record reads it, and this
  release uses it as the date when `gtsy.newest_fetch` is missing or empty.
- TDK `/gts`'yi kaldırdı (sahibi, 2026-12-20: "gtsy replaced gts completely"). Sunucudaki
  `/gts` taraması (`replaced.sqlite` ve `history.sqlite`'ı besleyen) bu depoda değil, tarama
  deposunda; orada `/gts-yeni`'ye geçmeli. Eski ayrıştırıcı kurulu `replaced.sqlite`'lar için
  kalır. / TDK removed `/gts` (owner, 2026-12-20). The server's `/gts` crawl (which feeds
  `replaced.sqlite` and `history.sqlite`) lives in the crawl repository, not here, and must move
  to `/gts-yeni` there. The old parser stays for installed `replaced.sqlite` files.
- Doğrulanmadı: `heceleme` ve `fonemik`'in gerçek değerleri. / Unverified: the real values of
  `heceleme` and `fonemik`.

## Anlam modeli / Meaning model

- İndirme ve arama GitHub'ın Windows, Linux ve macOS koşucularında denendi (`ci` iş akışının
  `anlamdan` işi, elle), sahibi Windows'ta kullandı (2026-12-20); Linux'ta ve Mac'te bir kişi denemedi. / Downloading and searching are tried on
  GitHub's Windows, Linux and macOS runners (the `anlamdan` job of `ci`, run by hand), and the owner has
  used it on Windows (2026-12-20); nobody has yet on Linux or a Mac.
- Sözlük değiştikçe yeni anlamların vektörleri bilgisayarda yapılır; çok biriktiğinde model yeniden
  üretilip `anlamdan-2` olarak yayımlanabilir. / As the dictionary changes the vectors of new meanings
  are made on the computer; when many have gathered, the model can be made again as `anlamdan-2`.

## Belki / Maybe

- Sıkışık görünümden "Alt yazı için" içeriği (eş ve karşıt anlamlı yongaları, harf farklarıyla)
  kaldırıldı (2026-11-30); anlamların altındaki "Eş anlamlı / Karşıt anlamlı" satırları kalır.
  Sahibi bunu sonra gözden geçirecek. / The compact view's "Alt yazı için" content (the synonym
  and antonym chips with letter differences) was removed (2026-11-30); the lines under each
  meaning stay. The owner will review it later.

- "Alt yazı için" bölmesine "Eş ve karşıt anlamlılar" adı verilip harf farkları kaldırılabilir;
  sahibi henüz karar vermedi. / Maybe rename the "Alt yazı için" pane to "Eş ve karşıt
  anlamlılar" and drop the letter differences; the owner has not decided.
