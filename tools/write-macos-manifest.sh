#!/usr/bin/env bash
# Writes sozluk-update-macos.txt, the manifest a macOS Sözlük reads from the latest release to
# update itself (see src/update.rs; the grammar is mdshared-app's update.rs), and checks it
# against the zip it describes. Both macOS entries name the same universal zip.
#
#   tools/write-macos-manifest.sh VERSION ZIP OUT-DIR
#
# The zip is expected where the release of tag v<VERSION> will serve it; UPDATE_BASE_URL names
# another folder (the update test serves one from the runner itself).
set -euo pipefail
version="${1:?usage: write-macos-manifest.sh VERSION ZIP OUT-DIR}"
zip="${2:?the zip of the bundle}"
out="${3:?the folder to write into}"
fail() { echo "write-macos-manifest: $*" >&2; exit 1; }
printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$' || fail "bad version $version"
[ -f "$zip" ] || fail "$zip does not exist"
name="$(basename "$zip")"
printf '%s' "$name" | LC_ALL=C grep -Eq '^[A-Za-z0-9._-]{1,128}$' || fail "bad asset name $name"
base="${UPDATE_BASE_URL:-https://github.com/Kaan88/tdk-sozluk-rs/releases/download/v$version}"
sha() {
    if command -v shasum > /dev/null; then shasum -a 256 "$1"; else sha256sum "$1"; fi | cut -d' ' -f1
}
hash="$(sha "$zip")"
size="$(wc -c < "$zip" | tr -d '[:space:]')"
manifest="$out/sozluk-update-macos.txt"
mkdir -p "$out"
{
    echo "manifest: 1"
    echo "version: $version"
    for platform in macos-aarch64 macos-x86_64; do
        echo "$platform.asset: $name"
        echo "$platform.url: $base/$name"
        echo "$platform.sha256: $hash"
        echo "$platform.size: $size"
    done
} > "$manifest"
[ "$(wc -c < "$manifest")" -le 8192 ] || fail "manifest larger than 8 KiB"
[ "$(grep -c -x "macos-[a-z0-9_]*\.sha256: $hash" "$manifest")" = 2 ] || fail "the hashes do not match $zip"
cat "$manifest"
