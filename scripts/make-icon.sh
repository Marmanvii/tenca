#!/bin/sh
# Regenerates assets/AppIcon.icns from scripts/make-icon.swift.
set -e
cd "$(dirname "$0")/.."

mkdir -p assets
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

swift scripts/make-icon.swift "$work/icon-1024.png"
cp "$work/icon-1024.png" assets/icon-1024.png
mkdir "$work/AppIcon.iconset"

for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$work/icon-1024.png" --out "$work/AppIcon.iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$work/icon-1024.png" --out "$work/AppIcon.iconset/icon_${size}x${size}@2x.png" >/dev/null
done

iconutil -c icns "$work/AppIcon.iconset" -o assets/AppIcon.icns
swift scripts/make-tray-icons.swift assets/icon-1024.png assets/tray
python3 scripts/make-windows-icon.py
echo "wrote assets/AppIcon.icns, assets/AppIcon.ico and assets/tray"
