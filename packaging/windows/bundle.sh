#!/bin/bash
# Fills the folder the Windows zip, installer and Store package are made from. Runs in Git
# Bash on Windows with Visual Studio (its C++ runtime DLLs are taken along):
#
#   packaging/windows/bundle.sh <unisic-gpui.exe> <folder>
#
# The ONNX Runtime download is pinned by URL and SHA-256, the ones background.rs has, and
# kept in $CACHE between runs.
set -euo pipefail

[ $# -eq 2 ] || { echo "usage: $0 <unisic-gpui.exe> <folder>" >&2; exit 2; }
BIN=$1 DIR=$2
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
export CACHE=${CACHE:-$HOME/.cache/unisic-packaging}
ORT=onnxruntime-win-x64-1.31.1
ORT_SHA=5869e26bb25314375f2d5ef1877e3ea06b1543d6c710e6e4a1ec2f7177ab4b2c

mkdir -p "$CACHE" "$DIR/share/unisic"
cp "$BIN" "$DIR/unisic-gpui.exe"
cp -R "$ROOT/crates/unisic-ocr/models" "$DIR/share/unisic/models"
sh "$ROOT/packaging/windows/ffmpeg.sh" "$DIR"

if ! echo "$ORT_SHA  $CACHE/$ORT.zip" | sha256sum -c --status 2>/dev/null; then
    curl -fsSL --proto =https --proto-redir =https -o "$CACHE/$ORT.zip.part" \
        "https://github.com/microsoft/onnxruntime/releases/download/v1.31.1/$ORT.zip"
    echo "$ORT_SHA  $CACHE/$ORT.zip.part" | sha256sum -c --status || { echo "$ORT.zip: SHA-256 mismatch" >&2; rm -f "$CACHE/$ORT.zip.part"; exit 1; }
    mv "$CACHE/$ORT.zip.part" "$CACHE/$ORT.zip"
fi
7z e -y -bd -bso0 "-o$DIR" "$CACHE/$ORT.zip" "$ORT/lib/onnxruntime.dll" "$ORT/LICENSE" "$ORT/ThirdPartyNotices.txt"
mv "$DIR/LICENSE" "$DIR/onnxruntime-LICENSE.txt"
mv "$DIR/ThirdPartyNotices.txt" "$DIR/onnxruntime-ThirdPartyNotices.txt"

# onnxruntime.dll links the Visual C++ runtime, which a clean Windows lacks. VCREDIST names
# another folder with the four DLLs.
VC=${VCREDIST:-$(ls -d "/c/Program Files/Microsoft Visual Studio"/*/*/VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT | sort -V | tail -1)}
cp "$VC"/{msvcp140,msvcp140_1,vcruntime140,vcruntime140_1}.dll "$DIR/"
[ -s "$DIR/onnxruntime.dll" ]
