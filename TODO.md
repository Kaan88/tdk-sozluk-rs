# Açık işler / Open items

Things that cannot be fixed or checked right now. Each is a fact about today, not a promise.

## macOS

- Sözlük has never been run on a real Mac: the title bar and window buttons, the ⌘ hints, the
  clipboard watch, "show in Finder", the `.dmg` and the first-open path through Gatekeeper are
  all untried.
- The toolkit's tray answers `Unsupported` on macOS, so the tray switches are greyed out there
  (toolkit roadmap W10).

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

- Notes that rest on Wayback Machine pages are unverified until the full archive build (running
  on the crawl server) is published.
