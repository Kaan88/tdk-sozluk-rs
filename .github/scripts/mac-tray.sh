#!/usr/bin/env bash
# Run from the repository root, on macOS with a graphical session (CI's macos-15 runner). Builds
# Sözlük (debug) into a throwaway bundle, runs it with --demo (settings neither read nor written),
# turns the tray switches on with posted clicks, and walks the ways out of the window and back:
# the close and minimise buttons, `open` (the reopen Apple Event), the menu bar icon, its menu,
# and Command-Q; photographs the menu bar icon in light and dark mode. Pictures and output go to target/mac-tray for a person to look at; a step whose
# window is not there, or not gone, as expected fails the script at the end.
set -u

out="$PWD/target/mac-tray"
rm -rf "$out"
mkdir -p "$out"

cargo build --locked || exit 1
app="$out/SozlukTray.app"
mkdir -p "$app/Contents/MacOS"
cp target/debug/sozluk "$app/Contents/MacOS/sozluk" || exit 1
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>com.kaan88.sozluk.traytest</string>
  <key>CFBundleName</key><string>SozlukTray</string>
  <key>CFBundleExecutable</key><string>sozluk</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

# Posted events: `input click|right X Y` in screen points, `input key CODE`, `input cmd CODE`.
cat > "$out/input.swift" <<'SWIFT'
import CoreGraphics
import Foundation
let a = CommandLine.arguments
let what = a[1]
func post(_ e: CGEvent?) {
    e?.post(tap: .cghidEventTap)
    usleep(200_000)
}
if what == "key" || what == "cmd" {
    let code = CGKeyCode(UInt16(a[2])!)
    for down in [true, false] {
        let e = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
        if what == "cmd" { e?.flags = .maskCommand }
        post(e)
    }
} else {
    let point = CGPoint(x: Double(a[2])!, y: Double(a[3])!)
    let right = what == "right"
    let button: CGMouseButton = right ? .right : .left
    let types: [CGEventType] = [.mouseMoved, right ? .rightMouseDown : .leftMouseDown, right ? .rightMouseUp : .leftMouseUp]
    for type in types {
        post(CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: button))
    }
}
SWIFT
swiftc -o "$out/input" "$out/input.swift" || exit 1
input="$out/input"

