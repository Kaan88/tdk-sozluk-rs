# Açık işler / Open items

Things that cannot be fixed or checked right now. Each is a fact about today, not a promise.

## macOS

- The system's three buttons are not centred in the title row: AppKit places them for its own
  28 pt title bar, about 6 pt above the middle of the 40 px row. The toolkit's host leaves them
  there; moving them takes native calls, which belong in the toolkit.

## Alt şerit / Status strip

- At the narrowest width (380 px) the status text and the key hint can run into each other (seen
  on the Ara tab in the macOS runner's picture; the widths allowed for the two add up to more
  than the strip on every system).

## Linux

- Single instance: the hand-over's transport is tested on CI, but a second launch has never been
  seen reaching a window, on X11 or Wayland. On Wayland the window cannot take the focus or come
  back from minimised by itself; it asks for attention only. The activation token of the second
  launch is not passed on (winit has no call to activate an existing window with it).
- Single instance: an instance whose window hangs still acknowledges a hand-over (its listener is
  a thread of its own), so the second launch ends with nothing shown. Windows does not have this:
  there the launch opens a window of its own.
- There is no in-app updater: a new AppImage is downloaded by hand.
- The tray has not been tried against a real tray, and it does not register itself again when
  the StatusNotifierWatcher restarts (both in the toolkit, roadmap W10).
- The AppImage has only run on the CI runner (Ubuntu 22.04 under Xvfb), not on a desktop.

## Metin alanları / Text fields

- The fields are still wired with `textfield::Pointer` and an application-owned menu. The pin now
  has `textfield::FieldInput`, which the toolkit's guide and `AGENTS.md` rule 2 prefer; moving to
  it is its own change. It would also fix this: with a line longer than the field, a click in the
  padding right of the text selects a character (seen in a unit-level probe, not by hand), and
  it would add Shift+F10 for the edit menu.

## Kaydırma çubuğu / Scrollbar

- The scrollbar can't be clicked or dragged; only the wheel and the keys scroll. The owner
  asked for it to be clickable (2026-11-30); not started.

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

- The headword index takes about 33 MB of private bytes in every state and about 0.1 s to build
  (measured 2026-11-29, Windows 11, release build). Making it smaller would help every state;
  nobody has tried.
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
- Hoparlör simgesi (`draw::SPEAKER`) Sözlük'te çizilir; ileride bir araç takımı PR'ında
  `mdshared-ui`'nin `glyph.rs` dosyasına taşınmalı. / Move the speaker glyph into the toolkit
  (`mdshared-ui` `glyph.rs`) in a toolkit PR later.
- Doğrulanmadı: `heceleme` ve `fonemik`'in gerçek değerleri. / Unverified: the real values of
  `heceleme` and `fonemik`.

## Belki / Maybe

- "Alt yazı için" bölmesine "Eş ve karşıt anlamlılar" adı verilip harf farkları kaldırılabilir;
  sahibi henüz karar vermedi. / Maybe rename the "Alt yazı için" pane to "Eş ve karşıt
  anlamlılar" and drop the letter differences; the owner has not decided.
