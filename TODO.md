# Açık işler / Open items

Things that cannot be fixed or checked right now. Each is a fact about today, not a promise.

## macOS

- Sözlük has never been run on a real Mac: the title bar and window buttons, the ⌘ hints, the
  clipboard watch, "show in Finder", the `.dmg` and the first-open path through Gatekeeper are
  all untried.
- The toolkit's tray answers `Unsupported` on macOS, so the tray switches are greyed out there
  (toolkit roadmap W10).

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
- No release carries `sozluk-update-macos.txt` yet. v0.6.1 and earlier have no updater, so the
  first release with it has to be installed by hand.

## Linux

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

## Geçmiş / History

- Notes that rest on Wayback Machine pages are unverified until the full archive build (running
  on the crawl server) is published.