status=0
pid=""
app_pids() { pgrep -f "SozlukTray.app/Contents/MacOS/sozluk"; }
ax() {
    osascript -e "tell application \"System Events\" to tell (first process whose unix id is $pid)
$1
end tell" 2>> "$out/osascript.txt"
}
windows() { ax 'return count of windows'; }
minimised() { ax 'return value of attribute "AXMinimized" of window 1'; }
frontmost() { osascript -e 'tell application "System Events" to return unix id of first process whose frontmost is true' 2>> "$out/osascript.txt"; }
centre() { # of the element the AppleScript expression names
    ax "set e to $1
    set p to position of e
    set s to size of e
    return (((item 1 of p) + (item 1 of s) / 2) as integer as text) & \" \" & (((item 2 of p) + (item 2 of s) / 2) as integer as text)"
}
shot() { screencapture -x "$out/$1.png"; }
check() { # name, expected, got
    if [[ "$2" == "$3" ]]; then
        echo "ok: $1 ($3)"
    else
        echo "FAILED: $1: expected $2, got ${3:-nothing}"
        status=1
    fi
}
# Logical points from the window's top left (the title bar is drawn over the content).
click_in_window() {
    local at wx wy
    at=$(ax 'set p to position of window 1
    return ((item 1 of p) as text) & " " & ((item 2 of p) as text)')
    read -r wx wy <<< "$at"
    echo "window at $wx $wy"
    "$input" click $((wx + $1)) $((wy + $2))
    sleep 1
}
title_button() { # AXCloseButton or AXMinimizeButton
    local at
    at=$(centre "first button of window 1 whose subrole is \"$1\"")
    echo "$1 at ${at:-unknown}"
    "$input" click $at
    sleep 3
}
icon() { # click or right
    local at
    at=$(centre 'menu bar item 1 of menu bar 2')
    echo "the icon at ${at:-unknown}"
    "$input" "$1" $at
    sleep 3
}
elsewhere() {
    osascript -e 'tell application "Finder" to activate' 2>> "$out/osascript.txt"
    sleep 1
}
start() {
    open --stdout "$out/stdout.txt" --stderr "$out/stderr.txt" "$app" --args --demo --tab settings || exit 1
    sleep 8
    pid=$(app_pids | head -n1)
    echo "started: process $pid, windows $(windows)"
    sleep 2
}
# The two switches' rows, unscrolled, in the compact window (420 x 660) of the settings tab. The tray
# rows are the first group of the switches card, under the Appearance card (src/draw.rs): the page
# starts at y 126 (title bar, search bar, tabs), 12 of padding and the SETTINGS label (22), the Appearance
# card 124 without a backdrop (macOS) and 12 of gap: the switches card is at y 296; its head is
# 6 + 30, and each row is 44 high: the rows are 332-376 and 376-420, their middles 354 and 398.
close_switch() { click_in_window 375 354; }
min_switch() { click_in_window 375 398; }
gone() { # name: whether the process ended
    sleep 3
    if kill -0 "$pid" 2> /dev/null; then
        check "$1" "ended" "running"
        shot "still-running-$pid"
        sample "$pid" 2 -file "$out/sample-$pid.txt" > /dev/null 2>&1
        kill "$pid"
        sleep 2
    else
        check "$1" "ended" "ended"
    fi
}

# The menu bar around the icon, and the whole screen, with the menu closed and open: for the
# person to see that the glyph takes the menu bar's colour.
bar() { # name
    local x y
    read -r x y <<< "$(centre 'menu bar item 1 of menu bar 2')"
    screencapture -x -R "$((x - 40)),0,80,24" "$out/$1.png"
}
bar_pictures() { # light or dark
    bar "bar-$1"
    shot "screen-$1"
    icon right
    bar "bar-$1-menu-open"
    shot "screen-$1-menu-open"
    "$input" key 53
    sleep 1
}
dark() { # true or false
    osascript -e "tell application \"System Events\" to tell appearance preferences to set dark mode to $1" 2>> "$out/osascript.txt"
}

start
shot 01-settings
close_switch
shot 02-close-to-tray-on
check "an icon in the menu bar" 1 "$(ax 'return count of menu bar items of menu bar 2')"

title_button AXCloseButton
shot 03-closed-to-tray
check "close button: the window is gone" 0 "$(windows)"
check "close button: the process stays" "$pid" "$(app_pids)"

elsewhere
open "$app"
sleep 4
shot 04-reopened
check "reopen: the window is back" 1 "$(windows)"
check "reopen: one process" "$pid" "$(app_pids)"
check "reopen: it is the front application" "$pid" "$(frontmost)"

title_button AXCloseButton
elsewhere
icon click
shot 05-icon-click-shows
check "icon click: the window is back" 1 "$(windows)"
check "icon click: it is the front application" "$pid" "$(frontmost)"
icon click
shot 06-icon-click-hides
check "second icon click: the window is gone" 0 "$(windows)"
icon right
shot 07-menu
"$input" key 53
sleep 1

bar_pictures light
if dark true; then
    sleep 5
    echo "dark mode: $(defaults read -g AppleInterfaceStyle 2>&1)"
    bar_pictures dark
    dark false
    sleep 3
else
    echo "dark mode could not be set; no dark pictures"
fi
elsewhere
icon click

min_switch
shot 08-both-on
title_button AXMinimizeButton
sleep 2
shot 09-minimised-to-tray
check "minimise button, switch on: no window left, minimised or not" 0 "$(windows)"
elsewhere
icon click
sleep 3
shot 10-back-from-minimise
check "after minimise to tray, icon click: the window is back" 1 "$(windows)"
check "and is not minimised" false "$(minimised)"
check "and it is the front application" "$pid" "$(frontmost)"

title_button AXMinimizeButton
sleep 2
check "minimised to the tray again" 0 "$(windows)"
elsewhere
open "$app"
sleep 5
shot 11-reopened-after-minimise
check "after minimise to tray, reopen: the window is back" 1 "$(windows)"
check "and is not minimised" false "$(minimised)"
check "and it is the front application" "$pid" "$(frontmost)"

min_switch
title_button AXMinimizeButton
shot 12-minimised-to-dock
check "minimise button, switch off: minimised" true "$(minimised)"
elsewhere
open "$app"
sleep 4
shot 13-reopened-from-dock
check "reopen of a minimised window: not minimised" false "$(minimised)"

title_button AXMinimizeButton
elsewhere
icon click
shot 13b-icon-click-from-dock
check "icon click on a window in the Dock: not minimised" false "$(minimised)"
check "and it is the front application" "$pid" "$(frontmost)"

# Command-Q with the window on screen and close-to-tray on, then with the window in the tray.
"$input" cmd 12
gone "Command-Q with the window shown"

start
close_switch
title_button AXCloseButton
check "closed to the tray before Command-Q" 0 "$(windows)"
echo "front application $(frontmost), ours $pid"
shot 14-hidden-before-quit
"$input" cmd 12
gone "Command-Q with the window in the tray"

# The tray menu's second item (Down, Down, Return), with the window shown and in the tray.
menu_quit() {
    icon right
    shot "$1"
    "$input" key 125
    "$input" key 125
    shot "$1-chosen"
    "$input" key 36
}
start
close_switch
menu_quit 15-menu-window-shown
gone "the tray menu's Quit with the window shown"

start
close_switch
title_button AXCloseButton
menu_quit 16-menu-window-in-tray
gone "the tray menu's Quit with the window in the tray"

# The application menu's Quit item, with the window shown.
start
close_switch
ax 'set m to menu 1 of menu bar item 2 of menu bar 1
    click menu bar item 2 of menu bar 1
    delay 1
    click (first menu item of m whose name begins with "Quit")' > /dev/null
gone "the application menu's Quit"

# The close button with the switches off quits, as before.
start
title_button AXCloseButton
gone "close button with close-to-tray off"

for p in $(app_pids); do kill "$p"; done
rm -rf "$app" "$out/input"
echo "--- stderr"
cat "$out/stderr.txt"
echo "--- osascript"
cat "$out/osascript.txt" 2> /dev/null
exit "$status"
