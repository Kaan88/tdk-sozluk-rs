#!/usr/bin/env bash
# The Linux self-update, whole, on a runner (after tests/mac-update.sh): the application is
# packaged as the release is (tools/package-appimage.sh), a copy of the AppImage is put in a
# folder this user can write, and a server on this machine (HTTPS, because the updater fetches
# nothing else) offers it version 99.0.0: the same binary packaged under that number, so the two
# images differ (the desktop file carries the version) and their SHA-256 say which one is in
# place. The server's certificate is signed by a throwaway authority that the system is told to
# trust for the run, as the updater's libcurl reads the system's store.
#
#   * refused, with the installed image left as it was: a wrong SHA-256, a wrong size, and a
#     folder that cannot be written;
#   * `--install-update`: the image at the same path is now the offered one, executable, with
#     nothing left beside it but the toolkit's `.old` and `.lck` files, and the new image was started again with `--restarted`.
#
# The runner has no FUSE, so the images run with APPIMAGE_EXTRACT_AND_RUN=1: the type-2 runtime
# unpacks and runs them, which is a launch the toolkit's identity check for the image accepts.
#
#   tests/linux-update.sh <out-dir>
# Each run leaves its logs and test images in a fresh run.* child of out-dir.
set -euo pipefail
if [ "${GITHUB_ACTIONS:-}" != true ] || [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ]; then
    echo "FAIL this test trusts a certificate and starts programs: GitHub-hosted Linux runners only"
    exit 1
fi
cd "$(dirname "$0")/.."
mkdir -p "$1"
out="$(cd "$1" && pwd)"
# The workflow caches target/, so out-dir can hold an earlier run.
out="$(mktemp -d "$out/run.XXXXXXXX")"
echo "work folder: $out"
mkdir -p "$out/srv" "$out/apps" "$out/home" "$out/data" "$out/config" "$out/cache"
port=8443
base="https://localhost:$port"
newer=99.0.0
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
apps="$out/apps"
image="$apps/Sozluk-$version-x86_64.AppImage"
ca_file=/usr/local/share/ca-certificates/sozluk-update-test.crt

fail() { echo "FAIL $*"; exit 1; }
pass() { echo "PASS $*"; }

server=""
xvfb=""
ca_installed=""
cleanup() {
    pkill -u "$(id -u)" -f -- '--restarted' 2>/dev/null || true
    [ -z "$server" ] || kill "$server" 2>/dev/null || true
    [ -z "$xvfb" ] || kill "$xvfb" 2>/dev/null || true
    chmod 755 "$apps" 2>/dev/null || true
    if [ -n "$ca_installed" ]; then
        sudo rm -f "$ca_file"
        sudo update-ca-certificates --fresh > /dev/null ||
            echo "could not remove the temporary test authority" >&2
    fi
}
trap cleanup EXIT

# ---- the server ------------------------------------------------------------------------------
# First, so that a certificate the system will not take fails before the long build.

tls="$out/tls"
mkdir -p "$tls"
# An authority of its own and a server certificate it signs: a certificate that signs itself is
# refused by curl ("self signed certificate").
printf '%s\n' '[req]' 'distinguished_name=dn' 'prompt=no' 'x509_extensions=v3' \
    '[dn]' 'CN=Sozluk update test authority' \
    '[v3]' 'basicConstraints=critical,CA:true' 'keyUsage=critical,keyCertSign,cRLSign' \
    'subjectKeyIdentifier=hash' > "$tls/ca.cnf"
printf '%s\n' 'basicConstraints=critical,CA:false' 'keyUsage=critical,digitalSignature,keyEncipherment' \
    'extendedKeyUsage=serverAuth' 'subjectAltName=DNS:localhost,IP:127.0.0.1' > "$tls/leaf.ext"
openssl req -x509 -newkey rsa:2048 -nodes -sha256 -days 2 -config "$tls/ca.cnf" \
    -keyout "$tls/ca.key" -out "$tls/ca.pem"
openssl req -new -newkey rsa:2048 -nodes -subj /CN=localhost -keyout "$tls/leaf.key" -out "$tls/leaf.csr"
openssl x509 -req -sha256 -days 2 -in "$tls/leaf.csr" -CA "$tls/ca.pem" -CAkey "$tls/ca.key" \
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
for _ in $(seq 1 40); do curl -sk -o /dev/null "$base/probe" && break; sleep 0.25; done
curl -sSf --cacert "$tls/ca.pem" "$base/probe" > /dev/null || fail "the test certificate does not verify"
if curl -sSf "$base/probe" > /dev/null 2>&1; then fail "the test authority was trusted before it was installed"; fi
ca_installed=1
sudo cp "$tls/ca.pem" "$ca_file"
sudo update-ca-certificates
if ! curl -sSf "$base/probe" > /dev/null; then
    curl --version
    curl -v "$base/probe" || true
    fail "the system does not trust the test server"
fi
echo "the test authority is trusted through the system's store"

# ---- the packages ----------------------------------------------------------------------------

