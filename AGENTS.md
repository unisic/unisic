# AGENTS.md

Contributor guide for **any** AI coding agent working on Unisic - Cursor, Aider, Zed, Codex, Continue, Cline, Windsurf, GitHub Copilot Agent, Claude Code, and humans reading over their shoulder. This is the canonical, tool-agnostic contract.

This is the ONLY contributor guide. `CLAUDE.md` just imports this file for Claude Code; never add rules there, edit this file instead.

The per-subsystem deep notes live in `docs/dev/`. Those notes are hard-won fixes, not background reading - open the matching file **before** changing that area, or you will re-break something already solved. Where a note and the actual code disagree, **the code wins** - and fix the drift in the same PR.

| Working on | Read first |
|---|---|
| `src/**` subsystems (capture, editor/canvas, overlay, record, upload, history, notify, diag, theme) | `docs/dev/architecture.md` |
| `qml/**`, kit components, accessibility, layout rules | `docs/dev/ui-kit.md` |
| Recording, global hotkeys, clipboard, after-capture pipeline, file routing, CLI, developer mode | `docs/dev/pipelines.md` |
| the installer (`unisic-website`: `static/install.sh`), `packaging/**`, release workflows, `UpdateChecker` | `docs/dev/packaging.md` |
| Any user-facing string | `docs/dev/i18n.md` |
| A timer, animation, poll, child process, thread, cache or queue, or work that runs per frame or per tick | `docs/dev/performance.md` |

> **Read this whole file before your first edit.** Unisic is small on purpose. Most of the hard problems here are *invisible* - Wayland capture authorization, D-Bus signal ownership, QSettings persistence quirks, Qt object lifetimes. A change that "looks obviously correct" has repeatedly been the wrong one. The gotchas below were each paid for in hours of debugging; treat them as landmines, not trivia.

---

## 1. What Unisic is (and is not)

Unisic is a **screenshot + screen-recording tool for Linux Wayland**, prioritizing KDE Plasma/KWin but portable via `xdg-desktop-portal`, and fully supported on an **X11 session** since 0.8 (see below). Stack: **C++20, Qt 6 (6.5+), Qt Quick / QML**, fully custom UI. GPLv3. Zero telemetry.

Core workflow it owns end-to-end: press hotkey → annotate *on the selection overlay before the shot is taken* → post-capture editor (arrows, shapes, text, blur/pixelate, crop, numbered steps, smart eraser) → route the result to clipboard / disk / a custom upload destination with the link auto-copied → or record the same region as GIF/MP4/WebM.

**It is NOT:** a general image editor, a cloud service, a cross-platform app, an X11-first tool, or a kitchen-sink utility. Every feature request is measured against "does a screenshot/record/share workflow genuinely need this?" The answer is usually no.

### Non-negotiable product constraints

