#!/bin/bash
# The one archive OBS builds every package from: the committed source, the crates and the Rust
# toolchain, because its build machines have no network and most of the distributions an older
# Rust than rust-toolchain.toml names.
#
#   packaging/obs/source.sh <x.y.z> <output folder>
#
# Needs rustup's toolchain (not a distribution's) and network. The recipes inside get the
# version; packaging/obs/_service hands them to OBS.
set -euo pipefail

[ $# -eq 2 ] || { echo "usage: $0 <x.y.z> <output folder>" >&2; exit 2; }
# A hyphen would end the version in all three package formats.
[[ $1 =~ ^[0-9]+(\.[0-9]+)+$ ]] || { echo "$0: $1 is not a stable version" >&2; exit 2; }
VERSION=$1 NAME=unisic-$1
mkdir -p "$2"
OUT=$(cd "$2" && pwd)
cd "$(dirname "$0")/../.."
SYSROOT=$(rustc --print sysroot)
[ -f "$SYSROOT/lib/rustlib/multirust-channel-manifest.toml" ] || { echo "$0: $SYSROOT is not rustup's" >&2; exit 1; }

WORK=$(mktemp -d "$OUT/work.XXXX")
trap 'rm -rf "$WORK"' EXIT
TREE=$WORK/$NAME
mkdir -p "$TREE/rust/lib/rustlib" "$TREE/rust/share"
git archive HEAD | tar x -C "$TREE"
(cd "$TREE" && cargo vendor --locked vendor > "$WORK/vendor.toml")
{ echo; cat "$WORK/vendor.toml"; } >> "$TREE/.cargo/config.toml"

mkdir "$TREE/rust/bin"
cp "$SYSROOT"/bin/{cargo,rustc} "$TREE/rust/bin/"
cp -P "$SYSROOT"/lib/*.so* "$TREE/rust/lib/"
cp -R "$SYSROOT/lib/rustlib/x86_64-unknown-linux-gnu" "$TREE/rust/lib/rustlib/"
cp -R "$SYSROOT/share/doc" "$TREE/rust/share/"

cd "$TREE"
sed -i "s/^Version:.*/Version:        $VERSION/" unisic.spec
sed -i "s/^Version:.*/Version: $VERSION-0/" packaging/obs/unisic.dsc
sed -i "1s/(.*)/($VERSION-0)/" packaging/obs/debian.changelog
# Arch's own Rust is new enough, so its recipe is the AUR's, without the word that leaves
# updates to an AUR helper. OBS does not pick between packages that provide the same name.
sed -e "s/^pkgver=.*/pkgver=$VERSION/" -e "s/^source=.*/source=('unisic-obs.tar.xz')/" -e "s/^sha256sums=.*/sha256sums=('SKIP')/" \
    -e "s/^makedepends=('cargo'/makedepends=('rust' 'onnxruntime-cpu'/" \
    -e '/AUR helper when it finds/d' -e '/install-channel/d' packaging/aur/unisic/PKGBUILD > packaging/obs/PKGBUILD
if grep -q install-channel packaging/obs/PKGBUILD || ! grep -q onnxruntime-cpu packaging/obs/PKGBUILD; then echo "$0: the AUR recipe changed" >&2; exit 1; fi

tar c --sort=name --owner=0 --group=0 --numeric-owner -C "$WORK" "$NAME" | xz -T0 > "$OUT/unisic-obs.tar.xz"
