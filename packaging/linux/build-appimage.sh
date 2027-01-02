#!/bin/sh
# Builds the Linux x86_64 AppImage, and the same files as an archive, around a release binary:
#
#   packaging/linux/build-appimage.sh <unisic binary> <version> [out dir]
#
# <version> is what the binary itself says. It runs on systems with the glibc the binary was
# built against or newer, so the release one is built on Ubuntu 24.04 (glibc 2.39).
#
# The downloads are pinned by URL and SHA-256 and kept in $CACHE between runs.
set -eu

[ $# -ge 2 ] || { echo "usage: $0 <unisic binary> <version> [out dir]" >&2; exit 2; }
BIN=$1 VERSION=$2 OUT=${3:-dist}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
CACHE=${CACHE:-$HOME/.cache/unisic-packaging}

# The updater goes by the version in the file's name: a name the binary does not answer to
# would be downloaded again and again.
[ "$("$BIN" --version)" = "$VERSION" ] || { echo "$BIN is version $("$BIN" --version), not $VERSION" >&2; exit 2; }

# fetch <url> <sha256> <file in $CACHE>
fetch() {
    if ! echo "$2  $CACHE/$3" | sha256sum -c --status 2>/dev/null; then
        curl -fsSL --proto =https --proto-redir =https -o "$CACHE/$3.part" "$1"
        echo "$2  $CACHE/$3.part" | sha256sum -c --status || { echo "$3: SHA-256 mismatch" >&2; rm -f "$CACHE/$3.part"; exit 1; }
        mv "$CACHE/$3.part" "$CACHE/$3"
    fi
}

mkdir -p "$CACHE" "$OUT"
fetch https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
    ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 appimagetool-1.9.1
fetch https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
    2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d runtime-20251108
chmod +x "$CACHE/appimagetool-1.9.1"

APP=$(mktemp -d)
trap 'rm -rf "$APP"' EXIT
chmod 755 "$APP"
"$ROOT/packaging/linux/install-files.sh" "$BIN" "$APP"
# Desktop integration (libappimage) takes the icon from .DirIcon or the icon theme and
# refuses to register an image that has neither.
for icon in "$APP/unisic.svg" "$APP/usr/share/icons/hicolor/scalable/apps/unisic.svg" "$APP/.DirIcon"; do
    cp "$ROOT/assets/unisic.svg" "$icon"
done
cat > "$APP/unisic.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Unisic
Exec=unisic
Icon=unisic
Categories=Graphics;Utility;
Terminal=false
EOF
cat > "$APP/AppRun" <<'EOF'
#!/bin/sh
exec "$(dirname "$(readlink -f "$0")")/usr/bin/unisic" "$@"
EOF
chmod +x "$APP/AppRun"

# install.sh on unisic.app looks for this name and the folder in it, and links to its AppRun.
ARCHIVE=$OUT/unisic-$VERSION-x86_64.tar.gz
tar -czf "$ARCHIVE" --owner=0 --group=0 --transform "s,^\.,unisic-$VERSION-x86_64," -C "$APP" .
echo "$ARCHIVE"

# The name the updater looks for (feed.rs).
FILE=$OUT/Unisic-$VERSION-x86_64.AppImage
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 "$CACHE/appimagetool-1.9.1" --no-appstream \
    --runtime-file "$CACHE/runtime-20251108" "$APP" "$FILE"
echo "$FILE"