- **Wayland-legit capture paths ONLY on a Wayland session.** `xdg-desktop-portal` Screenshot/ScreenCast, KWin `org.kde.KWin.ScreenShot2` D-Bus (KDE enhancement), `wlr-screencopy` via `grim` (wlroots), `org.gnome.Shell.Screenshot` (niri/GNOME direct), PipeWire for video, KGlobalAccel / portal GlobalShortcuts for hotkeys. **No X11 path on a Wayland session. No screen-scraping. No compositor-specific hacks that bypass the security model.**
- **X11 sessions ARE supported, as a deliberate second target (since 0.8) - not as a hack.** Everything session-agnostic (screenshots through the portal, overlay, editor, OCR, history, upload) always worked there; two paths were added for `xcb` sessions only:
  - **Recording** uses `X11ShmGrabber` (XShm + XFixes, in the kit) instead of the ScreenCast portal, so it also works on desktops with no portal backend (Cinnamon, MATE, Xfce on Xorg). Cursor halo, click ripples and the keystroke badge come along; the record-region frame and the styled notification card are XWayland/X11 override-redirect windows (the same helper the GNOME path uses).
  - **Global hotkeys** use `X11Hotkeys` (`XGrabKey`) where KGlobalAccel is absent; the backend id is `"x11"`.
  - **Recording a single WINDOW stays Wayland-only** - the window picker is the portal's. `capRecordWindow()` disables the Window source, and the UI says why. Do not fake a picker with X11 window enumeration.
  - Both are compiled unconditionally in the kit (`HAVE_X11` and `HAVE_X11_HOTKEYS` are hard build requirements - see §3) and runtime-gated on `QGuiApplication::platformName() == "xcb"`. **Additive only:** an X11 branch must never change what a Wayland session does. `CaptureManager::isX11Session()` exists for the reverse case (a stale `WAYLAND_DISPLAY` must not route an X11 session's capture into a dead or foreign compositor).
  - **X11 is fully supported**, but development and daily use are Wayland. Name the session you tested when you touch it, and don't trade a Wayland behavior for an X11 one.
- **Mandatory UI palette** - do not introduce off-palette colors:
  - Primary `#17153B` (window/panel backgrounds)
  - Secondary `#2E236C`, Tertiary `#433D8B` (secondary elements, hover/active)
  - Accent `#C8ACD6` (action buttons, attention)
  - All UI colors flow from the `Theme.qml` singleton's tokens (in the kit, see §4) - never hardcode a hex in a component.
- **Works without KDE.** KDE gets the fully silent native path; everything must degrade gracefully to portals on GNOME/wlroots/niri. Never assume KWin, `kglobalacceld`, or Breeze is present.
- **Zero telemetry, and no network calls except the ones `PRIVACY.md` lists.** That list is closed: the update check (on by default, switchable off, it sends only the version in its user agent) and the self-updates it downloads, and what the user starts by hand (uploads, the link shortener, the background removal download in Settings > Editor, game pictures from SteamGridDB once the user enters their own API key and from Wikipedia once the user turns it on, both in Settings > Clips, Install now). No analytics, no crash reporters that transmit, and a new network call means a new `PRIVACY.md` entry in the same commit.

---

## 2. Prime directives

These are the reasons this file exists. Every change is judged against them, in order:

1. **Lightweight.** Small binary, small dependency set, fast startup, low idle RAM/CPU. Unisic lives in the tray all day; it must be invisible when not in use.
2. **Correct.** No regressions in capture/hotkey/settings persistence - the load-bearing, hard-to-test subsystems. When in doubt, verify on a real Wayland session (see §11).
3. **No leaks.** Qt makes ownership easy to get wrong. Every `new` needs an owner; every temp file, D-Bus handle, and PipeWire/ffmpeg resource needs a teardown path.
4. **No feature creep.** Adding code is a cost. The best PR is often a smaller diff, or a deletion.

If a change trades any of these away, it needs an explicit, written justification in the PR - not a silent assumption.

---

## 3. Build, run, and dependencies

```sh
cmake -B build -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build build
./build/unisic
```

Clone with `--recurse-submodules` (`external/unisic-kit` is a submodule). Every build dependency on Fedora, in one line (kept equal to `unisic.spec` and `scripts/vm-test.sh`): `qt6-qtbase-devel qt6-qtdeclarative-devel qt6-qtsvg-devel qt6-qtwayland-devel qt6-qtbase-private-devel qt6-qttools-devel plasma-wayland-protocols-devel pipewire-devel tesseract-devel leptonica-devel tesseract-langpack-eng zxing-cpp-devel layer-shell-qt-devel wayland-devel kf6-kguiaddons-devel libinput-devel systemd-devel libX11-devel libXext-devel libXfixes-devel libxcb-devel`, plus runtime `ffmpeg`, `curl`, `grim`, `zip`, PipeWire tools and `wl-clipboard`. `ctest --test-dir build` runs the QtTest targets in `tests/` (pure-logic units); everything compositor-bound is covered by the in-app F8 smoke test instead.

- **Toolchain:** CMake ≥ 3.21, a C++20 compiler, Ninja.
- **Required - and that is the ONLY kind there is. Unisic has no optional dependencies.** Every library below is a hard build requirement: a missing one stops `cmake -B build` at CONFIGURE time with a `FATAL_ERROR` naming the package on four distros (`unisic_require_failed()` in `CMakeLists.txt`, `unisic_kit_require_failed()` in the kit). Nothing compiles out and nothing degrades into "the feature is simply absent" - that was tried for four releases and it produced binaries whose UI promised what the build had silently dropped (`HAVE_LIBINPUT` off in every Flatpak, `HAVE_KGUIADDONS` off in the released rpm, `HAVE_X11` off in the Nix build, every job green). The eleven `HAVE_*` defines survive as the NAMES of their code paths, not as switches: a successful configure writes `<build>/unisic-features.txt` listing all ten distinct ones as `NAME=ON` (the kit contributes four, `HAVE_PIPEWIRE` is shared), and any build that cannot produce that file is not a build we ship. **One exception, the user's decision in 0.8.10**: ONNX Runtime for "Remove background" is `dlopen()`ed by `BackgroundRemover`, never a gate, and downloadable from Settings (`docs/dev/packaging.md` "Background removal"). Since 0.8.10 the same loaded runtime also runs PaddleOCR, Linux's default OCR engine (`src/ocr/PaddleOcr`, PP-OCRv6 tiny shipped in `third_party/paddleocr/` and installed to `share/unisic/models/`, OCR engine id `"paddle"`, ORT 1.20+, Tesseract when it is missing): one runtime, one loader, no second probe. So every channel that can carries ORT: bundled in the Flatpak, the AppImage and the tarball; Requires on Fedora; depends on Arch/AUR; on the Nix wrapper's path; Recommends on openSUSE and deb (Leap 16.0 ships none); on Windows MSYS2's `onnxruntime.dll` is bundled for PaddleOCR only, as the reader after Windows OCR (below). It does not widen to any other dependency.
  - Qt 6.5+, all of it: `Core Gui Widgets Quick Qml QuickControls2 DBus Network Concurrent Svg`, plus `WaylandClient`, the Qt6 GUI **private** headers and `LinguistTools` → `qt6-qtbase-devel qt6-qtdeclarative-devel qt6-qtsvg-devel qt6-qtwayland-devel qt6-qtbase-private-devel qt6-qttools-devel` (Debian: `qt6-base-dev qt6-declarative-dev qt6-svg-dev qt6-wayland-dev qt6-base-private-dev qt6-tools-dev qt6-l10n-tools`; Arch: `qt6-base qt6-declarative qt6-svg qt6-wayland qt6-tools`). `LinguistTools` → `HAVE_TRANSLATIONS` bakes the eight `.qm` catalogs into the qrc; without it the binary would ship English only while the language picker still offers them, which is why it is not negotiable either.
  - `pipewire-devel` (pkg-config `libpipewire-0.3`) → `HAVE_PIPEWIRE` → GIF/screen recording. Probed on BOTH sides (the app links it, the kit builds the grabber), so no build can exist that cannot record.
  - `tesseract-devel leptonica-devel` (pkg-config `tesseract lept`) → `HAVE_TESSERACT` → OCR ("copy text from capture"). `src/ocr/OcrEngine.*` is always compiled and `App.ocrAvailable` is always true. The language DATA is a separate, equally hard requirement of the PACKAGE rather than of the build: every recipe ships `eng` + `pol` + `osd` (`tesseract-langpack-eng` and friends), because a build with the engine and no traineddata OCRs nothing.
  - `zxing-cpp-devel` (`find_package(ZXing CONFIG)`) → `HAVE_ZXING` → QR/barcode payload instead of OCR-ing a code's pixels. It still sits inside the OCR path, but that path is required too, so the nesting can no longer turn it off.
  - `layer-shell-qt-devel wayland-devel` → `HAVE_LAYERSHELL` → the styled capture card. On Plasma this is the ONLY route to it (the XWayland helper is refused while `org.kde.KWin` is on the bus), which is exactly why it is mandatory: every build has the card on the most capable desktop there is.
  - `libinput-devel systemd-devel` → `HAVE_LIBINPUT` → click capture AND the pressed-key badge. Needs BOTH pkg-config modules (`libinput`, `libudev`); on Fedora `libudev.pc` ships in `systemd-devel`. `InputPermission::probe()` can therefore only ever answer about the user's own device access, never about the build. (History, and the argument for the whole policy: no recipe carried libinput until 0.8.3, so every package before that shipped the feature compiled out while the Settings rows blamed "this build" - see `docs/dev/packaging.md` for the full list of files to change together.)
  - `kf6-kguiaddons-devel` → `HAVE_KGUIADDONS` → `KSystemClipboard`, i.e. screenshots entering Plasma's Klipper clipboard **history**.
  - `qt6-qtwayland-devel qt6-qtbase-private-devel plasma-wayland-protocols-devel` (all three) → `HAVE_KWIN_SCREENCAST` in unisic-kit → KWin-native recording with no portal share dialog. Debian 13 ships the private headers but no `Qt6GuiPrivateConfig.cmake` at all, so the kit falls back to `find_path()` for `qpa/qplatformnativeinterface.h` and prints which of the two routes it took - do not "simplify" that fallback away, it is the only thing keeping trixie buildable.
  - `libX11-devel libXext-devel libXfixes-devel` (pkg-config `x11 xext xfixes`) → `HAVE_X11` in unisic-kit → `X11ShmGrabber`, the frame source on an X11 session. **The app-side use is `#if defined(HAVE_PIPEWIRE) && defined(HAVE_X11)`** - the sampler/encoder it feeds is compiled under `HAVE_PIPEWIRE` - and since both are hard requirements that combination is always satisfied.
  - `libX11-devel libxcb-devel` (pkg-config `x11 xcb`) → `HAVE_X11_HOTKEYS` in unisic-kit → `X11Hotkeys` (`XGrabKey` + the xcb `KeyPress` native event filter). Still a **separate** probe from `HAVE_X11` because it names different code and wants different packages, so the error message can be specific; neither can be off, so the old split builds (hotkeys without recording, or the reverse) no longer exist.
  - Packaging carries all of the above as RUNTIME dependencies too: `libx11 libxext libxfixes libxcb` are in `packaging/arch/PKGBUILD` (both `depends` and `makedepends`) and the equivalent lists elsewhere. A missing X11 lib there ships a binary that will not start - that is what stalled the 0.8 AUR publish.
- **After a dependency appears in an EXISTING build tree that configured without it, delete `build/`.** Re-running `cmake -B build` adds the new sources to the target but the AUTOMOC custom command does not depend on `AutogenInfo.json`, so ninja never re-runs it: `mocs_compilation.cpp` keeps the old list and the link dies with `undefined reference to vtable for <NewClass>` / `staticMetaObject` / its signals. Deleting just the stale `<build>/<target>_autogen/timestamp` (e.g. `build/external/unisic-kit/unisic-kit_autogen/timestamp`) forces AUTOMOC to re-run and is enough if a full rebuild is too expensive. A clean configure has never had the problem.
- **Runtime helpers shelled out, not linked:** `ffmpeg` (GIF/video encode), `curl` (FTP/SFTP, PUT and S3 uploads), `grim` (wlroots/niri capture), `wl-copy` (clipboard mirror), `kbuildsycoca6` (KDE service-cache rebuild), `pw-dump` (audio-source listing). These are PROGRAMS found at runtime with `QStandardPaths::findExecutable`, not build gates - the no-optional-dependencies rule is about compile-time gates, and a helper the user removed from their own machine must still be detected and degraded around, never crash. Every package declares all feature helpers (`ffmpeg`, `curl`, `grim`, `zip`, `wl-clipboard`, `pw-record`/`pw-dump`/`pw-play`) and one desktop-specific portal backend as hard runtime dependencies, or bundles the helpers in Flatpak/AppImage while the sandbox/session supplies its portal. The AppImage and portable tarball `AppRun` is a bare symlink that sets no `PATH`, and Windows never looks for a program in the exe's own folder, so `main()` puts the binary's own directory first on `PATH` when a bundled `ffmpeg` sits beside it (all three bundles ship one); without that every bundled helper goes unused and the host's copy, or nothing, is found instead (#121). "Absent" is a hand-broken system, not a shipped state. Split-package landmine: Debian's three PipeWire CLIs are `pipewire-bin`; Fedora's are `pipewire-utils`; Arch's `pw-dump` is in `pipewire` while `pw-record`/`pw-play` are in `pipewire-audio`.

**Dependency policy (this is a lightweight app):**
- **Do not add a new library** - Qt module, system `.so`, or bundled source - without a strong justification and maintainer sign-off. Prefer shelling out to an already-required helper, or a small self-contained implementation, over a new link-time dependency.
- **Do not pull in Kirigami, Breeze, KDE Frameworks, Boost, or any heavy framework.** The UI is deliberately hand-built on Qt Quick Basic style. `QQuickStyle::setStyle("Basic")` is set in `main.cpp` for exactly this reason.
- **A new dependency is mandatory from the start or it does not land.** There is no third option: the `HAVE_*` pattern names a code path, it is not permission to ship a build without it. Adding a gate means adding a `unisic_require_failed()` branch AND its packages to every recipe in the same commit (`docs/dev/packaging.md` lists them), and a dependency that some channel cannot carry - Flatpak included, where whatever the manifest does not build the sandbox can never borrow from the host - is a dependency we do not take.
- Keep `CPACK_STRIP_FILES` working; don't add anything that bloats the shipped binary or the Debian/RPM/Arch/AppImage runtime dep lists in `CMakeLists.txt` / `packaging/` without updating them.

**End-user install path (`install.sh`, in the `unisic-website` repo as `static/install.sh` since 0.8.8 - not in this tree).** Separate from building from source: a self-contained bash installer aimed at Linux newcomers, **TUI-only (no CLI)** by design. Run it (`bash <(curl -fsSL https://unisic.app/install.sh)`, or `curl … | bash` - the menu reads `/dev/tty` so a pipe still works) and it opens a **btop-style bordered arrow-key menu** in the terminal's **alternate-screen buffer**: the whole run - menu AND the install's own output - happens in that window, and leaving it restores the terminal to the command line, so only a final thank-you remains. It is one morphing menu whose main screen offers **Install or update / Settings / Remove / Quit** under a green install-status line (`installed_status()` - installed version + auto-update state, or "not installed yet"); each of the first three opens a submenu - Install (the recommended entry = the passwordless portable install, the system package, "install a specific version" → version picker), Settings (auto-updates timer toggle + pre-release toggle, both flip in place), Remove (uninstall, uninstall+purge). Full-redrawn in place; `q`/Esc backs out one level (submenu → main, version picker → Install); `_draw` renders a rounded box; `die()`/`_cleanup` leave the alt screen before printing so errors survive. The single non-interactive entry is the private `--self-update <appimage|tarball|native|flatpak> <prefix> [pre]` - the systemd-user auto-update timer invokes the portable channels, and Unisic's in-app "Install now" (native `/usr` package installs, which can't self-update in place; `UpdateChecker::installViaScript` → `AppContext`/`UUpdatePrompt`) invokes `native` inside a terminal it spawns so the `sudo` password prompt is visible. There are **no user-facing flags**. A machine with **nothing installed gets the self-updating AppImage** in `~/.local` (since 0.8.5): no password, and Unisic then updates itself in place instead of waiting for this script. The native route - Unisic's own repositories: the OBS apt repo (Debian 13, Ubuntu 25.10/26.04), COPR (**Fedora only** - QML links Qt PRIVATE symbols so the rpm is Qt-minor-locked), the OBS pacman and zypper repos - is the second menu entry, x86_64 only (since 0.8.12 the GitHub release carries no `.deb`/`.rpm`/`.pkg.tar.zst`; OBS and COPR build them from the tag, and an aarch64 machine always gets the portable AppImage or tarball, which `install.sh` picks by `uname -m`), and what the in-app "Install now" forces. `auto` resolves an existing install first (native → flatpak → unpacked tarball) so a second copy is never dropped beside one, and falls back from AppImage to the tarball where the AppImage cannot run (`--appimage-version` fails: no `/dev/fuse`/`fusermount`). The AppImage channel is the one install path that writes its own `~/.local/share/applications` entry + icon, `--appimage-extract`ed from the installed AppImage (`install_appimage_desktop`), because `ensureDesktopFile()` deliberately skips AppImage runs - it is for the menu and the portal app id, not for KWin authorization, which a FUSE mount path can never satisfy. A **`flatpak` channel** sits beside them (`install_flatpak`, menu entry shown only when the `flatpak` command exists): the sandboxed app can never update itself, so this script does it from the host. `flathub_has_app()` probes `flathub.org/api/v2/appstream/app.unisic.Unisic` - once the listing is live that remote is the channel (`flatpak update`, and a bundle install is moved over with `--reinstall`), before that it installs the `.flatpak` release asset by bundle. `flatpak_scope()` decides `--user` vs `--system` (a system one goes through `priv`, and `setup_autoupdate` refuses the timer for it - the password prompt has nowhere to go). `auto` never installs a Flatpak on its own, but it does UPDATE an existing one instead of dropping a second copy of Unisic next to it, unless a native package is installed. Native packages self-register their OBS/COPR update repo, so re-running == updating; the menu also uninstalls (± delete settings), installs older versions, and toggles the auto-update timer + pre-releases. It detects the session and CONFIRMS to X11 users after install that screenshots, annotation, uploading, **screen recording (video and GIF) and global hotkeys all work there** - `HAVE_X11`/`HAVE_X11_HOTKEYS` are hard requirements carried by every recipe, so no package can arrive without them; only recording a single WINDOW stays Wayland-only, because the picker is the portal's. Keep it in sync when release-asset names, update repos, or supported distros/channels change. Test with `bash -n static/install.sh` (in `unisic-website`) and the private `--self-update <tarball> <tmpdir>` path (a real download+unpack, no root); the menu itself is driven via a pseudo-terminal. Not covered by `ctest`.

