#!/bin/sh
# Puts ffmpeg.exe, ffprobe.exe and their license next to unisic-gpui.exe in the folder the
# Windows zip and installer are made from (main.rs puts that folder at the head of PATH).
# Runs on any OS with curl and 7z:
#
#   packaging/windows/ffmpeg.sh <folder>
#
# The download is pinned by URL and SHA-256 and kept in $CACHE between runs.
set -eu

[ $# -eq 1 ] && [ -d "$1" ] || { echo "usage: $0 <folder with unisic-gpui.exe>" >&2; exit 2; }
CACHE=${CACHE:-$HOME/.cache/unisic-packaging}
NAME=ffmpeg-9.1-essentials_build
URL=https://github.com/GyanD/codexffmpeg/releases/download/9.1/$NAME.7z
SHA=835b9a733445ba7a56a37a26cf7bde84e2f3ce7da2a8ec984276bb2abb1b922c

mkdir -p "$CACHE"
if ! echo "$SHA  $CACHE/$NAME.7z" | sha256sum -c --status 2>/dev/null; then
    curl -fsSL --proto =https --proto-redir =https -o "$CACHE/$NAME.7z.part" "$URL"
    echo "$SHA  $CACHE/$NAME.7z.part" | sha256sum -c --status || { echo "$NAME.7z: SHA-256 mismatch" >&2; rm -f "$CACHE/$NAME.7z.part"; exit 1; }
    mv "$CACHE/$NAME.7z.part" "$CACHE/$NAME.7z"
fi
7z e -y -bd -bso0 "-o$1" "$CACHE/$NAME.7z" "$NAME/bin/ffmpeg.exe" "$NAME/bin/ffprobe.exe" "$NAME/LICENSE"
mv "$1/LICENSE" "$1/ffmpeg-LICENSE.txt"
cat > "$1/FFMPEG.txt" <<EOF
ffmpeg and ffprobe 9.1 (GPL v3), built by Gyan Doshi: $URL
FFmpeg source: https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz
Build notes and the versions of the libraries it links: https://www.gyan.dev/ffmpeg/builds/
EOF
# 7z names a file it did not find only in a warning.
[ -s "$1/ffmpeg.exe" ] && [ -s "$1/ffprobe.exe" ]