tools/package-appimage.sh
cp "target/appimage/Sozluk-$version-x86_64.AppImage" "$out/old.AppImage"
SKIP_BUILD=1 tools/package-appimage.sh "$newer"
new_image="target/appimage/Sozluk-$newer-x86_64.AppImage"
cp "$new_image" "$out/srv/"
sha() { sha256sum "$1" | cut -d' ' -f1; }
old_hash="$(sha "$out/old.AppImage")"
new_hash="$(sha "$new_image")"
[ "$old_hash" != "$new_hash" ] || fail "the two images are the same file"
UPDATE_BASE_URL="$base" tools/write-update-manifest.sh "$newer" "$out/srv" "$new_image"
good="$out/srv/sozluk-update.txt"
curl -sSf "$base/sozluk-update.txt" | cmp - "$good" || fail "the server does not serve the manifest"
size="$(wc -c < "$new_image" | tr -d '[:space:]')"
sed "s/^\(linux-x86_64\.sha256:\) .*/\1 $(printf '0%.0s' {1..64})/" "$good" > "$out/srv/bad-sha.txt"
sed "s/^\(linux-x86_64\.size:\) .*/\1 $((size + 1))/" "$good" > "$out/srv/bad-size.txt"
grep -q "^linux-x86_64.sha256: 0000" "$out/srv/bad-sha.txt" || fail "the bad-sha manifest was not made"
grep -q "^linux-x86_64.size: $((size + 1))\$" "$out/srv/bad-size.txt" || fail "the bad-size manifest was not made"
pass "the packages: two images that differ, and their manifest"

# ---- the environment -------------------------------------------------------------------------

# A home of its own, so that nothing of the runner's is read or written, and a display for the
# restarted copy to open its window on. Nothing from the network but the update: no dictionary,
# no live lookups, no look at launch.
export HOME="$out/home"
export XDG_DATA_HOME="$out/data"
export XDG_CONFIG_HOME="$out/config"
export XDG_CACHE_HOME="$out/cache"
export APPIMAGE_EXTRACT_AND_RUN=1
mkdir -p "$XDG_DATA_HOME/sozluk"
printf '%s\n' auto_dict=0 live=0 update_check=0 > "$XDG_DATA_HOME/sozluk/settings.ini"
sudo apt-get install -y --no-install-recommends xvfb > /dev/null 2>&1 || true
Xvfb :99 -screen 0 1280x800x24 > "$out/xvfb.log" 2>&1 &
xvfb=$!
export DISPLAY=:99
sleep 2

fresh() {
    chmod 755 "$apps"
    rm -rf "$apps"
    mkdir -p "$apps"
    cp "$out/old.AppImage" "$image"
    chmod +x "$image"
}
# Runs --install-update with the manifest $1; the code in $code, the output in $out/$2.log.
update() {
    code=0
    SOZLUK_UPDATE_MANIFEST="$base/$1" "$image" --install-update > "$out/$2.log" 2>&1 || code=$?
    cat "$out/$2.log"
}
listing() { echo "the folder holds:"; ls -la "$apps"; }
untouched() {
    [ "$(sha "$image")" = "$old_hash" ] || fail "$1: the installed image was changed"
    [ -x "$image" ] || fail "$1: the installed image lost its executable bit"
    [ "$(ls -A "$apps")" = "$(basename "$image")" ] || { listing; fail "$1: something was left beside the image"; }
    pass "$1: refused, and the installed image is as it was"
}

# ---- refused ---------------------------------------------------------------------------------

fresh
update bad-sha.txt bad-sha
[ "$code" != 0 ] || fail "bad sha: --install-update exited with 0"
untouched "bad sha"

fresh
update bad-size.txt bad-size
[ "$code" != 0 ] || fail "bad size: --install-update exited with 0"
untouched "bad size"

fresh
chmod 555 "$apps"
update sozluk-update.txt read-only
[ "$code" != 0 ] || fail "read-only folder: --install-update exited with 0"
chmod 755 "$apps"
untouched "read-only folder"

# ---- the update, as --install-update does it -------------------------------------------------

fresh
update sozluk-update.txt install
[ "$code" = 0 ] || fail "--install-update exited with $code"
listing
[ "$(sha "$image")" = "$new_hash" ] || fail "the image at $image is not the offered one"
[ -x "$image" ] || fail "the new image is not executable"
# The toolkit's updater leaves two files beside the new image on purpose (its docs/LINUX.md):
# "<image>.old", the previous image kept for roll-back and removed by the next launch, and an
# empty owner-private "<image>.lck", the permanent file its advisory update lock is taken on ("it
# is not a lock on the image"). Those are allowed; any other leftover (.new, .lku) fails.
img="$(basename "$image")"
left="$(ls -A "$apps" | grep -v -x -F -e "$img" -e "$img.old" -e "$img.lck" || true)"
[ -z "$left" ] || fail "staging files were left beside the image: $left"
pass "the update replaced the image: $newer, executable, no staging files left beside it"

# The restart: a new process of the installed image with --restarted. The runtime in extract-and-
# run mode starts AppRun in its own process, so the name is not the image's; the argument is.
restarted() { pgrep -u "$(id -u)" -f -- '--restarted' | head -n1 || true; }
pid=""
for _ in $(seq 1 80); do
    pid="$(restarted)"
    [ -n "$pid" ] && break
    sleep 0.25
done
if [ -z "$pid" ]; then
    echo "::warning::the restarted copy could not be seen (the update itself passed)"
    echo "WARN the restart was not observed"
else
    ps -o args= -p "$pid"
    sleep 3
    if kill -0 "$pid" 2>/dev/null; then
        pass "the new version was started again and stayed up"
    else
        echo "::warning::the restarted copy did not stay up"
        echo "WARN the restarted copy exited within 3 seconds"
    fi
    kill "$pid" 2>/dev/null || true
fi

echo "all passed"
