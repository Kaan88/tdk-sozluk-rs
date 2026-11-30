# Açık işler / Open items

Things that cannot be fixed or checked right now. Each is a fact about today, not a promise.

## macOS

- Sözlük has never been run on a real Mac. The title row has only been seen in the pictures CI's
  `macos-screens` job takes on a macOS 15 runner (run by hand): beside the system's buttons, in
  full screen and after leaving it, and at 380 px. Untried by hand: dragging and double-clicking
  the title row, the system's buttons, clicking the switches at the top, the ⌘ keys, the
  clipboard watch, "show in Finder", the `.dmg` and the first-open path through Gatekeeper.
- The system's three buttons are not centred in the title row: AppKit places them for its own
  28 pt title bar, about 6 pt above the middle of the 40 px row. The toolkit's host leaves them
  there; moving them takes native calls, which belong in the toolkit.
- Single instance: a second process (the binary run again, `open -n`, the command line) hands its
  arguments to the running window; this has only been compiled and tested on CI, never seen with
  a window. Opening the `.app` again from Finder or the Dock starts no second process, so it is
  not part of this: the app brings a hidden window back on that "reopen" itself (see the tray
  below).
- The tray has only run on CI's macOS 15 runner, walked by `.github/scripts/mac-tray.sh`
  (dispatch the `ci` workflow to run it): posted clicks and `open`, one screen of one pixel a
  point. Not tried on a real Mac: a Dock or Finder click to reopen, a Control-click or
  two-finger tap for the menu, ⌘Q and either Quit item chosen by hand, the menu bar glyph on a
  Retina screen and over a real wallpaper, a menu bar with no room for the icon.
- Minimise to tray on macOS lets the window go into the Dock, takes it out again and only then
  hides it, in two steps of 800 ms: it is seen to come back before it goes. A minimise slower
  than that (Shift held, a loaded machine) is likely to leave the window on screen.

## Alt şerit / Status strip

- At the narrowest width (380 px) the status text and the key hint can run into each other (seen
  on the Ara tab in the macOS runner's picture; the widths allowed for the two add up to more
  than the strip on every system).

## macOS güncelleme / macOS self-update

The manual `mac-update` job of `ci` (`tests/mac-update.sh`) runs the update on an Apple Silicon
runner. Unverified:

- Anything on a real Mac, and anything on an Intel Mac.
- Gatekeeper's behaviour on the first start of an updated copy, and of a copy whose first
  install was a browser download approved with "Open Anyway".
- App Management (macOS 13 and later) may ask or refuse when an app is replaced (toolkit
  roadmap MU2).
- `/Applications` itself, as an administrator and as a user who is not one (for the latter the
  folder cannot be written and the Settings card should say so). The test uses a folder of its own.
- A translocated copy and one opened inside the disk image: the card's words are unit-tested,
  the detection is the toolkit's.
- The **Güncelle** button has not been clicked: the test updates with `--install-update`, so the
  window's own path (install on a thread, save the settings, close, restart) has only its
  state tested.
- A real GitHub release has not been fetched: the test serves the update from the runner itself,
  so GitHub's redirect and certificate have not gone through the system's libcurl.
- v0.6.1 and earlier have no updater, so 0.7.0 has to be installed by hand once. An update from
  one real release to a newer one can only be tried after the release that follows 0.7.0.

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

## Windows tepsi / Windows tray

- The tray icon has not been clicked with a real mouse yet.
- Keyboard focus after showing the window from the tray is unverified.
- Showing the window again when the shell drops the icon (`Tray::is_shown`) has only been
  compiled: it needs an Explorer restart that refuses the icon.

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

- Wayback page bodies and headword lists were unavailable for the offline lineage build.
  Positive sightings and contradictory/partial captures are tested with fixtures, not the real
  archive. Before publishing, run `tools/history-gate.py` on the full evidence build and
  have a person review the fixed-seed sample. Lexical alignment is not proof of sense identity.
- Removal lines (“…bugünkü maddede yok”) are not shown in this release (`SHOW_REMOVALS` in
  `src/history.rs`): about 3% were still false after three rounds of review, and word overlap
  cannot settle it. The code, its tests and the gate's removal checks stay. They return only
  after a person has read all of them (590 in the last gate run) against their forms.
- Installed older apps can still read the new archive, but still use their old inference and
  wording. The archive alone cannot fix their note logic.

## Öbür sözlükler / Other dictionaries

- Distribution from the real server is unverified. The 28 MB sample was checked locally with
  all eight positive answers, 24,289 seed records, and 451,973 public-list words. The sample
  did not ship a `status.json`; screenshot coverage was derived from its counts. A synthetic
  170 MiB stream tested unpacking, not index performance on a full production snapshot.
- No automated test calls TDK or the crawl server. MP3 decoding and PCM WAV validation are covered
  with a generated fixture. A manual check fetched only `k0682.wav`: it was MP3 despite the
  `audio/wav` header, and Windows PlaySound accepted the decoded PCM. Audible output, the in-app
  click path with real data, and other live endpoint/timeout behavior are unverified. macOS uses
  `afplay`; Linux needs `pw-play`, `paplay` or `aplay`. Neither platform was run.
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
- Doğrulanmadı: gerçek bir `gtsy.sqlite.gz` indirmesi, `anlamKarsitAnlam`'ın gerçek biçimi (yalnızca
  `anlamEsAnlam`'ın `{sira, deger, hedef_madde_id}` biçimi görüldü), `heceleme` ve `fonemik`'in
  gerçek değerleri ve sesin duyularak çalınması.
