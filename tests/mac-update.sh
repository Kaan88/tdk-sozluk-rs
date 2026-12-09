#!/usr/bin/env bash
# The macOS self-update, whole, on a runner (after mdview's tests/mac-update.sh): the application
# is packaged as the release is (tools/package-dmg.sh), a copy of it is installed in a folder this
# user can write, and a server on this machine (HTTPS, because the updater fetches nothing else)
# offers it version 99.0.0: the same binaries packaged under that number, so the bundle's version
# says which one is in place. The server's certificate is signed by a throwaway authority that the
# system is told to trust for the run.
#
#   * refused, with the installed copy left as it was and still starting: a wrong SHA-256, a
#     wrong size, and a folder that cannot be written;
#   * `--install-update`: the swap, the new version's Info.plist and signature, no quarantine
#     mark, and the restart through LaunchServices, which then removes the old copy;
#   * the window: the look at launch (and none with the setting off), with screenshots of the
#     Settings card. A release build reads the manifest variable in its window only with
#     `--update-manifest-env`, and that the variable alone changes nothing is checked too.
#
#   tests/mac-update.sh <out-dir>
# Each run leaves its logs, pictures and test bundles in a fresh run.* child of out-dir.
set -euo pipefail
if [ "${GITHUB_ACTIONS:-}" != true ] || [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ]; then
    echo "FAIL this test trusts a certificate and writes in the home folder: GitHub-hosted macOS runners only"
    exit 1
fi
cd "$(dirname "$0")/.."
mkdir -p "$1"
out="$(cd "$1" && pwd)"
# The workflow caches target/, so out-dir can hold an earlier run.
out="$(mktemp -d "$out/run.XXXXXXXX")"
echo "work folder: $out"
mkdir -p "$out/old" "$out/new" "$out/srv" "$out/apps"
port=8443
base="https://localhost:$port"
newer=99.0.0
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
bundle="Sözlük.app"
apps="$out/apps"
app="$apps/$bundle"
exe="$app/Contents/MacOS/sozluk"
profile="$HOME/Library/Application Support/sozluk"
fail() { echo "FAIL $*"; exit 1; }
pass() { echo "PASS $*"; }

server=""
ca=/etc/ssl/cert.pem
ca_saved=""
cert_hash=""
running=""
cleanup() {
    [ -z "$running" ] || kill "$running" 2>/dev/null || true
    pkill -f "$apps/" 2>/dev/null || true
    [ -z "$server" ] || kill "$server" 2>/dev/null || true
    chmod 755 "$apps" 2>/dev/null || true
    if [ -n "$ca_saved" ]; then
        sudo cp "$ca_saved" "$ca" || echo "could not remove the temporary test authority" >&2
    fi
    if [ -n "$cert_hash" ]; then
        sudo security delete-certificate -Z "$cert_hash" /Library/Keychains/System.keychain ||
            echo "could not remove the temporary test authority from the keychain" >&2
    fi
}
trap cleanup EXIT

# ---- the server ------------------------------------------------------------------------------
# First, so that a certificate the system will not take fails before the long build.

openssl="$(command -v openssl)"
if [ "$openssl" = /usr/bin/openssl ]; then
    for p in /opt/homebrew/opt/openssl@3/bin/openssl /usr/local/opt/openssl@3/bin/openssl; do
        [ -x "$p" ] && openssl="$p" && break
    done
fi
tls="$out/tls"
mkdir -p "$tls"
# An authority of its own and a server certificate it signs: a certificate that signs itself
# was refused by the runner's curl ("self signed certificate").
printf '%s\n' '[req]' 'distinguished_name=dn' 'prompt=no' 'x509_extensions=v3' \
    '[dn]' 'CN=Sozluk update test authority' \
    '[v3]' 'basicConstraints=critical,CA:true' 'keyUsage=critical,keyCertSign,cRLSign' \
    'subjectKeyIdentifier=hash' > "$tls/ca.cnf"
printf '%s\n' 'basicConstraints=critical,CA:false' 'keyUsage=critical,digitalSignature,keyEncipherment' \
    'extendedKeyUsage=serverAuth' 'subjectAltName=DNS:localhost,IP:127.0.0.1' > "$tls/leaf.ext"
