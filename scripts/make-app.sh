#!/bin/sh
# Builds dist/Tenca.app so macOS permissions attach to the app, not the shell.
set -e
cd "$(dirname "$0")/.."

TARGET="${TARGET:-}"
BIN=target/release/tenca
if [ -n "$TARGET" ]; then
    cargo build --release --target "$TARGET"
    BIN="target/$TARGET/release/tenca"
else
    cargo build --release
fi

APP=dist/Tenca.app
rm -rf dist
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

VERSION="${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Tenca</string>
    <key>CFBundleDisplayName</key><string>Tenca</string>
    <key>CFBundleIdentifier</key><string>dev.marmanvii.tenca</string>
    <key>CFBundleExecutable</key><string>tenca</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleVersion</key><string>$VERSION</string>
    <key>LSMinimumSystemVersion</key><string>14.2</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
    <key>NSHumanReadableCopyright</key><string>Copyright 2026 Marmanvii</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSMicrophoneUsageDescription</key>
    <string>Tenca records your microphone to transcribe meetings.</string>
    <key>NSAudioCaptureUsageDescription</key>
    <string>Tenca records system audio so meetings played on this Mac can be transcribed.</string>
</dict>
</plist>
PLIST

cp "$BIN" "$APP/Contents/MacOS/tenca"
cp assets/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"

IDENTITY="${SIGN_IDENTITY:-}"
if [ -z "$IDENTITY" ] && security find-identity -v -p codesigning 2>/dev/null | grep -q "Tenca Dev"; then
    IDENTITY="Tenca Dev"
fi

# A stable identity keeps the permission grants across rebuilds, but an untrusted
# certificate is worse than ad hoc: the grants are shown and then ignored.
if [ -n "$IDENTITY" ]; then
    case "$IDENTITY" in
    "Developer ID"*)
        codesign --force --options runtime --timestamp --sign "$IDENTITY" "$APP" >/dev/null 2>&1
        ;;
    *)
        codesign --force --sign "$IDENTITY" "$APP" >/dev/null 2>&1
        ;;
    esac
    echo "built $APP signed with $IDENTITY"
else
    codesign --force --sign - "$APP" >/dev/null 2>&1
    echo "built $APP signed ad hoc, so macOS may ask for permissions again"
fi
