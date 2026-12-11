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
cp assets/icon-1024.png "$ICONSET/icon_512x512@2x.png"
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

# Signing (adapted from PhotoSplice's packaging/macos/package.sh):
#   MACOS_SIGN_IDENTITY  Developer ID Application identity; default "-" = ad-hoc (local use only)
#   notarization with either APPLE_API_KEY_PATH + APPLE_API_KEY_ID + APPLE_API_ISSUER
#   or APPLE_ID + APPLE_PASSWORD (app-specific) + APPLE_TEAM_ID
IDENTITY="${MACOS_SIGN_IDENTITY:--}"
HERE="$(cd "$(dirname "$0")" && pwd)"
if [ "$IDENTITY" = "-" ]; then
    codesign --force --deep --sign - "$APP" >/dev/null
    echo "warning: ad-hoc signature (set MACOS_SIGN_IDENTITY to distribute)" >&2
else
    codesign --force --timestamp --options runtime --entitlements "$HERE/entitlements.plist" --sign "$IDENTITY" "$APP/Contents/MacOS/lucida"
    codesign --force --timestamp --options runtime --entitlements "$HERE/entitlements.plist" --sign "$IDENTITY" "$APP"
fi
codesign --verify --strict --deep "$APP"

DMG="$DIST/Lucida-$VERSION-macos.dmg"
rm -f "$DMG"
STAGE=$(mktemp -d)
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname Lucida -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null
rm -rf "$STAGE"

notarize() {
    if [ -n "${APPLE_API_KEY_PATH:-}" ] && [ -n "${APPLE_API_KEY_ID:-}" ] && [ -n "${APPLE_API_ISSUER:-}" ]; then
        xcrun notarytool submit "$1" --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER" --wait
    elif [ -n "${APPLE_ID:-}" ] && [ -n "${APPLE_PASSWORD:-}" ] && [ -n "${APPLE_TEAM_ID:-}" ]; then
        xcrun notarytool submit "$1" --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID" --wait
    else
        return 1
    fi
}
if [ "$IDENTITY" != "-" ]; then
    codesign --force --timestamp --sign "$IDENTITY" "$DMG"
    if notarize "$DMG"; then
        xcrun stapler staple "$DMG"
    else
        echo "warning: signed but not notarized (no Apple credentials in the environment)" >&2
    fi
fi
echo "$APP"
echo "$DMG"