"$openssl" req -x509 -newkey rsa:2048 -nodes -sha256 -days 2 -config "$tls/ca.cnf" \
    -keyout "$tls/ca.key" -out "$tls/ca.pem"
"$openssl" req -new -newkey rsa:2048 -nodes -subj /CN=localhost -keyout "$tls/leaf.key" -out "$tls/leaf.csr"
"$openssl" x509 -req -sha256 -days 2 -in "$tls/leaf.csr" -CA "$tls/ca.pem" -CAkey "$tls/ca.key" \
    -set_serial 2 -extfile "$tls/leaf.ext" -out "$tls/leaf.pem"
cat > "$out/serve.py" <<'PY'
import functools, http.server, ssl, sys
root, cert, key, port = sys.argv[1:5]
handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=root)
srv = http.server.ThreadingHTTPServer(("127.0.0.1", int(port)), handler)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(cert, key)
srv.socket = ctx.wrap_socket(srv.socket, server_side=True)
srv.serve_forever()
PY
python3 -I "$out/serve.py" "$out/srv" "$tls/leaf.pem" "$tls/leaf.key" "$port" > "$out/server.log" 2>&1 &
server=$!
echo probe > "$out/srv/probe"
# /usr/bin/curl by name: it is built from the same libcurl the application loads.
trusted() { /usr/bin/curl -sSf "$base/probe" > /dev/null; }
for _ in $(seq 1 40); do /usr/bin/curl -sk -o /dev/null "$base/probe" && break; sleep 0.25; done
/usr/bin/curl -sSf --cacert "$tls/ca.pem" "$base/probe" > /dev/null || fail "the test certificate does not verify"
# The file the system's curl names as its authorities; then the System keychain, if need be.
cp "$ca" "$out/system-ca.pem"
ca_saved="$out/system-ca.pem"
{ echo; cat "$tls/ca.pem"; } | sudo tee -a "$ca" > /dev/null
if trusted; then
    echo "the test authority is trusted through $ca"
else
    fingerprint="$("$openssl" x509 -in "$tls/ca.pem" -noout -fingerprint -sha1)"
    cert_hash="${fingerprint##*=}"
    cert_hash="${cert_hash//:/}"
    sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain "$tls/ca.pem"
    if ! trusted; then
        /usr/bin/curl --version
        /usr/bin/curl -v "$base/probe" || true
        fail "the system does not trust the test server"
    fi
    echo "the test authority is trusted through the System keychain"
fi

# ---- the packages ----------------------------------------------------------------------------

[ ! -e "$profile" ] || fail "$profile exists: this test needs a fresh home"
tools/package-dmg.sh
ditto "target/dmg/$bundle" "$out/old/$bundle"
manifest=target/dmg/sozluk-update-macos.txt
grep -qx "version: $version" "$manifest" || fail "the manifest is not of $version"
grep -qx "macos-aarch64.url: https://github.com/Kaan88/tdk-sozluk-rs/releases/download/v$version/Sozluk-$version-macos.zip" "$manifest" ||
    fail "the manifest does not name the release's zip"
ditto -x -k "target/dmg/Sozluk-$version-macos.zip" "$out/unzipped"
codesign --verify --deep --strict "$out/unzipped/$bundle" || fail "the zipped bundle's signature does not hold"
[ "$(lipo -archs "$out/unzipped/$bundle/Contents/MacOS/sozluk" | wc -w | tr -d ' ')" = 2 ] || fail "the zipped bundle is not universal"
pass "the package: a zip of the signed universal bundle and its manifest"

