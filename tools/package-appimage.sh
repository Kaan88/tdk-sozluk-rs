#!/usr/bin/env bash
# Builds the release binary and packs it as an AppImage: target/appimage/Sozluk-<version>-x86_64.AppImage
# Usage (Linux x86_64, from anywhere): tools/package-appimage.sh [version]
#   version defaults to the one in Cargo.toml. SKIP_BUILD=1 reuses an existing target/release/sozluk.
# Needs: cargo (see README for the build libraries), curl, sha256sum. appimagetool and the AppImage
# runtime are downloaded once into target/appimage/cache, pinned by version and checked by SHA-256.
# The AppImage bundles only the binary and its icon; libc, X11, xkbcommon and fontconfig/freetype
# come from the host, as the AppImage guidelines expect.
set -euo pipefail
cd "$(dirname "$0")/.."

TOOL_VERSION=1.9.1
TOOL_SHA256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
RUNTIME_VERSION=20251108
RUNTIME_SHA256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

version="${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)}"
[ -n "$version" ] || { echo "no version found in Cargo.toml" >&2; exit 1; }
[ "$(uname -s)-$(uname -m)" = "Linux-x86_64" ] || { echo "this script builds the x86_64 Linux package; run it on Linux x86_64" >&2; exit 1; }

out=target/appimage
cache=$out/cache
appdir=$out/Sozluk.AppDir
mkdir -p "$cache"

fetch() { # url sha256 file
    if ! { [ -f "$3" ] && echo "$2  $3" | sha256sum -c --quiet -; }; then
        curl -fsSL --retry 3 -o "$3" "$1"
        echo "$2  $3" | sha256sum -c --quiet -
    fi
}
fetch "https://github.com/AppImage/appimagetool/releases/download/$TOOL_VERSION/appimagetool-x86_64.AppImage" "$TOOL_SHA256" "$cache/appimagetool"
fetch "https://github.com/AppImage/type2-runtime/releases/download/$RUNTIME_VERSION/runtime-x86_64" "$RUNTIME_SHA256" "$cache/runtime-x86_64"
chmod +x "$cache/appimagetool"

[ -n "${SKIP_BUILD:-}" ] || cargo build --release --locked
[ -f target/release/sozluk ] || { echo "target/release/sozluk is missing" >&2; exit 1; }

rm -rf "$appdir"
mkdir -p "$appdir/usr/bin" "$appdir/usr/share/icons/hicolor/256x256/apps" "$appdir/usr/share/applications"
install -m 755 target/release/sozluk "$appdir/usr/bin/sozluk"
install -m 644 assets/icon-256.png "$appdir/usr/share/icons/hicolor/256x256/apps/sozluk.png"
install -m 644 assets/icon-256.png "$appdir/sozluk.png"
ln -s sozluk.png "$appdir/.DirIcon"

cat > "$appdir/sozluk.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Sözlük
GenericName=Dictionary
GenericName[tr]=Sözlük
Comment=Offline TDK Turkish dictionary
Comment[tr]=Çevrim dışı TDK Güncel Türkçe Sözlük
Exec=sozluk
Icon=sozluk
StartupWMClass=sozluk
Terminal=false
Categories=Office;Dictionary;
Keywords=dictionary;turkish;tdk;sözlük;
X-AppImage-Version=$version
DESKTOP
cp "$appdir/sozluk.desktop" "$appdir/usr/share/applications/sozluk.desktop"

# AppRun is a link to the executable, not a shell script: the toolkit's self-update (updater::
# install_and_restart) only updates an image whose AppRun, followed to its end, is the executable
# the process runs; a script or launcher of its own leaves the update unavailable. The old script
# only exec'd usr/bin/sozluk, so nothing is lost.
ln -s usr/bin/sozluk "$appdir/AppRun"

pkg="$out/Sozluk-$version-x86_64.AppImage"
rm -f "$pkg"
# --appimage-extract-and-run: appimagetool is itself an AppImage, and CI and containers have no FUSE.
ARCH=x86_64 "$cache/appimagetool" --appimage-extract-and-run --runtime-file "$cache/runtime-x86_64" "$appdir" "$pkg"
chmod +x "$pkg"
ls -l "$pkg"
