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
- The toolkit's tray answers `Unsupported` on macOS, so the tray switches are greyed out there
  (toolkit roadmap W10).

## Alt şerit / Status strip

- At the narrowest width (380 px) the status text and the key hint can run into each other (seen
  on the Ara tab in the macOS runner's picture; the widths allowed for the two add up to more
  than the strip on every system).

## Linux

- The tray has not been tried against a real tray, and it does not register itself again when
  the StatusNotifierWatcher restarts (both in the toolkit, roadmap W10).
- The AppImage has only run on the CI runner (Ubuntu 22.04 under Xvfb), not on a desktop.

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

## Geçmiş / History

- Notes that rest on Wayback Machine pages are unverified until the full archive build (running
  on the crawl server) is published.
