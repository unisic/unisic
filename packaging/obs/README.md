# openSUSE Build Service

`home:unisic/unisic` on [build.opensuse.org](https://build.opensuse.org/package/show/home:unisic/unisic)
builds the signed repositories for Debian, Ubuntu, openSUSE and Arch. Fedora has COPR.

Its build machines have no network, and Debian, Ubuntu and Leap have an older Rust than the
code needs. So `source.sh` packs one archive with the source, the crates and the Rust toolchain:

1. `release.yml` makes `unisic-obs.tar.xz` for a stable release and attaches it.
2. Its `obs` job starts the source services of the package, with the secret `OBS_TOKEN`.
3. OBS downloads the archive of the latest release, takes the recipes out of it and builds.

`_service` is the only file kept on OBS; everything else comes out of the archive, so an edit in
the web interface is lost on the next release.

| File | For |
| --- | --- |
| `unisic.dsc`, `debian.*` | Debian and Ubuntu |
| `unisic.spec` in the repository root | openSUSE, in its `suse_version` branches, and COPR |
| `PKGBUILD`, made by `source.sh` from `packaging/aur/unisic` | Arch, with Arch's own Rust |

## First release

The package on OBS still has the `_service` of the C++ version, which clones `main`. Replace it
with the one here only after the first stable release has `unisic-obs.tar.xz`, since saving it runs
it. The `obs` job of that release starts the old one, which packs the source without the
crates and Rust, so nothing builds: the repositories keep what they have until then.

## Building without OBS

`packaging/obs/source.sh 0.9.0 out`, with rustup's Rust first in `PATH`. For a Debian package put
the archive and the four Debian files in one folder and run `debtransform` from
[obs-build](https://github.com/openSUSE/obs-build), `dpkg-source -x` and `dpkg-buildpackage -b`.