SKIP_BUILD=1 tools/package-dmg.sh "$newer"
ditto "target/dmg/$bundle" "$out/new/$bundle"
# Marked as a file from the Internet is, to see the update take the mark off.
mark="0081;00000000;Safari;"
xattr -w com.apple.quarantine "$mark" "$out/new/$bundle"
xattr -w com.apple.quarantine "$mark" "$out/new/$bundle/Contents/MacOS/sozluk"
zip="$out/srv/Sozluk-$newer-macos.zip"
ditto -c -k --keepParent "$out/new/$bundle" "$zip"
ditto -x -k "$zip" "$out/marked"
xattr -r "$out/marked" | grep -q com.apple.quarantine || fail "the test zip carries no quarantine mark"
UPDATE_BASE_URL="$base" tools/write-macos-manifest.sh "$newer" "$zip" "$out/srv"
good="$out/srv/sozluk-update-macos.txt"
/usr/bin/curl -sSf "$base/sozluk-update-macos.txt" | cmp - "$good" || fail "the server does not serve the manifest"
size="$(wc -c < "$zip" | tr -d '[:space:]')"
sed "s/\.sha256: .*/.sha256: $(printf '0%.0s' {1..64})/" "$good" > "$out/srv/bad-sha.txt"
sed "s/\.size: .*/.size: $((size + 1))/" "$good" > "$out/srv/bad-size.txt"
cp "$good" "$out/srv/window.txt"
cp "$good" "$out/srv/switched-off.txt"

# ---- the installed copy ----------------------------------------------------------------------

# Nothing from the network but the update: no dictionary, no live lookups, no look at launch.
settings() {
    mkdir -p "$profile"
    printf '%s\n' auto_dict=0 live=0 "$@" > "$profile/settings.ini"
}
settings update_check=0

