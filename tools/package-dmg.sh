#!/usr/bin/env bash
# Builds a universal (Apple Silicon + Intel) Sözlük.app and packs it as a disk image:
# target/dmg/Sozluk-<version>.dmg
# Usage (macOS, from anywhere): tools/package-dmg.sh [version]
#   version defaults to the one in Cargo.toml. Needs cargo and rustup (it adds the two targets),
#   plus sips, iconutil, lipo, codesign and hdiutil, which macOS ships.
# The app is only ad-hoc signed (no certificate) and not notarised: Gatekeeper blocks the first
# open. Right-click the app and choose Open, or run: xattr -dr com.apple.quarantine /Applications/Sözlük.app
set -euo pipefail
cd "$(dirname "$0")/.."

version="${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)}"
[ -n "$version" ] || { echo "no version found in Cargo.toml" >&2; exit 1; }
[ "$(uname -s)" = "Darwin" ] || { echo "this script builds the macOS package; run it on a Mac" >&2; exit 1; }

# The oldest macOS the Rust aarch64 target supports; the Intel build is held to the same.
export MACOSX_DEPLOYMENT_TARGET=11.0
targets="aarch64-apple-darwin x86_64-apple-darwin"
out=target/dmg
app="$out/Sözlük.app"
stage="$out/stage"

if [ -z "${SKIP_BUILD:-}" ]; then
    for t in $targets; do
        rustup target add "$t"
        cargo build --release --locked --target "$t"
    done
fi
for t in $targets; do
    [ -f "target/$t/release/sozluk" ] || { echo "target/$t/release/sozluk is missing" >&2; exit 1; }
done

rm -rf "$app" "$stage" "$out/Sozluk.iconset" "$out/Sozluk-$version.dmg"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$stage"

lipo -create -output "$app/Contents/MacOS/sozluk" target/aarch64-apple-darwin/release/sozluk target/x86_64-apple-darwin/release/sozluk
chmod 755 "$app/Contents/MacOS/sozluk"

iconset="$out/Sozluk.iconset"
mkdir -p "$iconset"
for s in 16 32 128 256 512; do
    sips -z "$s" "$s" assets/icon-1024.png --out "$iconset/icon_${s}x${s}.png" > /dev/null
    sips -z "$((s * 2))" "$((s * 2))" assets/icon-1024.png --out "$iconset/icon_${s}x${s}@2x.png" > /dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/Sozluk.icns"
rm -rf "$iconset"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key><string>tr</string>
    <key>CFBundleExecutable</key><string>sozluk</string>
    <key>CFBundleIdentifier</key><string>com.kaan88.sozluk</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleName</key><string>Sözlük</string>
    <key>CFBundleDisplayName</key><string>Sözlük</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleIconFile</key><string>Sozluk</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.reference</string>
    <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSHumanReadableCopyright</key><string>MIT</string>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist"

# Ad-hoc signature, no certificate: gives the bundle a consistent seal (Apple Silicon refuses
# unsigned code). It is not a developer signature and not notarisation.
codesign --force --deep --sign - "$app"

cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -volname "Sözlük" -srcfolder "$stage" -ov -format UDZO "$out/Sozluk-$version.dmg"
rm -rf "$stage"
lipo -archs "$app/Contents/MacOS/sozluk"
ls -l "$out/Sozluk-$version.dmg"
