#!/usr/bin/env bash
# Writes hub.txt, the entry Hub reads to install and update Sözlük on Windows (mdhub format 1),
# for the setup program SETUP-EXE of VERSION. NOTES is the one-line English summary Hub shows.
#
#   tools/write-hub.sh VERSION SETUP-EXE NOTES OUT-FILE
#
# The uninstall key is installer/sozluk.iss's AppId (never changed). The file is expected where
# the release of tag v<VERSION> serves it; tools/write-update-manifest.sh checks the two agree.
set -euo pipefail
usage="usage: write-hub.sh VERSION SETUP-EXE NOTES OUT-FILE"
version="${1:?$usage}"
setup="${2:?$usage}"
notes="${3:?$usage}"
out="${4:?$usage}"
fail() { echo "write-hub: $*" >&2; exit 1; }
printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$' || fail "bad version $version"
name="Sozluk-Setup-$version.exe"
[ -s "$setup" ] || fail "$setup does not exist or is empty"
[ "$(basename "$setup")" = "$name" ] || fail "the setup is $(basename "$setup"), not $name"
notes="$(printf '%s' "$notes" | tr '\r\n' '  ' | sed 's/  */ /g; s/^ //; s/ $//')"
[ -n "$notes" ] || fail "empty notes"
here="$(cd "$(dirname "$0")/.." && pwd)"
guid="$(sed -n 's/^AppId={{\([0-9A-F-]*\)}.*/\1/p' "$here/installer/sozluk.iss" | tr -d '\r')"
[ -n "$guid" ] || fail "no AppId in installer/sozluk.iss"
if command -v shasum > /dev/null; then hash="$(shasum -a 256 "$setup" | cut -d' ' -f1)"; else hash="$(sha256sum "$setup" | cut -d' ' -f1)"; fi
size="$(wc -c < "$setup" | tr -d '[:space:]')"
base="https://github.com/Kaan88/tdk-sozluk-rs/releases/download/v$version"
mkdir -p "$(dirname "$out")"
cat > "$out" <<EOF
hub: 1
app: sozluk
version: $version
date: $(date -u +%Y-%m-%d)
notes: $notes
windows-x86_64.kind: setup
windows-x86_64.exe: sozluk.exe
windows-x86_64.uninstall: {$guid}_is1
windows-x86_64.wait: sozluk.exe
windows-x86_64.setup: $name
windows-x86_64.setup.url: $base/$name
windows-x86_64.setup.sha256: $hash
windows-x86_64.setup.size: $size
windows-x86_64.setup.silent: /VERYSILENT /SUPPRESSMSGBOXES /NORESTART
windows-x86_64.setup.scope: user
EOF
cat "$out"
