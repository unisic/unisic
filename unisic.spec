# Built by Packit in COPR (deandark/Unisic) for Fedora; see .packit.yaml.
# Cargo's release build has no debug info to split off.
%global debug_package %{nil}

Name:           unisic
Version:        0.9.0
Release:        1%{?dist}
Summary:        Screenshot tool and screen recorder with annotations, OCR and uploads, for Wayland and X11

License:        GPL-3.0-or-later AND CC-BY-4.0 AND Unicode-3.0 AND Apache-2.0
URL:            https://github.com/unisic/unisic
Source0:        %{url}/archive/v%{version}/%{name}-%{version}.tar.gz
ExclusiveArch:  x86_64

# rust-toolchain.toml names the version the code needs.
BuildRequires:  cargo >= 1.100
BuildRequires:  rust >= 1.100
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
BuildRequires:  libappstream-glib

# Loaded at run time, so rpm does not see them in the binary.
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
# Programs it calls. ffmpeg by path: Fedora's own package is called ffmpeg-free.
Requires:       /usr/bin/ffmpeg
Requires:       /usr/bin/ffprobe
Requires:       pipewire
Requires:       pipewire-utils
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
export UNISIC_BUILD_NUMBER=%{release}
cargo build --release --locked %{?_smp_mflags}

%install
packaging/linux/install-files.sh target/release/unisic-gpui %{buildroot}

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/*.desktop
appstream-util validate-relax --nonet %{buildroot}%{_metainfodir}/*.xml

%files
%license %{_datadir}/licenses/unisic/
%doc README.md
%{_bindir}/unisic
%{_bindir}/unisic-gpui
%{_datadir}/unisic/
%{_datadir}/applications/app.unisic.Unisic.desktop
%{_datadir}/applications/app.unisic.UnisicGpui.desktop
%{_metainfodir}/app.unisic.Unisic.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/app.unisic.UnisicGpui.svg
%{_mandir}/man1/unisic.1*
%{_mandir}/man1/unisic-gpui.1*
%{_datadir}/bash-completion/completions/unisic
%{_datadir}/bash-completion/completions/unisic-gpui
%{_datadir}/zsh/site-functions/_unisic-gpui
