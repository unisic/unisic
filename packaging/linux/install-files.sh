#!/bin/sh
# Installs a release binary and everything that goes with it, the same files for every
# Linux package (AppImage, AUR, RPM):
#
#   packaging/linux/install-files.sh <unisic binary> <destination root>
set -eu

[ $# -eq 2 ] || { echo "usage: $0 <unisic binary> <destination root>" >&2; exit 2; }
BIN=$1 USR=$2/usr
cd "$(dirname "$0")/../.." || exit
case $BIN in /*) ;; *) BIN=$OLDPWD/$BIN ;; esac
case $USR in /*) ;; *) USR=$OLDPWD/$USR ;; esac

put() { install -Dm644 "$1" "$USR/$2"; }

install -Dm755 "$BIN" "$USR/bin/unisic"
for model in crates/unisic-ocr/models/*.onnx; do put "$model" "share/unisic/models/${model##*/}"; done
for license in LICENSE crates/page-edit/assets/stickers/LICENSE.*; do put "$license" "share/licenses/unisic/${license##*/}"; done
put crates/unisic-ocr/models/LICENSE share/licenses/unisic/LICENSE.paddleocr
put crates/unisic-ocr/models/NOTICE share/licenses/unisic/NOTICE.paddleocr
put assets/unisic.svg share/icons/hicolor/scalable/apps/app.unisic.Unisic.svg
put resources/app.unisic.Unisic.metainfo.xml share/metainfo/app.unisic.Unisic.metainfo.xml
put resources/app.unisic.Unisic.desktop share/applications/app.unisic.Unisic.desktop
put resources/unisic.1 share/man/man1/unisic.1
put resources/completions/unisic.bash share/bash-completion/completions/unisic
put resources/completions/_unisic share/zsh/site-functions/_unisic
