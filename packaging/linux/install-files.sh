#!/bin/sh
# Installs a release binary and everything that goes with it, the same files for every
# Linux package (AppImage, AUR, RPM):
#
#   packaging/linux/install-files.sh <unisic-gpui binary> <destination root>
set -eu

[ $# -eq 2 ] || { echo "usage: $0 <unisic-gpui binary> <destination root>" >&2; exit 2; }
BIN=$1 USR=$2/usr
cd "$(dirname "$0")/../.." || exit
case $BIN in /*) ;; *) BIN=$OLDPWD/$BIN ;; esac
case $USR in /*) ;; *) USR=$OLDPWD/$USR ;; esac

put() { install -Dm644 "$1" "$USR/$2"; }

install -Dm755 "$BIN" "$USR/bin/unisic-gpui"
for model in crates/unisic-ocr/models/*.onnx; do put "$model" "share/unisic/models/${model##*/}"; done
for license in LICENSE crates/page-edit/assets/stickers/LICENSE.*; do put "$license" "share/licenses/unisic/${license##*/}"; done
put crates/unisic-ocr/models/LICENSE share/licenses/unisic/LICENSE.paddleocr
put crates/unisic-ocr/models/NOTICE share/licenses/unisic/NOTICE.paddleocr
put assets/unisic.svg share/icons/hicolor/scalable/apps/app.unisic.UnisicGpui.svg
put resources/app.unisic.Unisic.metainfo.xml share/metainfo/app.unisic.Unisic.metainfo.xml
put resources/app.unisic.UnisicGpui.desktop share/applications/app.unisic.UnisicGpui.desktop
put resources/unisic-gpui.1 share/man/man1/unisic-gpui.1
put resources/completions/unisic-gpui.bash share/bash-completion/completions/unisic-gpui
put resources/completions/_unisic-gpui share/zsh/site-functions/_unisic-gpui

# The names the C++ version had: the user's own shortcuts call `unisic`, and a launcher
# pinned to a panel points at its menu entry, which is kept out of the menu here.
ln -sf unisic-gpui "$USR/bin/unisic"
ln -sf unisic-gpui.1 "$USR/share/man/man1/unisic.1"
ln -sf unisic-gpui "$USR/share/bash-completion/completions/unisic"
sed 's/^MimeType=.*/NoDisplay=true/' resources/app.unisic.UnisicGpui.desktop > "$USR/share/applications/app.unisic.Unisic.desktop"
chmod 644 "$USR/share/applications/app.unisic.Unisic.desktop"
