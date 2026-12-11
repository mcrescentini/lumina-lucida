#!/bin/sh
# Builds Lucida.app (and a .dmg) in target/dist. Universal when both Apple targets are installed:
#   rustup target add aarch64-apple-darwin x86_64-apple-darwin
set -eu
cd "$(dirname "$0")/../.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' app/Cargo.toml | head -n 1)
DIST=target/dist
APP="$DIST/Lucida.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

if rustup target list --installed 2>/dev/null | grep -q x86_64-apple-darwin && rustup target list --installed | grep -q aarch64-apple-darwin; then
    cargo build --release -p lucida --target aarch64-apple-darwin
    cargo build --release -p lucida --target x86_64-apple-darwin
    lipo -create -output "$APP/Contents/MacOS/lucida" target/aarch64-apple-darwin/release/lucida target/x86_64-apple-darwin/release/lucida
else
    cargo build --release -p lucida
    cp target/release/lucida "$APP/Contents/MacOS/lucida"
fi

ICONSET=$(mktemp -d)/Lucida.iconset
mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
    sips -z $s $s assets/icon-512.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
    d=$((s * 2))
    [ $d -le 512 ] && sips -z $d $d assets/icon-512.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
cp assets/icon-512.png "$ICONSET/icon_512x512@2x.png"
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/Lucida.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Lucida</string>
  <key>CFBundleDisplayName</key><string>Lucida</string>
  <key>CFBundleIdentifier</key><string>app.lucida.viewer</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleExecutable</key><string>lucida</string>
  <key>CFBundleIconFile</key><string>Lucida</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>CFBundleDocumentTypes</key><array><dict>
    <key>CFBundleTypeRole</key><string>Viewer</string>
    <key>LSItemContentTypes</key><array><string>public.image</string><string>public.camera-raw-image</string><string>public.folder</string></array>
  </dict></array>
</dict></plist>
PLIST

# Ad-hoc signature so Gatekeeper accepts a local build; distribution needs a Developer ID + notarization.
codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || true
hdiutil create -volname Lucida -srcfolder "$APP" -ov -format UDZO "$DIST/Lucida-$VERSION-macos.dmg" >/dev/null
echo "$APP"
echo "$DIST/Lucida-$VERSION-macos.dmg"
