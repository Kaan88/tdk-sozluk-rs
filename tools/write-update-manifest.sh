#!/usr/bin/env bash
# Writes sozluk-update.txt, the manifest the Windows and Linux Sözlük read from the latest release
# to update themselves (see src/update.rs; the grammar is mdshared-app's update.rs, manifest
# format 1), and checks it against the files it describes. The Linux entry names the AppImage;
# the Windows entry, only when the setup is given, names the Inno Setup installer. macOS has a
# manifest of its own (tools/write-macos-manifest.sh).
#
#   tools/write-update-manifest.sh VERSION OUT-DIR APPIMAGE [SETUP-EXE [HUB-TXT]]
#
# HUB-TXT is the release's hub.txt, which Hub reads to install the same setup: when it is given
# it must name this very setup and carry its hash, so the two cannot drift apart. The files are
# expected where the release of tag v<VERSION> will serve them; UPDATE_BASE_URL names another
# folder (the update test serves one from the runner itself).
set -euo pipefail
usage="usage: write-update-manifest.sh VERSION OUT-DIR APPIMAGE [SETUP-EXE [HUB-TXT]]"
version="${1:?$usage}"
out="${2:?$usage}"
appimage="${3:?$usage}"
setup="${4:-}"
hub="${5:-}"
fail() { echo "write-update-manifest: $*" >&2; exit 1; }
printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$' || fail "bad version $version"
[ -z "$hub" ] || [ -n "$setup" ] || fail "a hub.txt needs the setup it describes"
base="${UPDATE_BASE_URL:-https://github.com/Kaan88/tdk-sozluk-rs/releases/download/v$version}"
sha() {
    if command -v shasum > /dev/null; then shasum -a 256 "$1"; else sha256sum "$1"; fi | cut -d' ' -f1
}
# check_name FILE WANT: the file exists and is named exactly as the release will serve it.
check_name() {
    [ -f "$1" ] || fail "$1 does not exist"
    printf '%s' "$(basename "$1")" | LC_ALL=C grep -Eq '^[A-Za-z0-9._-]{1,128}$' || fail "bad asset name $(basename "$1")"
    [ "$(basename "$1")" = "$2" ] || fail "the asset is $(basename "$1"), not $2"
    [ -s "$1" ] || fail "$1 is empty"
}
# entry PLATFORM FILE: the four manifest lines of one file.
entry() {
    echo "$1.asset: $(basename "$2")"
    echo "$1.url: $base/$(basename "$2")"
    echo "$1.sha256: $(sha "$2")"
    echo "$1.size: $(wc -c < "$2" | tr -d '[:space:]')"
}
check_name "$appimage" "Sozluk-$version-x86_64.AppImage"
app_hash="$(sha "$appimage")"
setup_hash=""
if [ -n "$setup" ]; then
    check_name "$setup" "Sozluk-Setup-$version.exe"
    setup_hash="$(sha "$setup")"
fi
if [ -n "$hub" ]; then
    [ -f "$hub" ] || fail "$hub does not exist"
    hub_hash="$(sed -n 's/^windows-x86_64\.setup\.sha256:[[:space:]]*//p' "$hub" | tr -d '[:space:]')"
    hub_name="$(sed -n 's/^windows-x86_64\.setup:[[:space:]]*//p' "$hub" | tr -d '[:space:]')"
    [ "$hub_hash" = "$setup_hash" ] || fail "hub.txt's setup hash (${hub_hash:-none}) is not the setup's ($setup_hash)"
    [ "$hub_name" = "$(basename "$setup")" ] || fail "hub.txt names ${hub_name:-nothing}, not $(basename "$setup")"
fi

manifest="$out/sozluk-update.txt"
mkdir -p "$out"
{
    echo "manifest: 1"
    echo "version: $version"
    if [ -n "$setup" ]; then entry windows-x86_64 "$setup"; fi
    entry linux-x86_64 "$appimage"
} > "$manifest"
[ "$(wc -c < "$manifest")" -le 8192 ] || { rm -f "$manifest"; fail "manifest larger than 8 KiB"; }
[ "$(grep -c -x "linux-x86_64.sha256: $app_hash" "$manifest")" = 1 ] || { rm -f "$manifest"; fail "the AppImage's hash line is missing"; }
if [ -n "$setup" ]; then
    [ "$(grep -c -x "windows-x86_64.sha256: $setup_hash" "$manifest")" = 1 ] || { rm -f "$manifest"; fail "the setup's hash line is missing"; }
fi
cat "$manifest"
