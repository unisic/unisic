#!/bin/sh
# Builds the Flatpak bundle from the archive build-appimage.sh makes:
#
#   packaging/flatpak/build.sh <unisic-<version>-x86_64.tar.gz> <version> [out dir]
#
# Needs flatpak 1.16, flatpak-builder and, from Flathub, org.freedesktop.Sdk of the version in
# app.unisic.Unisic.yml. Downloads and finished modules stay in $CACHE between runs.
set -eu

[ $# -ge 2 ] || { echo "usage: $0 <archive> <version> [out dir]" >&2; exit 2; }
ARCHIVE=$1 VERSION=$2 OUT=${3:-dist}
CACHE=${CACHE:-$HOME/.cache/unisic-packaging}/flatpak

mkdir -p "$CACHE" "$OUT"
# Beside the cache: flatpak-builder links files between the two.
WORK=$(mktemp -d "$CACHE/work.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
mkdir "$WORK/tree"
tar -xzf "$ARCHIVE" -C "$WORK/tree" --strip-components=1
cp "$(dirname "$0")/app.unisic.Unisic.yml" "$WORK/"

flatpak-builder --disable-rofiles-fuse --state-dir="$CACHE/state" --repo="$WORK/repo" --default-branch=stable \
    "$WORK/build" "$WORK/app.unisic.Unisic.yml"
FILE=$OUT/unisic-$VERSION-x86_64.flatpak
# The bundle names Flathub, so installing it brings the runtime.
flatpak build-bundle --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo "$WORK/repo" "$FILE" app.unisic.Unisic stable
echo "$FILE"
