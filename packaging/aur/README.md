# AUR packaging

| Package | What it does |
| --- | --- |
| `unisic` | Builds the tagged source with cargo |
| `unisic-bin` | Takes the program out of the release's AppImage, nothing is compiled |

They conflict with each other and both provide `unisic`, so a helper swaps one for the other.
Both install through `packaging/linux/install-files.sh`, the same script the AppImage and the
RPM use, and add `/usr/share/unisic-gpui/install-channel` containing `aur`. The app reads it
(`crates/unisic-update/src/stage.rs`) and leaves updates to the AUR helper.

An AUR package never enables a third-party repository, that is against the AUR's rules.

## Publishing

`release.yml` calls `.github/workflows/aur.yml` after each stable release. A version with a
suffix (`0.9.0-beta`) is left out: the AUR has one channel, the stable one. The recipes in this
repository keep placeholder checksums; `sync.sh` fills them in on every run.

Try a failed push again with `aur.yml` by hand, since `release.yml` skips a version that has
its tag:

```sh
gh workflow run aur.yml -R unisic/unisic --ref main -f version=0.9.0
```

From this directory, on any system with podman or docker:

```sh
./sync.sh --version 0.9.0 --check   # retarget, regenerate .SRCINFO, build both
./sync.sh --version 0.9.0 --push    # ... and push to the AUR
```

CI builds only `unisic-bin` (`--check bin`). Run the full `--check` when a release changed what
the build needs. `sync.sh` stops when the two recipes list different dependencies, and it sets
`pkgrel` to 1: for a fix at the same version raise `pkgrel` by hand, regenerate `.SRCINFO` and
push without it.

## The key

The secret `AUR_SSH_KEY` holds a private key used by nothing else, base64 on one line (a
container step gets its environment through a file where a value ends at the first newline):

```sh
ssh-keygen -t ed25519 -f ~/.ssh/aur-ci -C 'unisic ci' -N ''
base64 -w0 < ~/.ssh/aur-ci | gh secret set AUR_SSH_KEY -R unisic/unisic
```

Its public half goes on a line of its own in the AUR account's SSH Public Key field. The
workflow pins the host key of `aur.archlinux.org`; if the AUR changes it, the job fails until
the line in the workflow is updated.