**Flatpak / Flathub (`packaging/flatpak/`).** `app.unisic.Unisic.yml` is the manifest the Flathub submission repository holds verbatim; `build.sh` builds, installs, runs and lints it locally (`--local` swaps the git-tag source for the working tree - never submit that variant); `README.md` is the submission checklist. Runtime is `org.kde.Platform` (Qt 6, KF6, PipeWire); the manifest builds x264 + ffmpeg (the runtime's ffmpeg has no software H.264 encoder at all), leptonica + tesseract + `eng`/`pol`/`osd` data, zxing-cpp, grim, wl-clipboard, an SFTP-capable curl, layer-shell-qt, the libinput stack (libevdev + mtdev + libinput) and ONNX Runtime (x86_64, the upstream release tarball: the one optional feature is bundled here because the sandbox cannot borrow it), and its `finish-args` carry `--device=input` plus `--filesystem=/run/udev:ro` so the pressed-key badge and the click ripple can actually read the devices. **The manifest is the proof of the no-optional-dependencies policy, not an exception to it**: whatever it does not build, the sandbox can never borrow from the host, so a dependency Flatpak cannot carry is a dependency Unisic does not take. Everything the manifest fetches must be pinned with a checksum: the build machines have **no network**. Six code paths branch on `FLATPAK_ID` (KWin fast path off, the two portal app-id registrations skipped, the screenshot permission granted to the flatpak id only, no update staging, `installKind() == "flatpak"` with the Updates pane turned into an explanation, and autostart through `org.freedesktop.portal.Background`) - each is a sandbox limitation, so removing one silently breaks the flatpak while every other channel keeps working. `.github/workflows/flatpak.yml` builds and lints it; `build.yml` calls it on every PR (`local: true`) and `release.yml` calls it (`local: true`, because the `v<version>` tag does not exist yet) to attach `unisic-<version>-x86_64.flatpak` to the release - the asset `install.sh` installs from until Flathub is live. That job is deliberately outside the release job's `needs` (slowest build in the pipeline; a broken Flatpak must not block the packages), so the bundle is uploaded afterwards by `flatpak-asset` and the release job's artifact sweep is pinned to `pattern: unisic-*`. A release bump means: tag, `<release>` entry in `resources/app.unisic.Unisic.metainfo.xml`, then `tag:` + `commit:` in the manifest.

**Windows port (preview, MSYS2 UCRT64).** Screenshots (full screen, region, window), the overlay, the editor, saving, the clipboard, OCR, the tray and global hotkeys were checked by hand on Windows 11, and so was recording: GIF, video and the scrolling capture of the full screen or a region, through the direct-grab source the X11 session uses (the kit's `X11ShmGrabber_win.cpp`, DXGI Desktop Duplication with a GDI fallback, feeding the same sampler and encoder). Recording one window records that window's AREA as a region (`AppContext::startVideoWindowArea()`: the window `UnisicWin::captureTarget()` names, the one the active-window screenshot and the overlay's W key aim at, read through `KWinWindowGeometry_win.cpp` at the trigger), so moving or covering the window during the recording shows; Windows.Graphics.Capture would follow the window and is the upgrade. Background removal is not offered (`BackgroundRemover::available()` is false: no package to install, no runtime download, never run there); OCR defaults to the recognizer built into Windows (`Windows.Media.Ocr`, `WindowsOcr_win.cpp` below, which reads small screen text a second time scaled up), and when that fails or reads nothing PaddleOCR reads next (`BackgroundRemover::ocrAvailable()`, the bundled `onnxruntime.dll` and model, loaded at the first OCR run) and Tesseract last; Tesseract is the other choice in Settings > Capture > Text recognition and the fallback when no Windows OCR language is installed (checked once per session off the GUI thread, `AppContext::checkOcrEngines()`, and then shown in Settings); the kit's `PipeWireGrabber_win.cpp` and `KWinScreencasting_win.cpp` stay stubs that report "unavailable", so the shared code links and takes its existing fallback path. Sound comes from `AudioCapture_win.cpp`, because MSYS2's ffmpeg has no input that reads a playback device: WASAPI loopback for the system sound, a capture endpoint for the microphone, process loopback (Windows 10 2004+) for one application's process tree, each on its own thread writing raw PCM into a named pipe ffmpeg reads like a file, with silence laid into the gaps loopback leaves while nothing plays (ffmpeg times raw PCM by counting samples). `deploy.sh` bundles MSYS2's `ffmpeg.exe` and `ffprobe.exe` with their codec DLLs (about 141 MB of the ~350 MB folder), so a still GIF saves and a recording encodes through the same `FfmpegUtil` path as on Linux; that build is configured `--enable-gpl`, which GPLv3 Unisic may ship. `.github/workflows/windows.yml` builds it, runs `ctest`, stages a portable folder, packs it as `Unisic-<ver>-win-x86_64.zip` (since 0.8.12; `isInstallAsset()` still accepts the older `-windows-x86_64[-experimental]` names, and `release.yml` uploads a second copy as `Unisic-<ver>-windows-x86_64.zip`, because 0.8.11 and older only update from that name), saves one capture as `.png` and one as `.gif` from the zip unpacked by `System32\tar.exe` (checking the GIF signature, because a missing ffmpeg falls back to a PNG under a renamed path), then wraps the same folder in a per-user Inno Setup installer (`packaging/windows/unisic.iss`, see `docs/dev/packaging.md`) and installs, runs and uninstalls it. `build.yml` calls it on every PR (a dev build, the `windows-portable` and `windows-installer` artifacts only); `release.yml` calls it with `build-number:` and its `windows-asset` job attaches the zip and the installer to the release after the release job, like the Flatpak, so a red Windows build never holds back the Linux packages. The same job also packs the folder as an unsigned MSIX for the Microsoft Store (`packaging/windows/pack-msix.ps1`, artifact `windows-msix`) and installs it; a Store install is `installKind() == "msstore"` (no update check, no staging, autostart through a `windows.startupTask` because HKCU is virtualized there), see `docs/dev/packaging.md`. The point of that job is that **Linux stays the place the code is written**: a change made and tested on Linux that breaks Windows goes red there, and the fix is almost always one of the lines below, not a Windows session. Toolchain: MSYS2's UCRT64 gcc and Qt 6, packages exactly as the `pacboy:` list in `windows.yml`. In a UCRT64 shell:

```sh
cmake -B build-win -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build build-win
ctest --test-dir build-win --output-on-failure
packaging/windows/deploy.sh build-win dist-win   # self-contained folder, runs without MSYS2, + ./Unisic-<ver>-win-x86_64.zip
```

How Linux code keeps compiling there, so shared sources stay free of `#ifdef`:
- **Every Linux desktop library probe in `CMakeLists.txt` sits inside `if(NOT WIN32)`** (PipeWire, libinput, LayerShellQt, wayland-client, KF6GuiAddons; the kit does the same for its own). A new Linux-only dependency goes inside such a block or the Windows job stops at configure. The no-optional-dependencies rule still holds per platform: Windows has its own six gates (`HAVE_TESSERACT HAVE_ZXING HAVE_TRANSLATIONS` + `HAVE_WIN32_GDI_CAPTURE` and `HAVE_WIN32_OCR` from the app + `HAVE_WIN32_HOTKEYS` from the kit), checked by `assert-gates` with `platform: windows`.
- **A Linux-only `.cpp` keeps its header and gets a `*_win.cpp` sibling** that implements the same class. `cmake/UnisicWindows.cmake` lists both (`_unisic_linux_only` + `target_sources`), `external/unisic-kit/cmake/UnisicKitWindows.cmake` does it for the kit. Today: `KWinScreenShot2_win.cpp` (the four silent capture calls served by GDI `BitBlt`, so `CaptureManager` needs no Windows branch), `X11Hotkeys_win.cpp` (`RegisterHotKey` behind the X11 class), `NativeSound_win.cpp` (winmm `PlaySoundW`), `WindowsOcr_win.cpp` (the OS recognizer, `Windows.Media.Ocr`, through the header-only C++/WinRT projection of MSYS2's `cppwinrt` package, because mingw-w64 ships no `windows.media.ocr.h`; it runs on the OCR worker in the multithreaded apartment, scales a capture above `MaxImageDimension` down and maps the boxes back, splits each word box into equal per-grapheme slices since the API reports no letter boxes, and declines when no OCR language is installed for the user, so that run uses Tesseract; Linux links the `WindowsOcr.cpp` stub, and `tests/OcrEngineTest.cpp` reads rendered text through it on the Windows runner or SKIPs without an OCR language), `StagedUpdate_win.cpp` (the self-update bootstrap and `UpdateChecker`'s platform members, below), `CardSurface_win.cpp` (the capture card as a topmost tool window placed in its corner, where Linux anchors a layer surface), `RuntimeTools_win.cpp` (the system check asks for the bundled ffmpeg and curl only), `AudioCapture_win.cpp` (WASAPI, above), `ClickCapture_win.cpp`/`KeyCapture_win.cpp` (`WH_MOUSE_LL`/`WH_KEYBOARD_LL` hooks pumped on their own thread, keys mapped to the evdev codes the badge already reads, so `InputPermission_win.cpp` answers Available), `RecordBorderController_win.cpp` (the record frame click-through except over its badge, because `SetWindowRgn` would clip what it paints), `DesktopShell_win.cpp` (autostart as an `HKCU\...\Run` value named after the desktop file name, Show in folder through `explorer /select`, ZIP export written by the linked libarchive with UTF-8 names, since Windows has no `zip.exe` and `System32\tar.exe` fails on non-ASCII names; Linux's `DesktopShell.cpp` keeps the XDG file, FileManager1 and `zip`), `CrashHandler_win.cpp` (a structured-exception filter writing the same report block), and in the kit `X11ShmGrabber_win.cpp` (DXGI, above) plus the two stub grabbers.
- **Headers MSYS2 does not ship have stand-ins** in `src/platform/win/include/` (LayerShellQt, KSystemClipboard, `linux/input-event-codes.h`), each the no-op the Linux code already falls back to. Including a new Linux-only header from a shared file means a stand-in there.
- **POSIX calls MinGW lacks** (`fsync`, `O_CLOEXEC`, `fcntl`...) are shimmed in `external/unisic-kit/src/platform/win/unisic_posix_compat.h`, force-included into every C/C++ file. A shared file starting to use a new POSIX call means one line there.
- **Defaults that must differ** are macros in `src/hotkeys/HotkeyDefaults.h`: Windows reserves Win+Shift+digits, most Win+Shift+letters and Ctrl+Esc, so its capture and record-video keys sit on Print Screen and its emergency stop is Ctrl+Alt+Esc. README lists both sets. The OCR engine default (`ocr/engine`) is `UNISIC_OCR_DEFAULT_ENGINE` in `src/ocr/OcrEngines.h`: `"windows"` there, `"paddle"` everywhere else (Tesseract when PaddleOCR cannot run); an id the build cannot run (settings imported from Windows) reads as Tesseract, and Settings > Capture shows the engine row only where `App.ocrEngines` offers a choice.
- `main.cpp` carries the only real `#ifdef _WIN32` blocks (console control handler in place of the self-pipe, `USERNAME` in place of the UID in the single-instance name). Keep it that way: a new platform difference goes into a sibling file, not an `#ifdef` in shared code.

**Self-update on Windows (since 0.8.8) stages, it never overwrites.** Only a numbered build checks: `release.yml` passes `build-number:` to `windows.yml`, while a PR or local build is `UNISIC_BUILD=dev` and never checks or stages. `-DUNISIC_DEV_BUILD=OFF` is passed explicitly either way, so the exe is a GUI app (`WIN32_EXECUTABLE`) with no console window and no F8 hotkey. The flow is the Linux package-install one (`canSelfUpdate()` is true, `inPlace` false), with the platform members in `StagedUpdate_win.cpp`: `isInstallAsset()` takes `Unisic-<ver>-win-x86_64.zip` or the older `-windows-x86_64[-experimental]` names (never the AppImage), its sha256 is checked against the digest GitHub publishes exactly as on Linux, `setUnpackCommand()` runs `%SystemRoot%\System32\tar.exe -xf` (bsdtar, resolved from the system directory, never from `PATH`) into `%APPDATA%\Unisic\unisic\updates\<ver>\`, and `replaceFile()` flips `updates\current` with `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`, because `std::rename` refuses an existing target there and the pointer could never be flipped twice. The running exe and its folder are never written: Windows will not overwrite a running exe or a loaded DLL. `execStagedUpdate()` runs before `QApplication` and, when `current` names a newer version, starts the staged `bin\unisic.exe` with `UNISIC_STAGED=1`, the same argument tail and the same std handles, then **waits for it and exits with its code**. There is no `exec` on Windows, and the wait is what keeps a shell or script waiting on `unisic.exe --output ...` waiting for the real run; it costs one blocked thread and the launcher's mapped DLL pages. `restartNow()` relaunches through `UNISIC_BOOTSTRAP_EXE` with `UNISIC_RESTART_WAIT_PID`, and the new launcher waits on that process handle (bounded at 30 s) instead of Linux's 1 s `sh` shim, so the old instance's single-instance pipe is gone first. The Developer pane's "Staged update (dry-run)" button and F8 step 5e check the platform half without a release: a hand-written test zip unpacked with the same command, and a pointer replaced over an existing one. Since 0.8.10 the version an automatic check finds is also announced by a tray notification on every platform (`QSystemTrayIcon::showMessage`: a toast on Windows 10/11, the desktop's own notification on Linux; clicking it opens the main window), because the in-app toast needs the window open and the staged update otherwise starts in silence: its text follows the install kind (installs itself, click to install, or update the way you installed it), the once-per-version gate is the existing `updates/lastNotifiedVersion` key, and it is skipped while recording, with notifications off, or with no tray. The Developer pane's "Simulate update" button fires it too, so a dev build (which never checks) can show it.

---

## 4. Repository map

```
src/
  main.cpp              Entry point: QApplication, single-instance socket, signal handlers,
                        QQuickStyle=Basic, KWin .desktop authz setup, CLI dispatch, batch modes.
  AppContext.{h,cpp}    THE facade exposed to QML as context property `App`. Owns every
                        subsystem + the after-capture pipeline (editor/save/clipboard/upload/
                        history), tray icon, hotkey dispatch, filename templating. Largest file.
                        Its diagnostics half is diag/SmokeTests.cpp - SAME class, second .cpp.
  Settings.{h,cpp}      All persisted settings as Q_PROPERTYs. Metaobject-driven export/import.
  ConfigPath.h          UnisicConfig::filePath() - the ONE config file path.
  FilenameTemplate.h    Save-name template expansion (%date%/%time%/%i%/…) + image
                        extension mapping, header-only so tests skip AppContext.

  capture/              KWinScreenShot2 (silent KDE), PortalScreenshot, GnomeScreenshot (niri/
                        GNOME), GrimScreenshot (wlroots), PortalRequest (portal handle pattern),
                        ScreenCastSession (ScreenCast portal for recording), CaptureManager
                        (backend selection + per-desktop fallback chain), KWinWindowGeometry
                        (active-window rect via a throwaway KWin script, KDE only),
                        KWinForceBlur (is a third-party Better Blur fork set to blur the
                        screen under our transparent scroll/record frame? Those frames map
                        with layer-shell scope "dock" so both forks skip them by default; #121).
  editor/              AnnotationCanvas (the core QQuickPaintedItem drawing surface - all tools,
                        selection, undo/redo, compositing in IMAGE-PIXEL space, DPR forced 1.0;
                        used by BOTH overlay and editor), EditorSession.
  overlay/             OverlayController (freezes each screen, one fullscreen OverlayWindow per
                        monitor).
  record/              PipeWireGrabber (libpipewire thread, keeps latest SHM frame), GifRecorder
                        (samples to ffmpeg; also drives MP4/WebM), ClickCapture/KeyCapture
                        (libinput observers, HAVE_LIBINPUT), CursorOverlayPainter (halo/ripples),
                        KeystrokeOverlayPainter (screenkey-style badge; pure logic, unit-tested).
                        GifRecorder picks the frame source at runtime: PipeWire on Wayland, the
                        kit's X11ShmGrabber on an xcb session (openX11Session, no window source).
  upload/              UploadManager (.sxcu-like destinations.json; $text$/$json:$/$regex:$;
                        type:"curl" shells to curl for FTP/SFTP, plain PUT and S3).
  history/             HistoryStore (capture history + thumbnails).
  hotkeys/             GlobalHotkeys (KGlobalAccel/DBus), PortalGlobalShortcuts (non-KDE), and
                       on X11 the kit's X11Hotkeys (XGrabKey). AppContext::m_hotkeyBackend
                       ("kglobalaccel" | "portal" | "x11") names which one won.
  theme/               ThemeController (module QML singleton; system-palette bridge; community
                        themes: <config>/themes/*.json, hot-reloaded), ThemeJson.h (theme-file
                        schema, header-only + unit-tested), IconImageProvider (image://icon/...
                        recolored SVGs / QIcon::fromTheme).
  notify/              CaptureNotification.
  ocr/                 OcrEngine (HAVE_TESSERACT, i.e. always built), OcrEngines (engine ids),
                        WindowsOcr, PaddleOcr (Linux's default engine, on BackgroundRemover's
                        ONNX Runtime; Tesseract when it cannot run).
  diag/                DiagLog (500-line ring + rotated file), CrashHandler (async-signal-safe
                        only), DiagRedact (one choke point, unit-tested), SmokeTests.cpp (every
                        devTest*/`*Check()`/runSmokeTest - AppContext's second translation unit)
                        + SmokeSupport.h (the helpers both halves share).

qml/                   APP-SPECIFIC QML only (module `Unisic`). The shared design system lives
                       in the kit (below); files using it carry an explicit `import Unisic.Kit`.
  ToolCatalog.qml      SINGLETON. Single source of the annotation tool set AND its letter
                        shortcuts; both toolbars build from visibleFor(ctx, hiddenTools) and
                        both keyboard hosts resolve through toolForShortcut().
  Main.qml, OverlayWindow.qml, EditorWindow.qml, NotificationPopup.qml, PreviewWindow.qml,
  TrimWindow.qml, RecordBorder.qml
  pages/               CapturePage, RecordPage (video + GIF in one page), EditPage, HistoryPage,
                        DestinationsPage, SettingsPage
  components/          App-only composites: ToolPropsBar, UWelcome, USystemCheck, UPatchNotes,
                        UUpdatePrompt, UNotifPreview.

external/unisic-kit/   GIT SUBMODULE, module `Unisic.Kit` - the shared design system + a few
                       shared C++ pieces (ThemeController, IconImageProvider, ConfigPath,
                       FfmpegUtil, X11Hotkeys, X11ShmGrabber). Edit here for anything reusable; the app must
                       not grow a private copy of a kit control.
  qml/Theme.qml        SINGLETON. 9 palettes computed from tokens. Property names are load-
                        bearing - ~19 files depend on them. Keep names stable.
  qml/UKeys.qml        SINGLETON. THE keyboard-activation rule (unmodified/claim/activate).
                        The only copy of the explanation; every key handler calls it.
  qml/components/      UButton, UIcon(Button), UCard, USwitch, USlider, UTextField, UComboBox,
                        UValueCombo, UShortcutRecorder/List, UFocusRing, UNameBridge,
                        SidebarItem, ToolChip, ColorDot, MiddleScroll, …

src/platform/win/include/  Windows-only stand-in headers (LayerShellQt, KSystemClipboard,
                       evdev key codes). With cmake/UnisicWindows.cmake and the
                       src/**/*_win.cpp siblings, the whole Windows port (§3). Next to it,
                       src/platform/win/unisic.rc + unisic.ico: the exe's icon.

resources/icons/sym/   Bundled monochrome SVGs recolored by IconImageProvider.
packaging/             Arch PKGBUILD (+ Debian/RPM via CPack in CMakeLists); windows/deploy.sh
                       stages the portable Windows folder and packs the release zip,
                       windows/unisic.iss wraps the folder in the per-user installer,
                       windows/make-icon.py regenerates unisic.ico.
.github/               release.yml + one reusable workflow per package format
                       (appimage (x86_64 + aarch64)/flatpak/nix), which build.yml also calls
                       so every PR test-builds all of them, plus windows.yml (the port,
                       also the release's portable zip). Issue templates.
scripts/               build-appimage.sh, gen-changelog.sh, vm-test.sh, perf-sample.sh
                       (per-thread CPU and wakeups, docs/dev/performance.md). The END-USER installer
                       (install.sh, served at unisic.app/install.sh) is NOT here: it lives in
                       the unisic-website repo as static/install.sh since 0.8.8 (see §3).
```

The whole `src/` tree is ~8.9k lines. It is meant to stay comprehensible in an afternoon. If a file balloons, that is a smell - prefer extracting a focused helper over piling onto `AppContext.cpp`.

---

## 5. Lightweight discipline

Concrete rules, not vibes:

- **Startup path is sacred.** `main.cpp` runs a tight sequence; a CLI capture (`unisic --region`) forwards to the running instance over a local socket and must return in tens of milliseconds. Do not add blocking work, network calls, disk scans, or synchronous D-Bus round-trips to the startup or CLI-dispatch path. Heavy setup goes behind `QTimer::singleShot` / lazy init / a worker.
- **Batch modes (`--export-settings`/`--import-settings`) run headless and must never boot the tray, QML engine, or hotkeys.** Keep them that way.
- **Idle cost is zero, and that is measured, not argued.** `docs/dev/performance.md` is the resource contract: budgets per state (tray idle: 0 CPU ticks and under 1 wakeup/s in 60 s, no child process) and nine rules. The ones broken most often:
  - **Nothing runs without a consumer.** A repeating timer, an infinite animation or a poll stops when nobody can see its result, and a QML item's `visible` stays true while the window is hidden to the tray, so the gate is `root.visible && root.Window.window !== null && root.Window.window.visible`.
  - **A child process exists only while a user-visible job needs it**, one per job, ended on every exit path.
  - **The GUI thread never waits**: no `waitFor*`, no blocking D-Bus call, no whole-file read on a path the user can trigger twice.
  - **Unchanged input produces no work**: compare with what was done last before sending a frame, emitting NOTIFY, rebuilding a model or calling `update()`.
  - **Every buffer has a byte limit**, stated where it is declared.
  - **Done means measured**: `scripts/perf-sample.sh <pid> 60` before and after, from a Release build, in the commit message. A number that did not improve means the change goes back out.
- **Lazy-construct expensive subsystems.** Don't spin up PipeWire, the QML editor, or capture backends until first use. Tear them down when done.
- **No speculative generality.** No plugin frameworks, config abstraction layers, or "we might need it later" indirection. YAGNI is the default answer.
- **Prefer deletion.** Dead code, unused settings, half-finished features, and commented-out blocks are liabilities in a lightweight tool. Remove them.
- **Watch the shipped size.** Bundled resources (icons, QML) are compiled into the binary via `qt_add_resources` / `qt_add_qml_module`. Don't embed large assets. SVG icons only, kept minimal.

---

## 6. Memory-safety and leak discipline (Qt)

Qt's ownership model is the #1 source of leaks and use-after-free here. Rules:

- **Every `QObject` gets a parent, or an explicit owner.** Parented objects die with the parent - that is the primary lifetime mechanism. A parentless `new QObject` that nobody stores is a leak.
- **Never `delete` a QObject that has pending signals/events queued to it. Use `deleteLater()`.** See the single-instance socket handling in `main.cpp` (`QObject::connect(socket, &QLocalSocket::disconnected, socket, &QObject::deleteLater)`) - follow that pattern.
- **Disconnect or scope lambdas that capture raw pointers.** A lambda connected to a long-lived object that captures a soon-to-die pointer is a dangling-capture crash. Give the connection a context object (the 3-arg `connect`) so it auto-disconnects when that object dies.
- **Temp files must be cleaned up on every exit path**, including signals. `main.cpp` installs SIGINT/SIGTERM/SIGHUP self-pipe handlers *specifically so destructors run* (QSettings flush, temp-file cleanup, tray teardown). If you create temp files (GIF/video intermediates, capture scratch), ensure they are removed on success, failure, AND signal-triggered quit. Prefer `QTemporaryFile`/`QTemporaryDir` with RAII scope.
- **Child processes (`ffmpeg`, `curl`, `grim`) must not outlive the app and must not leak.** Set `SOCK_CLOEXEC`-style hygiene (see the self-pipe: CLOEXEC so children don't inherit it). Kill/await child processes on teardown; don't leave zombie ffmpeg encoders after a cancelled recording.
- **PipeWire / D-Bus resources are manual.** `PipeWireGrabber` runs its own thread and holds SHM frames - join the thread and release buffers on stop. D-Bus `PortalRequest` handles follow the Request/Response pattern; close/clean the handle, don't leak the object path subscription.
- **Threads: `Qt::Concurrent` / worker threads must be joined or their futures awaited before teardown.** Don't touch GUI objects from a worker thread (see the `IconImageProvider` note in §9 - `QIcon::fromTheme`/`qApp->palette()` are not thread-safe).
- **QImage/QPixmap are cheap-copy (implicitly shared) but big when detached.** In `AnnotationCanvas` and the record path, avoid gratuitous deep copies of full-resolution frames in hot loops. Reuse buffers (see the `memcpy` mask trick in §8).
- **When you add a subsystem, add its teardown in the same PR.** Construction and destruction are one change, not two.

**Before committing anything nontrivial, mentally trace: who owns this object, and when/where does it die?** If you can't answer, it's probably a leak.

---

## 7. Correctness landmines (hard-won - do not relearn these)

Each of these cost real debugging hours and is now load-bearing. Changing the surrounding code without understanding them reintroduces the bug.

### Settings / persistence

- **NEVER use a QSettings group named `general`/`General` (any case).** It collides with INI's magic `General` section: writes serialize as `[%General]`, a *fresh* process parses that back as group `"General"`, and QSettings reads are case-sensitive so the read misses and returns defaults **every launch**. This was the root cause of "General-tab settings reset on every restart." General-tab settings are **top-level bare keys** (plain `[General]` section) for exactly this reason. Qt's own docs warn: "Do not use a group called 'General'."
- **Verify persistence from a FRESH process, never the writing process.** QSettings reads served from the in-process `QConfFile` cache will *lie* - a round-trip can "work" in-process while being broken on disk. Launch a second process and dump `allKeys()` to check.
- **QSettings only flushes on `sync()`/destructor.** Abnormal exit loses everything since launch. That's why there's a debounce-sync (~800 ms after writes) + `aboutToQuit` + the self-pipe signal handlers. Don't remove them.
- **Check `QSettings::status()`.** A corrupt/unwritable config (classic trigger: `~/.config/unisic` owned by root after one `sudo`-launched run) silently returns *all defaults*. Surface it, don't paper over it.
- **One config file:** `~/.config/unisic/unisic.conf` (lowercase) via `UnisicConfig::filePath()` in `src/ConfigPath.h`, shared by `Settings` and `ThemeController`. Don't reintroduce a second path or a QSettings-org-derived path.
- **Settings export/import serializes Q_PROPERTYs via the metaobject**, not raw QSettings keys (raw keys omit defaults). When you add a setting, add it as a `Q_PROPERTY` so it flows through export/import automatically.
- **Native file dialogs = C++ `QFileDialog`** (Q_INVOKABLE on `AppContext`), NOT the QML `QtQuick.Dialogs` `FileDialog` - the QML one renders as the ugly Basic-styled fallback under the forced Basic style.

### Hotkeys (KGlobalAccel / D-Bus)

- **`GlobalHotkeys::setShortcut` on a user edit must use flag `0x2|0x4` (SetPresent|NoAutoloading), not `0x2` alone.** With autoloading left on, the daemon *ignores* new keys for an action that already has a stored binding and returns the OLD keys. Startup `defineAction` uses `IsDefault (0x8)` only - it sets the default column and does NOT clobber a user's active binding on restart. (Adding `SetPresent (0x2)` at startup *clears* the binding on some daemons.)
- **`setShortcut` returns the keys ACTUALLY in effect** - compare reply vs requested to detect a silent conflict (another owner holds the combo). But don't report "conflict" when the daemon simply isn't present (non-KDE).
- **KGlobalAccel is gated on `XDG_CURRENT_DESKTOP` containing KDE.** D-Bus-activating `kglobalacceld` on GNOME/sway "works" but never fires - fake availability. Non-KDE uses `PortalGlobalShortcuts`; the bind *response* is the truth, not interface presence.

### Capture (per-compositor)

- **KWin `ScreenShot2` requires the installed `.desktop` file to declare `X-KDE-DBUS-Restricted-Interfaces` AND for `/proc/<pid>/exe` to match its quoted `Exec`.** A stale/unquoted Exec path silently breaks authorization, and so does a relative one: the installed `Exec` must be an absolute path, or KWin refuses `ScreenShot2` on every packaged install and silently falls back to the portal (`docs/dev/architecture.md`). `main.cpp::ensureDesktopFile()` handles this - including a `kbuildsycoca6` rebuild so it works in the same session - and deliberately **skips it for AppImage runs** (transient FUSE mount path goes stale every run). Don't "simplify" this away.
- **niri: any multi-monitor setup deterministically fails both the GNOME-direct and portal Screenshot paths** (niri's `ensure!(outputs.len() == 1)`), and niri implements no window/area/interactive screenshot over D-Bus. The working path is `grim` (`wlr-screencopy`). `CaptureManager::workspaceFallback` encodes the per-desktop chain - don't flatten it.
- **`allowInteractive` must stay `true` for single-capture** (fresh-install safety net) **and `false` for the overlay freeze.**
- **X11: never decide "X11" from `WAYLAND_DISPLAY`/`DISPLAY` presence.** Capture routing uses `XDG_SESSION_TYPE == "x11"` (`CaptureManager::isX11Session()`) because a stale `WAYLAND_DISPLAY` survives a Wayland→X11 relogin in the systemd user environment and would send the capture to a dead or *foreign* compositor; that same guard is why `grim` is skipped there. The runtime code paths (recorder, hotkeys) key on `QGuiApplication::platformName() == "xcb"` instead - what Qt actually connected to. Two different questions, two different tests; don't unify them.

### Overlay / editor (Qt Quick)

- **`AnnotationCanvas` composites in image-pixel space with DPR forced to 1.0.** Export is exactly what's rendered. Don't reintroduce DPR scaling into the compositing math.
- **`QImage::convertToFormat(Format_Alpha8)` from `Format_Grayscale8` yields ALL-OPAQUE** (it routes through RGB). Build Alpha8 by per-scanline `memcpy` of the gray bytes - see `grayToAlpha` in `AnnotationCanvas.cpp`. Using `convertToFormat` silently no-ops mask cutouts and their previews.
- **Children of a `Flickable` live in the moving `contentItem`** - measuring pointer displacement there feeds the scroll back into itself (runaway/decay). Capture positions in SCENE coords (`mapToItem(null, ...)`) at event time. See `qml/components/MiddleScroll.qml`.
- **Qt Quick double-click fires: press, release, press, dblclick** - the second press lands synchronously *before* `mouseDoubleClickEvent`, before any queued watcher can run. Guard press-handler side effects that might be the first half of a confirm gesture.
- **`QQuickPaintedItem` texture = item size × DPR;** past ~8-16k device px it exceeds GPU texture limits (blank canvas). Zoom is capped by item dimension (~6000 logical px/side, DPR-aware, re-clamped on `imageChanged` because undo-crop can grow the image).

### Process / single-instance

- **Single-instance socket is keyed on UID alone** (`app.unisic.Unisic.<uid>`, `app.unisic.UnisicDev.<uid>` for a dev build, `USERNAME` in place of the UID on Windows), deliberately not on any session/display env var - those disagree across autostart vs click vs keybind-spawn and would split into duplicate instances (double hotkey dispatch, racing QSettings writers). A CLI capture flag forwards to the running instance and must trigger the action there, not just raise the window.
- **A running release AppImage owns the socket** (`/tmp/app.unisic.Unisic.<uid>`), so a dev `./build/unisic` will *forward and exit in ~60 ms* - your code never runs. See §11.
- **`createSingleInstanceServer` takes the `QLockFile` BEFORE its handoff probe and `listen()`, and keeps it until the server listens.** On Windows `listen()` never refuses a taken name: Qt creates the named pipe without `FILE_FLAG_FIRST_PIPE_INSTANCE`, so two simultaneous starts both listen and both boot. The lock is the only thing that makes the second one find the first.

### QML singleton trap

- **Do NOT `qmlRegisterSingletonInstance` `ThemeController` into the `Unisic` URI.** It clobbers the module's other `QML_ELEMENT` C++ types (e.g. `AnnotationCanvas` becomes "not a type"). `ThemeController` is a module QML singleton; `IconImageProvider` shares the one engine-created instance via `ThemeController::instance()`.

### Windows port

Each of these passes every Linux build and test and breaks only on Windows, so only the `windows` CI job can catch it.

- **Close a `QFile` before a `QSaveFile` commits over the same path.** Windows refuses to rename over a file that still has an open handle, so `commit()` returns false. `ShortcutBinder`'s COSMIC and labwc installers read the config, then rewrote it with the reader still open: on Linux that is fine, on Windows all eight of their tests failed. Call `in.close()` once the read is done.
- **`std::rename` does not replace an existing file on Windows.** `rename(2)` does, so renaming a `.part` over its target works on every Linux build and, on Windows, fails from the second time on, when the target exists. The updater flips its `updates\current` pointer through `UpdateChecker::replaceFile()` (`MoveFileExW(MOVEFILE_REPLACE_EXISTING)` in `StagedUpdate_win.cpp`); a new replace-by-rename uses that or `QSaveFile`.
- **The test binaries are GUI apps on Windows** (`qt_add_executable` sets the subsystem), so a failing test prints nothing and `ctest` only reports an exit code. Rerun the binary with `-o out.txt,txt` and read the file.
- **`DiagLog`'s message handler is uninstalled by a static destructor declared last in `DiagLog.cpp`.** On Windows every DLL's static destructors run at process detach, Qt6DBus logs from there, and without the uninstaller that log reaches a handler whose ring buffer is already destroyed. Keep it the last object in that file.
- **`WIN32_LEAN_AND_MEAN` is not optional.** Without it `<windows.h>` pulls in `ole2.h`, whose `interface` macro breaks `QDBusConnection::interface()` in `main.cpp`. `NOMINMAX` keeps its `min`/`max` macros off `std::` and Qt.
- **Win+Shift+letter defaults do not work.** `RegisterHotKey` fails with error 1409 (already registered) for Win+Shift+F/S/W/R/T and the digits, all owned by the shell. A bare Print Screen registers fine but goes to the Snipping Tool until the user turns off "Use the Print screen key to open screen capture"; `X11Hotkeys_win.cpp` reads that switch from the registry and reports the key as a conflict while keeping it registered, which is why region also defaults to Ctrl+Print.
- **Windows never posts the key-down for Print Screen, only the key-up, and Qt drops a key-up whose key-down it never saw**, so QML gets no event at all for a Print chord (measured: a plain Win32 window gets `WM_KEYUP` Print, the QML recorder got nothing). A chord registered with `RegisterHotKey` (ours included) reaches the hotkey sink as `WM_HOTKEY`, never the focused window. Together they left the Settings recorder deaf to every default capture key. While a recorder listens, `AppContext::setShortcutRecording` turns on `PrintKeyRelay` (`PrintKeyRelay_win.cpp` posts Print, with the held modifiers, to the focused window on that key-up) and releases the native grabs (win32 and x11), keeping only the emergency stop. A `Keys.onReleased` handler for Print cannot replace the relay, and the action keys must stay released during a recording.

---

## 8. UI / QML conventions

- **All colors come from the `Theme.qml` singleton's tokens** (`external/unisic-kit/qml/Theme.qml`, reached with `import Unisic.Kit`). Never hardcode a hex in a component. The mandatory palette (§1) is enforced through Theme. `Theme.qml` property names are consumed by ~19 files - **keep names stable**; renaming a token is a breaking change across the UI.
- **`ToolCatalog.qml` is the single source of the annotation tool set.** Add/remove/reorder tools there; both toolbars build from `visibleFor(ctx, hiddenTools)`. Don't hardcode tool lists in a page.
- **Icons are freedesktop `iconName`s via `UIcon`**, not emoji, not inline SVG in components. `IconImageProvider` serves `image://icon/<name>?color=%23RRGGBB&sz=NN&v=<rev>`. `UIcon` must stay `asynchronous: false` - the provider runs on the GUI thread and `QIcon::fromTheme`/`qApp->palette()` are not thread-safe.
- **Reuse the kit's `components/` primitives** (`UButton`, `USwitch`, `UComboBox`, …) - don't reinvent a styled control inline, and put anything reusable you do add in the kit rather than beside it. Four kit singletons own the cross-cutting rules and each is the only copy of its rule: `UKeys` (keyboard activation and the modifier guard), `UFlyout` (flyout containment: parent a popup to its ANCHOR, set `margins: UFlyout.margin`, size it through `UFlyout.fitHeight` - it still escapes `Flickable` clipping, and it can no longer hang off the window or cover its own field), `UNameBridge` (accessible names from row captions) and `UFocusRing` (focus ring + the inset rule), plus `FocusScroll` for keyboard focus inside a Flickable. Route new controls through them instead of matching the old per-component pattern.
- **No Kirigami, no Breeze QML, no Qt Quick Controls default styling.** Basic style is forced globally.
- **Theme awareness:** the "system" theme bridges the live palette via `ThemeController`. Don't hardcode light/dark assumptions.
- **Translate every user-facing string.** Wrap it in `qsTr()` (QML) / `tr()` (C++) **and** fill it in all eight `i18n/unisic_{en,pl,es,it,fr,ru,de,zh_CN}.ts` files (English == source text). Workflow: add the call → `cmake --build build --target update_translations` (lupdate appends new strings as `type="unfinished"`) → fill every unfinished `<translation>` in all eight and drop the marker. A plain build bakes `.qm` into the qrc, so `unfinished`/empty entries silently fall back to English - never ship those. Keep placeholders (`%1`), tokens (`%date%`), globs, and tool names verbatim; match the existing per-language sound-cue convention. New QML files must be listed in `qt_add_qml_module` so lupdate scans them.
- **Layout rules, which are contract and not taste:**
  - **Nothing moves, grows, or appears under the pointer.** Hover feedback is colour only - no scale, no translate, no shadow lift, no control that fades in on hover. A control that does not apply right now **stays and disables**; flipping its `visible` reflows the row and slides its neighbours under the pointer mid-click. (Both were real regressions: the tool swatches scaled on hover, and the Servers list hid the active row's Use button.) The one sanctioned exception is a **drag** overlay - a drag state is not a hover response, and it must stay input-transparent.
  - **One full-width grid per page.** Every option is a bordered `USettingRow`-style card in the same visual language as Settings; don't invent a second column width or a bespoke inline control. The four sanctioned exceptions are the right-hand settings columns of the Capture page (`CapturePage.qml`, `Accessible.name` "Capture options"), the Record page (`RecordPage.qml`, "Recording options"), the Clips page (`ClipsPage.qml`, "Clip options": replay length, automatic start, audio, the on-screen indicator and the clip editor defaults, the same `Settings` properties as Settings > Clips) and the Edit page (`EditPage.qml`, "Editor defaults"), all the shared `qml/components/Inspector.qml`: each holds settings, not content, and keeps them in view while the tiles change (after-capture switches, upload server, delay, cursor and Repeat last region; format, frame rate, quality, duration, cursor, audio and replay length; the editor layout, stroke colour, stroke width, text size and the two "always start with the defaults" switches, the same `Settings` properties as Settings > Editor, plus the page's "Good to know" notes). Do not grow a second column on any other page.
  - **The main pages must still fit above the fold at the default 1060×700 window.** Adding a card to a page that already fills it is a layout change, not a free addition - check it at that size before claiming it fits.
- **Bringing a file IN goes through ONE router**, `AppContext::openPath()` (image → editor, recording → trim window, anything else → a toast): the Edit page's file dialog, the main window's `DropArea` (`openDroppedUrls`/`openImageData`) and Ctrl+V (`pasteFromClipboard`) all end there, so no payload can land silently. What the file IS decides, never what the drag source or the dialog filter claimed. Anything the UI says BEFORE the drop must agree with what that router will accept: the drop overlay promising "Drop to open in the editor" for a payload `openPath()` then refuses is a bug, and where the answer genuinely cannot be known at drag time (a source that has not handed over its urls yet), the overlay must stay neutral and let the toast explain.
- **A page's MODE is a persisted `Settings` property, never page state.** Every page lives behind a `Loader` that is *destroyed* on navigation, so a mode kept in the page resets the moment the user walks away. `RecordPage.qml` hosts both video and GIF behind one Video/GIF segment (`GifPage.qml` is gone; the two still have separate `AppContext` entry points) and remembers which half is showing in `Settings::recordPageMode` (`ui/recordMode`). Its Screen/Region/Window source tiles and its Pause/Stop/replay tiles keep their places across the flip and while a recording runs, and only enable/disable - GIF has no window source, and the Window tile's subtitle says why - and their titles deliberately do not change, because swapping them would reflow the row; only the subtitle under a title follows the mode. That makes the navigation rail (`Main.qml`, 76 px, `RailItem`, a `SidebarItem { stacked: true }`: icon above label) six entries (Capture, Record, Clips, Edit, History, Servers) plus Settings pinned to its bottom, with page shortcuts `Ctrl+1`…`Ctrl+7` in rail order (7 = Settings, same as `Ctrl+,`). Page INDICES are not rail order: Clips came last and is `currentPage` 6, so every `openPage(i)`/`navigate(i)` kept its number - keep the rail, the `Loader` list and the shortcut list in sync. The header above it (`chromeTop`, 44 px) stays with system decorations too: it carries the version chip (release notes), the search field (`HeaderSearch.qml`, `Ctrl+K`) and the recording pill, and only its window buttons and drag-to-move go away.

### Accessibility contract (applies to every new control)

- **Tab walks the interface.** A focusable control sets `activeFocusOnTab`, draws a `UFocusRing` in the accent colour while focused, and activates on Space/Enter through the SAME `_activate()` function its `MouseArea` and `Accessible.onPressAction` call - pointer, keyboard and assistive tech must never drift apart.
- **Every control carries `Accessible.role` and `Accessible.name`, plus its state** (`checked`/`checkable`/`selected`/`editable`). A composite item names itself **once**: the container gets the assembled name and each label inside sets `Accessible.ignored: true` (ignoring the `Column` instead only promotes its children).
- **Never a blanket `Keys.onPressed` with an unconditional accept on a focusable control.** Use the dedicated handlers (`Keys.onSpacePressed`/`onReturnPressed`/`onEnterPressed`) routed through `UKeys.activate`/`UKeys.claim`, or a focused tile swallows the window's `Ctrl+1`…`Ctrl+7`/`Ctrl+V` and the editor's `Ctrl+Enter`. In a plain `Keys.onPressed`, the bare-key test is `UKeys.unmodified(event)` - one shared rule (it masks `KeypadModifier`, which a hand-written `=== Qt.NoModifier` does not), never a hand-rolled comparison.
- **Two places are deliberately OUT of the tab chain and must stay out:** the **history grid** (the `GridView` owns keyboard navigation via `currentIndex` + its own `Keys` handler; per-tile tab stops would make Tab walk a hundred captures and move a different cursor than the ring shows - AT-SPI still enumerates and Presses them), and the **capture overlay's toolbar** (`activeFocusOnTab: false` on every chip and button: there Space/Enter mean "confirm the capture" and the overlay holds an exclusive keyboard grab). The overlay keeps its own vocabulary instead - the tool letters from `ToolCatalog`, Space/Enter to confirm, Escape to cancel.

---

## 9. Style, conventions, and scope

- **Match the surrounding code.** Comment density, naming, and idiom in this repo lean toward *explaining the non-obvious "why"* - the D-Bus flag, the Wayland quirk, the case-collision. Terse where obvious, a paragraph where a future reader would otherwise reintroduce a bug. Mirror that.
- **C++20, Qt idioms:** `QStringLiteral`/`QLatin1String` for literals in hot paths, signal/slot over polling, RAII for resources, `const` correctness. Follow the existing files.
- **Keep the diff scoped.** Fix the thing asked; don't opportunistically reformat, rename, or "modernize" unrelated code - it obscures the real change and risks the landmines above. A separate cleanup PR is fine.
- **Don't grow `AppContext`.** It's already the largest file and the central facade. New behavior usually belongs in a focused subsystem class that `AppContext` wires up, not another 200 lines in `finishCapture`. Its diagnostics already live in a second translation unit, `src/diag/SmokeTests.cpp`: a new `devTest*`/`*Check()` is declared in `AppContext.h` and DEFINED there, never back in `AppContext.cpp`. A helper both files need loses its `static` and gets a declaration in `src/diag/SmokeSupport.h`.
- **After-capture actions fire independently and immediately** in `AppContext::finishCapture` - copy/save/upload/editor each run on their own; the editor never blocks the others. Preserve that independence.
- **Version string is single-sourced** from `project(... VERSION x.y.z)` in `CMakeLists.txt` via `UNISIC_VERSION`. Don't hardcode a version elsewhere.
- **Every new user-facing feature or path is wired into BOTH** the F8 smoke test (`AppContext::runSmokeTest`) and its own per-action button in the Settings Developer pane (`docs/dev/pipelines.md`).
- **No em dashes** anywhere in text written here - UI strings, comments, docs, commits. Plain `-` only.
- **Never compile an Imgur Client-ID in.** It identifies the application, so one shipped ID caps every user together and makes whoever registered it answerable for strangers' uploads (`docs/dev/architecture.md`).
- **Removed on purpose, do not reintroduce without asking**: smart pick + `ObjectDetector`, the `HAVE_ONNX` compile gate and U-2-Net (dropped in 0.7.1b; background removal came back in 0.8.10 as BiRefNet lite on a `dlopen()`ed runtime, approved by the user, see §3), and the guided tour. The tour is closed for good, not parked: a tour worth having points at the real UI from outside it, and Wayland gives no client its own window position or anything else's, so it can never be more than a slideshow inside our own window - `UWelcome` already covers that ground. Do not propose it, and do not re-add `UTour` strings to `i18n/**`.
- **The user-facing docs are part of the change, not a follow-up.** `README.md` states lists - shipped languages, formats, supported sessions, hotkey defaults - and they rot silently; it deliberately carries no tool or theme counts, so do not add any back: nothing builds them, no test fails, so a stale line survives until a user is misled by it. Whenever a change adds or removes something the README enumerates, update the README in the SAME commit, and check `AGENTS.md`/`docs/dev/**` for the same fact stated a second time. The same claims are duplicated in the sibling `unisic-website` repo (`content/docs/**`, `lib/i18n/dictionaries/**`); update them too when that repo is available, and say plainly that they still need updating when it is not. Do not wait to be asked - "the README says five languages, we ship seven" is a bug report, and the fix belongs with the change that caused it.

---

## 10. Verifying a change (do NOT skip this)

This app is GUI + Wayland + D-Bus + external processes. Unit tests (`tests/`, run via `ctest` in the build dir) cover the pure-logic parts - Settings persistence (fresh-process round-trip), filename templating, shortcut formatting, version compare, annotation canvas, history filter - but barely touch the Wayland/D-Bus capture paths. **The real verification is exercising the affected flow on a live Wayland session and observing behavior** - not "it compiles."

Before you claim a change works:

1. **Build clean:** `cmake --build build` with no new warnings.
2. **Kill every running instance first - including AppImages.** A running release AppImage (process `AppRun` / `Unisic-*.AppImage`, *not* `unisic`) owns the single-instance socket; your dev build will forward to it and exit in ~60 ms, so your fix never runs and it looks "still broken." Detect: `ps aux | grep -iE 'AppRun|AppImage'` and `ss -xlp | grep unisic`. `pkill -x unisic` does NOT kill an AppImage - use `pkill -f AppImage`. Also remove a stale socket after a crash.
3. **Exercise the actual flow**, e.g.:
   - Capture change → run each of `unisic --fullscreen`, `--region`, `--window`, `--gif` on the target compositor.
   - Settings change → change it in the UI, fully quit, relaunch a **fresh process**, confirm it persisted (fresh process - see §7).
   - Hotkey change → set it in-app, confirm it actually fires (KDE) or falls back cleanly (non-KDE).
   - Recording change → record, confirm the output plays and no `ffmpeg` process is left behind.
4. **Watch for leaks and stragglers:** no orphaned `ffmpeg`/`curl`/`grim`, no runaway CPU at idle, no growing RSS after repeated captures.
5. **If you touched capture/hotkeys and can only test one compositor, say so explicitly** in the PR - the fallback chains differ per desktop and an untested branch is a likely regression.
6. **If the change touches recording, hotkeys or the record border, name the session type too** (Wayland or X11). The X11 halves have their own dev buttons and F8 lines - `devTestX11Record` / `devTestX11Hotkeys`, both defined in `src/diag/SmokeTests.cpp` - and they report `SKIP (not an X11 session)` off X11, so a green F8 on Wayland proves nothing about them.

Never report "done" for an untested runtime change. If you couldn't run it, state that plainly and describe what still needs verification.

---

## 11. Commits and PRs

- **Conventional Commits:** `feat:`, `fix:`, `refactor:`, `docs:`, `chore:`, etc. Subject in imperative mood, ≤ ~72 chars. See `git log` for the house style (e.g. `fix: migrate legacy settings from "general" group to top-level keys...`).
- **Explain the "why," especially for a landmine fix.** A one-line "fix settings reset" is useless to the next person; name the mechanism (the `[%General]` case-collision) so the fix isn't undone.
- **Credit the bug reporter.** When a fix closes a GitHub issue, reference the issue in the commit (`Fixes #51` / `Closes #51`) so it links, AND thank the reporter by name in the `resources/CHANGELOG.md` entry ("Thanks to <handle> for reporting this (#51)") - bilingual EN/PL like everything else there. Users who report bugs are the reason we know about them; the changelog is where they get named.
- **Branch off `main`; don't commit or push unless the human asks.** Never force-push shared branches.
- **One logical change per PR.** Keep it reviewable.
- **PR description checklist** (see §12) - state what you tested and on which compositor.
- The GitHub release pipeline is `.github/workflows/release.yml`; packaging metadata lives in `CMakeLists.txt` (CPack), `packaging/arch/PKGBUILD` (OBS), `packaging/flatpak/` and `packaging/aur/` (`unisic` + `unisic-bin`). If a change affects runtime deps or installed files, update all relevant ones - a dependency added only to `packaging/arch/PKGBUILD` makes `packaging/aur/sync.sh` refuse to publish, which is the intended failure.

---

## 12. Definition of done - checklist

Before opening a PR, confirm:

- [ ] Builds clean (`Release`, Ninja), no new compiler/QML warnings.
- [ ] **No new dependency** (Qt module, `.so`, bundled lib) without justification + sign-off. Any dependency that does land is REQUIRED - a `unisic_require_failed()` branch at configure time, and its packages added to `packaging/**`, `.github/workflows/**`, `unisic.spec`, `nix/package.nix` and the Flatpak manifest in the SAME commit.
- [ ] **No leak:** every new `QObject` has an owner; temp files/processes/threads/D-Bus handles are torn down on all exit paths (incl. signals).
- [ ] **No landmine reintroduced** (§7): no `general` QSettings group; DPR-1.0 compositing intact; `setShortcut` flags correct; single-instance/socket semantics intact; no `ThemeController` register into `Unisic` URI.
- [ ] Persistence changes verified from a **fresh process**.
- [ ] Colors from `Theme.qml`; tools from `ToolCatalog.qml`; icons via `UIcon`; reusable controls in the kit, not beside it.
- [ ] **Nothing moves/appears under the pointer**, no control toggles `visible` where disabling it would do, and the touched pages still fit above the fold at 1060×700.
- [ ] **New controls are keyboard- and screen-reader-complete**: `activeFocusOnTab` + `UFocusRing`, Space/Enter through the same `_activate()` the pointer uses, `Accessible.role`/`name`/state, no blanket `Keys.onPressed`.
- [ ] **Exercised the real flow on a live Wayland session**; compositors tested are named in the PR. No orphaned helper processes, no idle CPU/RAM growth.
- [ ] **`resources/CHANGELOG.md` entry** (bilingual EN/PL, current beta heading, never a new heading mid-beta) for every user-facing change, and **every README/docs count or list the change invalidates is updated in the same commit** (§9).
- [ ] Diff is scoped - no drive-by reformatting or unrelated renames.
- [ ] Startup / CLI-dispatch / batch-mode paths unchanged in cost (no new blocking work).
- [ ] **Resource contract held** (`docs/dev/performance.md`): every new timer, animation, poll and child process has a consumer and stops with it; the budget rows for the states touched are measured before and after with `scripts/perf-sample.sh`; a new recurring source is added to that file's table.
- [ ] Feature actually belongs in Unisic (§1) - not creep.

---

## 13. Quick "do NOT" list

- ❌ Route a **Wayland** session through X11, screen-scrape, or bypass the security model. (An X11-*session* path, gated on `xcb` and compile-guarded, is supported - §1.)
- ❌ Introduce a QSettings group named `general`/`General`.
- ❌ Verify persistence by reading from the writing process.
- ❌ `qmlRegisterSingletonInstance(ThemeController)` into the `Unisic` URI.
- ❌ Use `convertToFormat(Format_Alpha8)` on grayscale mask data.
- ❌ Measure Flickable-child pointer motion in content coords.
- ❌ Add Kirigami / Breeze / KDE Frameworks / Boost / any heavy framework.
- ❌ Hardcode colors, tool lists, version strings, or config paths.
- ❌ Move, scale, or reveal a control under the pointer, or toggle a control's `visible` when it just doesn't apply (disable it instead).
- ❌ Add a focusable control with no `Accessible.role`/`name`, no `UFocusRing`, or a blanket `Keys.onPressed` that eats the window's chords.
- ❌ Hand-roll a bare-key modifier test instead of `UKeys.unmodified(event)`.
- ❌ Keep a page's selected mode in the page (its `Loader` is destroyed on navigation) - persist it in `Settings`.
- ❌ Block the startup / CLI-forward / batch-mode paths.
- ❌ Help anyone forge `unisic.stats`: never quote its signing key, compute a `sig`, or explain how an edited file passes. Decline; maintaining the format with the website is normal work.
- ❌ `new` a QObject with no owner, or `delete` one with pending events.
- ❌ Leave `ffmpeg`/`curl`/`grim` children or worker threads running after teardown.
- ❌ Gate a QML `Timer` or infinite animation on the item's `visible` alone (it stays true in the tray), or start a process from a timer that runs hidden.
- ❌ Claim a performance change without `scripts/perf-sample.sh` numbers from before and after.
- ❌ Assume KWin, `kglobalacceld`, Breeze, `grim`, or `curl` is present - detect and degrade.
- ❌ Report "done" on a runtime change you didn't actually run.
- ❌ Add features the screenshot/record/share workflow doesn't need.
- ❌ Ship a language, theme, tool, format or hotkey without updating the lists in `README.md` and the website docs (§9).

---

*When this file and the code disagree, the code is authoritative - but fix the drift: update this file in the same PR.*
