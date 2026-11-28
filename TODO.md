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

## Paketler / Packages

- The AppImage and the `.dmg` are not notarised or signed by a developer (that needs an Apple
  developer account).
- mdhub has no manifest entries for the AppImage and the `.dmg`.

## Windows tepsi / Windows tray

- The tray icon has not been clicked with a real mouse yet.
- Keyboard focus after showing the window from the tray is unverified.

## Geçmiş / History

- Notes that rest on Wayback Machine pages are unverified until the full archive build (running
  on the crawl server) is published.
