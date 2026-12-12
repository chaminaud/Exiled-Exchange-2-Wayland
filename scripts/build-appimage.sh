#!/usr/bin/env bash
# Builds dist/Exiled_Exchange_2-Wayland-<version>-x86_64.AppImage
#
# GTK4, WebKitGTK 6 and gtk4-layer-shell are NOT bundled: WebKitGTK spawns helper
# processes from hard-coded libexec paths and does not relocate well, and the system
# GTK must match the desktop's Wayland/portal stack anyway. The AppImage carries the
# host binary and the prebuilt upstream renderer only.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARCH=x86_64
TOOLS="$ROOT/target/appimage-tools"
APPDIR="$ROOT/target/AppDir"
OUT="$ROOT/dist/Exiled_Exchange_2-Wayland-$VERSION-$ARCH.AppImage"

[ -f renderer/dist/index.html ] || scripts/build-renderer.sh
cargo build --release

mkdir -p "$TOOLS"
if [ ! -x "$TOOLS/appimagetool" ]; then
  curl -fL -o "$TOOLS/appimagetool" \
    "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage"
  chmod +x "$TOOLS/appimagetool"
fi

rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/ee2" "$APPDIR/usr/share/applications"
install -m755 target/release/ee2 "$APPDIR/usr/bin/ee2"
cp -r renderer/dist "$APPDIR/usr/share/ee2/renderer"
install -m644 LICENSE README.md packaging/60-ee2-uinput.rules "$APPDIR/usr/share/ee2/"

ICON_SRC=upstream/main/build/icons/icon.png
[ -f "$ICON_SRC" ] || ICON_SRC=assets/icon.png
cp "$ICON_SRC" "$APPDIR/exiled-exchange-2.png"
ln -s exiled-exchange-2.png "$APPDIR/.DirIcon"

cat > "$APPDIR/usr/share/applications/exiled-exchange-2.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Exiled Exchange 2 (Wayland)
Comment=Path of Exile 2 price-check overlay — Wayland port of github.com/Kvan7/Exiled-Exchange-2
Exec=ee2
Icon=exiled-exchange-2
Categories=Game;Utility;
Terminal=false
EOF
cp "$APPDIR/usr/share/applications/exiled-exchange-2.desktop" "$APPDIR/"

cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/ee2" "$@"
EOF
chmod +x "$APPDIR/AppRun"

mkdir -p "$(dirname "$OUT")"
ARCH=$ARCH APPIMAGE_EXTRACT_AND_RUN=1 "$TOOLS/appimagetool" --no-appstream "$APPDIR" "$OUT"
echo "built $OUT"