fresh() {
    chmod 755 "$apps"
    rm -rf "$apps"
    mkdir -p "$apps"
    ditto "$out/old/$bundle" "$app"
}
bundle_version() { /usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$1/Contents/Info.plist"; }
# Runs --install-update with the manifest $1; the code in $code, the output in $out/$2.log.
update() {
    code=0
    SOZLUK_UPDATE_MANIFEST="$base/$1" "$exe" --install-update > "$out/$2.log" 2>&1 || code=$?
    cat "$out/$2.log"
}
# The window opens and stays: the copy starts.
starts() {
    "$exe" --demo > "$out/starts.log" 2>&1 &
    running=$!
    sleep 4
    kill -0 "$running" 2>/dev/null || { cat "$out/starts.log"; fail "$1: the copy does not start"; }
    kill "$running"
    wait "$running" 2>/dev/null || true
    running=""
}
untouched() {
    [ "$(bundle_version "$app")" = "$version" ] || fail "$1: the installed copy was changed"
    codesign --verify --deep --strict "$app" || fail "$1: the installed copy's signature does not hold"
    [ "$(ls -A "$apps")" = "$bundle" ] || fail "$1: something was left beside the app: $(ls -A "$apps")"
    starts "$1"
    pass "$1: refused, and the installed copy is as it was and starts"
}

fresh
update bad-sha.txt bad-sha
[ "$code" = 1 ] || fail "bad sha: --install-update exited with $code"
grep -q "does not match its SHA-256" "$out/bad-sha.log" || fail "bad sha: not the reason given"
untouched "bad sha"

fresh
update bad-size.txt bad-size
[ "$code" = 1 ] || fail "bad size: --install-update exited with $code"
grep -q "bytes long, not the $((size + 1))" "$out/bad-size.log" || fail "bad size: not the reason given"
untouched "bad size"

fresh
chmod 555 "$apps"
update sozluk-update-macos.txt read-only
[ "$code" = 1 ] || fail "read-only folder: --install-update exited with $code"
grep -q "Move the app to the Applications folder" "$out/read-only.log" || fail "read-only folder: not the reason given"
untouched "read-only folder"

# ---- the update, as --install-update does it -------------------------------------------------

fresh
update sozluk-update-macos.txt install
[ "$code" = 0 ] || fail "--install-update exited with $code"
grep -q "installed Sözlük $newer" "$out/install.log" || fail "nothing was installed"
[ "$(bundle_version "$app")" = "$newer" ] || fail "the bundle was not replaced"
codesign --verify --deep --strict "$app" || fail "the new bundle's signature does not hold"
[ -x "$exe" ] || fail "the executable lost its executable bit"
if xattr -r "$app" | grep -q com.apple.quarantine; then fail "the new bundle carries a quarantine mark"; fi
[ ! -e "$app.new" ] && [ ! -e "$app.zip" ] && [ ! -e "$app.unzip" ] || fail "staging files were left behind"
[ ! -e "$apps/.$bundle.update-lock" ] || fail "the lock file was left behind"
pass "the update replaced the bundle: $newer, signed, no quarantine mark"

# The restart: a new process of the installed bundle, started through LaunchServices. Its launch
# removes the old copy the update set aside.
restarted() { pgrep -f -- "apps/.*/Contents/MacOS/sozluk --restarted" | head -n1 || true; }
pid=""
for _ in $(seq 1 60); do
    pid="$(restarted)"
    [ -n "$pid" ] && break
    sleep 0.25
done
[ -n "$pid" ] || fail "the new version was not started"
running="$pid"
ps -o args= -p "$pid"
for _ in $(seq 1 60); do
    [ ! -e "$app.old" ] && break
    sleep 0.25
done
[ ! -e "$app.old" ] || fail "the new version did not remove the old copy"
sleep 3
kill -0 "$pid" 2>/dev/null || fail "the new version did not stay up"
screencapture -x "$out/restarted.png" || echo "no screen capture"
kill "$pid"
running=""
sleep 1
pass "the new version started by itself and removed the old copy"

# ---- the window ------------------------------------------------------------------------------

window_of() {
    swift -e 'import CoreGraphics
let pid = Int32(CommandLine.arguments[1])!
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
for w in list where (w[kCGWindowOwnerPID as String] as? Int32) == pid && (w[kCGWindowLayer as String] as? Int) == 0 {
    let b = w[kCGWindowBounds as String] as! [String: CGFloat]
    print(w[kCGWindowNumber as String]!, Int(b["X"]!), Int(b["Y"]!), Int(b["Width"]!), Int(b["Height"]!))
    break
}' "$1"
}
# Opens the window on the Settings tab with the manifest $1 and takes its picture as $2. $trial is
# the flag that lets the window read the manifest from the variable; empty, it is not given.
trial=--update-manifest-env
open_settings() {
    # 330 px brings the switches card's Güncellemeler group (the app update's state, its switch and
    # buttons) to the top of the page on macOS, which has no backdrop row.
    # shellcheck disable=SC2086
    SOZLUK_UPDATE_MANIFEST="$base/$1" "$exe" $trial --tab settings --scroll 330 > "$out/$2.log" 2>&1 &
    running=$!
    sleep 8
    kill -0 "$running" 2>/dev/null || { cat "$out/$2.log"; fail "$2: the window did not stay up"; }
    read -r wid wx wy ww wh <<< "$(window_of "$running")"
    echo "$2: window $wid at $wx,$wy ${ww}x$wh"
    screencapture -x -o -l "$wid" "$out/$2.png" || echo "no window capture"
}
close_window() {
    kill "$running" 2>/dev/null || true
    wait "$running" 2>/dev/null || true
    running=""
}
asked() { grep -c "GET /$1 " "$out/server.log" || true; }

fresh
window="full=1 full_w=1000 full_h=720 x=20 y=40"
settings update_check=0 $window
before="$(asked switched-off.txt)"
open_settings switched-off.txt switched-off
close_window
[ "$(asked switched-off.txt)" = "$before" ] || fail "it looked at launch with the setting off"
pass "no look at launch with the setting off"

settings update_check=1 $window
before="$(asked window.txt)"
trial=""
open_settings window.txt variable-alone
close_window
trial=--update-manifest-env
[ "$(asked window.txt)" = "$before" ] || fail "the variable alone chose the window's manifest"
pass "the variable alone does not point the window at another manifest"

open_settings window.txt available
close_window
[ "$(asked window.txt)" -ge 1 ] || fail "the window did not look at launch"
[ "$(bundle_version "$app")" = "$version" ] || fail "a look installed something"
pass "the window looked at launch and installed nothing by itself"

settings update_check=1 $window
chmod 555 "$apps"
open_settings window.txt blocked
close_window
chmod 755 "$apps"

echo "all passed"
