#!/usr/bin/env bash
# Renders the app icon, tray icon and logos from branding/logo/*.svg (copies of design/system/logo/)
# into overlay/res/oinap/ and overlay/flutter/assets/oinap/. Needs ImageMagick (`convert`) with its
# SVG renderer. The outputs are committed; run this after branding/logo/ changes.
#
#   scripts/gen-icons.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LOGO="$ROOT/branding/logo"
RES="$ROOT/overlay/res/oinap"
ASSETS="$ROOT/overlay/flutter/assets/oinap"
command -v convert >/dev/null || { echo "gen-icons: ImageMagick (convert) is required" >&2; exit 1; }
for f in app-icon.svg mark.svg lockup-dark.svg; do
  [ -f "$LOGO/$f" ] || { echo "gen-icons: $LOGO/$f is missing" >&2; exit 1; }
done
mkdir -p "$RES" "$ASSETS"

render() { # render SVG SIZE OUT
  convert -background none -density 1536 "$1" -resize "${2}x${2}" \
    +set date:create +set date:modify -strip "PNG32:$3"
}
ico() { # ico SVG OUT SIZE...
  local svg="$1" out="$2"; shift 2
  local tmp; tmp="$(mktemp -d)"
  local parts=()
  for s in "$@"; do render "$svg" "$s" "$tmp/$s.png"; parts+=("$tmp/$s.png"); done
  convert "${parts[@]}" "$out"
  rm -rf "$tmp"
}

ico "$LOGO/app-icon.svg" "$RES/icon.ico" 16 24 32 48 64 128 256
cp "$RES/icon.ico" "$RES/app_icon.ico"
ico "$LOGO/app-icon.svg" "$RES/tray-icon.ico" 16 24 32 48
render "$LOGO/app-icon.svg" 512 "$RES/icon.png"
render "$LOGO/app-icon.svg" 32 "$RES/32x32.png"
render "$LOGO/app-icon.svg" 64 "$RES/64x64.png"
render "$LOGO/app-icon.svg" 128 "$RES/128x128.png"
render "$LOGO/app-icon.svg" 256 "$RES/128x128@2x.png"
render "$LOGO/mark.svg" 44 "$RES/mac-tray-x2.png"
cp "$LOGO/app-icon.svg" "$RES/scalable.svg"
cp "$LOGO/mark.svg" "$RES/logo.svg"
cp "$LOGO/lockup-dark.svg" "$RES/logo-header.svg"

render "$LOGO/app-icon.svg" 256 "$ASSETS/icon.png"
cp "$LOGO/app-icon.svg" "$ASSETS/icon.svg"
cp "$LOGO/mark.svg" "$ASSETS/logo.svg"
cp "$LOGO/lockup-dark.svg" "$ASSETS/logo-header.svg"
cp "$ROOT/branding/fonts/GolosText-Variable.ttf" "$ASSETS/GolosText-Variable.ttf"
cp "$ROOT/branding/fonts/OFL-GolosText.txt" "$ASSETS/OFL-GolosText.txt"
echo "gen-icons: wrote $RES and $ASSETS"
