# Built by Packit in COPR (deandark/Unisic) for Fedora, see .packit.yaml, and by the openSUSE
# Build Service for openSUSE, see packaging/obs/README.md.
# Cargo's release build has no debug info to split off.
%global debug_package %{nil}

Name:           unisic
Version:        0.9.0
Release:        1%{?dist}
Summary:        Screenshot tool and screen recorder with annotations, OCR and uploads, for Wayland and X11

License:        GPL-3.0-or-later AND CC-BY-4.0 AND Unicode-3.0 AND Apache-2.0
URL:            https://github.com/unisic/unisic
%if 0%{?suse_version}
# packaging/obs/source.sh: with the crates and Rust, the build has no network.
Source0:        unisic-obs.tar.xz
%else
Source0:        %{url}/archive/v%{version}/%{name}-%{version}.tar.gz
%endif
ExclusiveArch:  x86_64

%if 0%{?suse_version}
BuildRequires:  appstream-glib
# OBS rejects a package whose folders no installed package owns.
BuildRequires:  hicolor-icon-theme
%else
# rust-toolchain.toml names the version the code needs.
BuildRequires:  cargo >= 1.100
BuildRequires:  rust >= 1.100
BuildRequires:  libappstream-glib
%endif
BuildRequires:  gcc-c++
BuildRequires:  clang-devel
BuildRequires:  pkgconfig(libpipewire-0.3)
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  pkgconfig(xkbcommon)
BuildRequires:  pkgconfig(xkbcommon-x11)
BuildRequires:  pkgconfig(x11-xcb)
BuildRequires:  pkgconfig(xcb)
BuildRequires:  pkgconfig(fontconfig)
BuildRequires:  pkgconfig(freetype2)
BuildRequires:  desktop-file-utils

# Loaded at run time, so rpm does not see them in the binary.
%if 0%{?suse_version}
Requires:       libwayland-client.so.0()(64bit)
Requires:       libwayland-egl.so.1()(64bit)
Requires:       libEGL.so.1()(64bit)
Requires:       libvulkan.so.1()(64bit)
Requires:       libtesseract.so.5()(64bit)
Requires:       tesseract-ocr-traineddata-eng
Requires:       tesseract-ocr-traineddata-pol
Requires:       tesseract-ocr-traineddata-osd
# Leap has none; background removal then says that it is missing.
Recommends:     libonnxruntime.so.1()(64bit)
Requires:       pipewire-tools
%else
Requires:       libwayland-client
Requires:       libwayland-egl
Requires:       libglvnd-egl
Requires:       vulkan-loader
Requires:       onnxruntime
Requires:       tesseract
Requires:       tesseract-langpack-eng
Requires:       tesseract-langpack-pol
Requires:       tesseract-osd
Recommends:     mesa-vulkan-drivers
Requires:       pipewire-utils
%endif
# Programs it calls. ffmpeg by path: Fedora's own package is called ffmpeg-free.
Requires:       /usr/bin/ffmpeg
Requires:       /usr/bin/ffprobe
Requires:       pipewire
Requires:       wl-clipboard
Requires:       curl
Requires:       zip
Requires:       fontconfig
Requires:       hicolor-icon-theme
Requires:       xdg-desktop-portal
Recommends:     (xdg-desktop-portal-kde or xdg-desktop-portal-gnome or xdg-desktop-portal-wlr or xdg-desktop-portal-gtk)

%description
Unisic covers the whole workflow after you press the hotkey. Capture the full
screen, a region, a window or a scrolling page, and draw on the selection
before the shot is taken. Edit afterwards: blur, pixelate, numbered steps,
crop, background removal. Record a region, a window or the full screen as MP4
or WebM with sound, or as a GIF, and keep the last moments with instant replay.
Copy text out of any region (OCR), scan QR codes, and send the result to the
clipboard, disk or your own upload destination.

Works on Wayland and X11, with a fully silent native capture path on KDE
Plasma. No telemetry, no account.

%prep
%autosetup -n %{name}-%{version}

%build
# Fedora's RUSTFLAGS ask for debug info and one codegen unit; the profile in Cargo.toml decides.
unset RUSTFLAGS
%if 0%{?suse_version}
export PATH=$PWD/rust/bin:$PATH
%endif
export UNISIC_BUILD_NUMBER=%{release}
cargo build --release --locked %{?_smp_mflags}

%install
packaging/linux/install-files.sh target/release/unisic %{buildroot}

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/*.desktop
appstream-util validate-relax --nonet %{buildroot}%{_datadir}/metainfo/*.xml

%files
%license %{_datadir}/licenses/unisic/
%doc README.md
%{_bindir}/unisic
%{_datadir}/unisic/
%{_datadir}/applications/app.unisic.Unisic.desktop
%{_datadir}/metainfo/app.unisic.Unisic.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/app.unisic.Unisic.svg
%{_mandir}/man1/unisic.1*
%{_datadir}/bash-completion/completions/unisic
%if 0%{?suse_version}
%dir %{_datadir}/zsh
%dir %{_datadir}/zsh/site-functions
%endif
%{_datadir}/zsh/site-functions/_unisic
