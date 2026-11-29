# Açık işler / Open items

Things that cannot be fixed or checked right now. Each is a fact about today, not a promise.

## macOS

- Sözlük has never been run on a real Mac: the title bar and window buttons, the ⌘ hints, the
  clipboard watch, "show in Finder", the `.dmg` and the first-open path through Gatekeeper are
  all untried.
- **Bug:** "Çık" chosen from the menu bar icon's menu closes the window and takes the icon away,
  but the process does not end (seen on CI, `macos-tray`, with the window shown and in the tray;
  ⌘Q ends it). The toolkit opens the menu on the right button's press, inside AppKit's mouse
  tracking, which then waits for a release the menu took. The fix belongs in the toolkit
  (`tray/mac.rs`: act on `RightMouseUp`); it has not been committed there or run.
- The tray has only run on CI's macOS 15 runner, walked by `.github/scripts/mac-tray.sh`
  (dispatch the `ci` workflow to run it): posted clicks and `open`, one screen of one pixel a
  point. Not tried on a real Mac: a Dock or Finder click to reopen, a Control-click or
  two-finger tap for the menu, the app menu's Quit item (only ⌘Q), the menu bar glyph on a
  Retina screen and over a real wallpaper, a menu bar with no room for the icon.
- Minimise to tray on macOS lets the window go into the Dock, takes it out again and only then
  hides it, in two steps of 800 ms: it is seen to come back before it goes. A minimise slower
  than that (Shift held, a loaded machine) is likely to leave the window on screen.
- In the CI pictures the system's three window buttons are drawn over the logo in the title row,
  beside the application's own minimise and close buttons.

## Linux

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
- mdhub has no manifest entries for the AppImage and the `.dmg`.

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
