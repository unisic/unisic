#!/bin/sh
# Builds Unisic.app on macOS, with everything it runs packed in: no Homebrew needed.
#
#   packaging/macos/build-app.sh <unisic-gpui binary> <version> [out dir]
#
# <version> is what the binary itself says: "0.9.0-beta", or "0.9.0-beta-202612220100" for a
# test build made with UNISIC_BUILD=202612220100.
#
# Contents/MacOS        unisic-gpui
# Contents/Helpers      ffmpeg, ffprobe (found first: main.rs puts this folder at the head
#                       of PATH). Not in MacOS: there macOS takes ffmpeg for the app itself
#                       and gives it a second Dock icon while it records.
# Contents/Resources    Assets.car, AppIcon.icns, FFMPEG.txt
#
# OCR and background removal are Apple Vision's, part of the system: no runtime or model here.
#
# The downloads are pinned by URL and SHA-256 and kept in $CACHE between runs. The app is
# signed ad hoc; arm64 only, as the pinned ffmpeg is.
set -eu

[ $# -ge 2 ] || { echo "usage: $0 <unisic-gpui binary> <version> [out dir]" >&2; exit 2; }
BIN=$1 VERSION=$2 OUT=${3:-dist}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
CACHE=${CACHE:-$HOME/Library/Caches/unisic-packaging}

# The updater goes by the version in the file's name: a name the binary does not answer to
# would be downloaded again and again.
[ "$("$BIN" --version)" = "$VERSION" ] || { echo "$BIN is version $("$BIN" --version), not $VERSION" >&2; exit 2; }

FFMPEG_BUILD=https://ffmpeg.martin-riedl.de/download/macos/arm64/1795207104_9.1
FFMPEG_SHA=1f66e9a690a7f1c9e60b012379f8869c11818d1797f45b21dbb2f2564ba61ae1
FFPROBE_SHA=6ef2df5f575042923a28537ab37adf936f28bf3e7b85de23a1447ed447ec1dbd

# fetch <url> <sha256> <file in $CACHE>: a cached file that fails the check is fetched again.
fetch() {
    if ! echo "$2  $CACHE/$3" | shasum -a 256 -c -s 2>/dev/null; then
        curl -fL --proto =https --proto-redir =https -o "$CACHE/$3.part" "$1"
        echo "$2  $CACHE/$3.part" | shasum -a 256 -c -s || { echo "$3: SHA-256 mismatch" >&2; rm -f "$CACHE/$3.part"; exit 1; }
        mv "$CACHE/$3.part" "$CACHE/$3"
    fi
}

mkdir -p "$CACHE" "$OUT"
fetch "$FFMPEG_BUILD/ffmpeg.zip" "$FFMPEG_SHA" ffmpeg-9.1.zip
fetch "$FFMPEG_BUILD/ffprobe.zip" "$FFPROBE_SHA" ffprobe-9.1.zip

APP=$OUT/Unisic.app
C=$APP/Contents
rm -rf "$APP"
mkdir -p "$C/MacOS" "$C/Helpers" "$C/Resources"
cp "$BIN" "$C/MacOS/unisic-gpui"
ditto -x -k "$CACHE/ffmpeg-9.1.zip" "$C/Helpers"
ditto -x -k "$CACHE/ffprobe-9.1.zip" "$C/Helpers"

# The Liquid Glass icon: resources/icons/AppIcon.icon of the Qt repo, compiled by Xcode's
# actool (Assets.car for macOS 26, AppIcon.icns for older systems). Recompile after an icon change.
cp "$ROOT/packaging/macos/Assets.car" "$ROOT/packaging/macos/AppIcon.icns" "$C/Resources/"

cat > "$C/Resources/FFMPEG.txt" <<EOF
ffmpeg and ffprobe 9.1 (GPL v3), built by Martin Riedl: $FFMPEG_BUILD
FFmpeg source: https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz
Build script and the versions of the libraries it links: https://git.martin-riedl.de/ffmpeg/build-script
EOF

cat > "$C/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>app.unisic.UnisicGpui</string>
  <key>CFBundleName</key><string>Unisic</string>
  <key>CFBundleDisplayName</key><string>Unisic</string>
  <key>CFBundleExecutable</key><string>unisic-gpui</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundleIconName</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleURLTypes</key>
  <array><dict>
    <key>CFBundleURLName</key><string>app.unisic.UnisicGpui</string>
    <key>CFBundleURLSchemes</key><array><string>unisic</string></array>
  </dict></array>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Unisic records your microphone into videos when you turn it on.</string>
  <key>NSAppleEventsUsageDescription</key><string>Unisic shows notifications and copies files to the clipboard through AppleScript.</string>
</dict>
</plist>
EOF

# Inside out: each nested binary before the bundle that seals them.
for code in "$C/Helpers/ffmpeg" "$C/Helpers/ffprobe"; do
    codesign --force -s - "$code"
done
# Ad hoc, the designated requirement is the cdhash, which every build changes: macOS
# would drop the Screen Recording grant on each update. The bundle id keeps it.
codesign --force -s - --requirements '=designated => identifier "app.unisic.UnisicGpui"' "$APP"
# The name the updater looks for (feed.rs): unisic-gpui-<version>-macos-arm64.zip.
ditto -c -k --keepParent "$APP" "$OUT/unisic-gpui-$VERSION-macos-arm64.zip"
# The download for people: drag Unisic onto Applications.
DMG=$OUT/unisic-gpui-$VERSION-macos-arm64.dmg
STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
ditto "$APP" "$STAGE/Unisic.app"
ln -s /Applications "$STAGE/Applications"
hdiutil create -quiet -ov -format UDZO -volname Unisic -srcfolder "$STAGE" "$DMG"
echo "$APP"
echo "$OUT/unisic-gpui-$VERSION-macos-arm64.zip"
echo "$DMG"
