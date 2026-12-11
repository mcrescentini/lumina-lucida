#!/bin/sh
# Builds a portable tar.gz with a .desktop file and icon in target/dist (run on Linux).
# AppImage: run appimagetool on target/dist/Lucida.AppDir if it is installed.
set -eu
cd "$(dirname "$0")/../.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' app/Cargo.toml | head -n 1)
ARCH=$(uname -m)
cargo build --release -p lucida
DIR=target/dist/Lucida.AppDir
rm -rf "$DIR"
mkdir -p "$DIR/usr/bin" "$DIR/usr/share/applications" "$DIR/usr/share/icons/hicolor/512x512/apps"
cp target/release/lucida "$DIR/usr/bin/"
cp assets/icon-512.png "$DIR/usr/share/icons/hicolor/512x512/apps/lucida.png"
cp assets/icon-512.png "$DIR/lucida.png"
cp packaging/linux/lucida.desktop "$DIR/usr/share/applications/"
cp packaging/linux/lucida.desktop "$DIR/"
printf '#!/bin/sh\nexec "$(dirname "$0")/usr/bin/lucida" "$@"\n' > "$DIR/AppRun"
chmod +x "$DIR/AppRun"
tar -C target/dist -czf "target/dist/lucida-$VERSION-linux-$ARCH.tar.gz" Lucida.AppDir
if command -v nfpm >/dev/null 2>&1; then
    for fmt in deb rpm; do
        case "$ARCH" in x86_64) NARCH=amd64 ;; aarch64) NARCH=arm64 ;; *) NARCH=$ARCH ;; esac
        ARCH=$NARCH VERSION=$VERSION nfpm package -p $fmt -f packaging/linux/nfpm.yaml -t target/dist/
    done
fi
if command -v appimagetool >/dev/null 2>&1; then
    appimagetool "$DIR" "target/dist/Lucida-$VERSION-$ARCH.AppImage"
fi
