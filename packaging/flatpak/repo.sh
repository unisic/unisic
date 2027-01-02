#!/bin/sh
# Makes the signed Flatpak repository, as a folder any web server can hand out:
#
#   packaging/flatpak/repo.sh <stable.flatpak> <beta.flatpak> <url of the folder> <new out dir>
#
# Needs flatpak 1.14 and gpg with one secret key, the one unisic.gpg is the public half of, in
# $GNUPGHOME. The same bundles and flatpak give the same commits, so making it again updates nobody.
set -eu

[ $# -eq 4 ] || { echo "usage: $0 <stable.flatpak> <beta.flatpak> <url> <new out dir>" >&2; exit 2; }
STABLE=$1 BETA=$2 URL=$3 OUT=$4
HERE=$(cd "$(dirname "$0")" && pwd)
ID=app.unisic.Unisic
PUBLIC=${PUBLIC:-$HERE/unisic.gpg}

fingerprint() { gpg --batch --with-colons "$@" 2>/dev/null | sed -n 's/^fpr:*\([0-9A-F]*\):$/\1/p' | head -1; }
KEY=$(fingerprint --list-secret-keys)
[ -n "$KEY" ] && [ "$KEY" = "$(fingerprint --show-keys "$PUBLIC")" ] ||
    { echo "the secret key in gpg is not the one of $PUBLIC" >&2; exit 1; }

mkdir "$OUT"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
# What `ostree init --mode=archive` writes; flatpak has no command of its own for it.
init() {
    mkdir -p "$1/objects" "$1/refs/heads" "$1/refs/mirrors" "$1/refs/remotes" "$1/tmp" "$1/state" "$1/extensions"
    printf '[core]\nrepo_version=1\nmode=archive-z2\nindexed-deltas=true\n' > "$1/config"
}
init "$OUT/repo"

# add <bundle> <branch>: whatever branch the bundle was built on
add() {
    init "$WORK/$2"
    flatpak build-import-bundle --no-update-summary "$WORK/$2" "$1"
    from=$(cd "$WORK/$2/refs/heads" && echo app/$ID/x86_64/*)
    flatpak build-commit-from --no-update-summary --gpg-sign="$KEY" \
        --src-repo="$WORK/$2" --src-ref="$from" "$OUT/repo" "app/$ID/x86_64/$2"
}
add "$STABLE" stable
add "$BETA" beta
flatpak build-update-repo --title=Unisic --homepage=https://unisic.app --default-branch=stable \
    --generate-static-deltas --gpg-sign="$KEY" "$OUT/repo"

GPG=$(base64 -w0 "$PUBLIC")
cat > "$OUT/unisic.flatpakrepo" <<END
[Flatpak Repo]
Title=Unisic
Url=$URL/repo/
Homepage=https://unisic.app
Comment=Screenshots and screen recording
DefaultBranch=stable
GPGKey=$GPG
END
for branch in stable beta; do
    cat > "$OUT/unisic-$branch.flatpakref" <<END
[Flatpak Ref]
Title=Unisic
Name=$ID
Branch=$branch
Url=$URL/repo/
Homepage=https://unisic.app
SuggestRemoteName=unisic
IsRuntime=false
RuntimeRepo=https://flathub.org/repo/flathub.flatpakrepo
GPGKey=$GPG
END
done
cat > "$OUT/index.html" <<END
<!DOCTYPE html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<meta name="color-scheme" content="light dark">
<title>Unisic for Flatpak</title>
<style>body { max-width: 46rem; margin: 3rem auto; padding: 0 1rem; font: 1rem/1.5 system-ui } pre { overflow-x: auto }</style>
<h1>Unisic for Flatpak</h1>
<p>Install the stable version:</p>
<pre>flatpak install --user $URL/unisic-stable.flatpakref</pre>
<p>Or the newest version, betas included:</p>
<pre>flatpak install --user $URL/unisic-beta.flatpakref</pre>
<p><code>flatpak update</code> or your software center then keeps it up to date.</p>
<p><a href="https://github.com/unisic/unisic/blob/main/docs/guide.md">Guide</a> · <a href="https://unisic.app">unisic.app</a></p>
</html>
END
