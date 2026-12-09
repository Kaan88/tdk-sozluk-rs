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
  toolkit PR #326 (`mdshared_app::autostart`) as it stood at its head `7fb58a23`, which already
  holds toolkit main with `6aef65e` (the Linux shadow); all four mdshared crates are pinned there.
  A review of #326 was still running when this was written, so its API may change before it is
  merged. Once #326 is merged: read its final `autostart` API and behaviour for changes since
  `7fb58a23`, adapt `src/autostart.rs`, and move the pin to toolkit main.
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
  dosyayı yayımlayan ilk sürüme kadar bu kopyalara hiçbir şey önerilmez. Paket iş akışı dosyayı
  sürüme ekli kurulum paketinden ve AppImage'dan yazar, bu yüzden `Sozluk-Setup-<sürüm>.exe` ve
  `hub.txt` sürüm yayımlanırken ekli olmalıdır. / Windows and the Linux AppImage now update
  themselves too (`sozluk-update.txt`); until a release publishes that file, those copies are
  offered nothing. The package workflow writes it from the setup attached to the release and the
  AppImage, so `Sozluk-Setup-<version>.exe` and `hub.txt` must be attached when the release is
  published. Sahibi kendini güncellemenin Windows'ta ve macOS'ta gerçek kullanımda çalıştığını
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
- Köken Bilgisi and Osmanlıca have no positive sample rows, so their generic rendering remains.
  Tarama `resim` is a reference (`1_1` in the sample), not an image URL; its resolution and
  which dictionaries actually return `seskod` remain unverified.

## gts-yeni geçişi / gts-yeni migration

- Göç kodu bir sürüm daha kalır: eski `/gts` ayrıştırıcısı (`dict::entry_old`), `gts.sqlite`'a sözcük
  başına yedek okuma, `retire_old` ile eski dosyaların silinmesi ve indirmede eski dosyanın
  atlanması. `status.json`'daki `gtsy.complete` bir süre yayında kaldıktan sonra sonraki bir
  sürümde yedek, eski ayrıştırıcı ve bu temizlik kaldırılmalı (`replaced.sqlite` eski biçimde
  kalır, `replacedy` gelene kadar ayrıştırıcı ona da gerekir). / Remove the fallback, the old
  `/gts` parser and the cleanup in a later release, once `complete` has been published for a while;
  `replaced.sqlite` is still in the old shape, so its reader keeps the old parser until `replacedy`.
- Doğrulanmadı: `heceleme` ve `fonemik`'in gerçek değerleri. / Unverified: the real values of
  `heceleme` and `fonemik`.

## Belki / Maybe

- Sıkışık görünümden "Alt yazı için" içeriği (eş ve karşıt anlamlı yongaları, harf farklarıyla)
  kaldırıldı (2026-11-30); anlamların altındaki "Eş anlamlı / Karşıt anlamlı" satırları kalır.
  Sahibi bunu sonra gözden geçirecek. / The compact view's "Alt yazı için" content (the synonym
  and antonym chips with letter differences) was removed (2026-11-30); the lines under each
  meaning stay. The owner will review it later.

- "Alt yazı için" bölmesine "Eş ve karşıt anlamlılar" adı verilip harf farkları kaldırılabilir;
  sahibi henüz karar vermedi. / Maybe rename the "Alt yazı için" pane to "Eş ve karşıt
  anlamlılar" and drop the letter differences; the owner has not decided.
