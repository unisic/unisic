# Developing Unisic (Rust)

A rewrite of [Unisic](https://github.com/unisic/unisic) in Rust on
[GPUI](https://www.gpui.rs), the UI framework of the Zed editor. The C++/Qt Quick app is
still the released product. It will be removed once this port is judged fully ready. The
port aims at every desktop system: Linux and Windows on equal terms, macOS after them.

**State today:** most of the original works: screenshots (full screen, active window,
region with annotation tools, scrolling capture), the editor, the after-capture
pipeline with the capture card, uploads, History, recording to MP4, WebM, GIF or animated WebP with
sound, trimming, instant replay, global hotkeys (also from the extra buttons of a mouse, and
from a game controller on Linux and Windows),
the tray, notifications, sounds, themes and settings files. Of the 1799 rows listed in
`feature-coverage.md`, 96% are done and 1 row partly done (the rest do not apply); see
[Gaps and plans](#gaps-and-plans). It is checked by tests, in an isolated KWin and in a
Windows 11 VM, and used every day by its author and about ten friends, who report bugs as
they find them. There is no finished release yet: versions with `-beta` are pre-releases, and between
them there are test builds.

## Build and run

```sh
cargo build --workspace
cargo run                       # the window
cargo test --workspace
```

Needs Rust 1.100.0, pinned in `rust-toolchain.toml` (rustup fetches it): the GPUI fork
pins the same version and older ones fail on `str::trim_prefix`. GPUI comes from our fork,
[unisic/gpui](https://github.com/unisic/gpui) (branch `unisic`: GPUI's `main` of 2026-12-29,
past release 0.3.0, which brings dragging a file out on Windows and X11 pop-ups placed
where asked, plus `Window::with_paint_scale`, which the pressed-button scale needs,
titles and filters for file dialogs, drops of links and of bare image
bytes, dragging a file out on X11, the dragged picture under the pointer outside the
window (Wayland, Windows, macOS), Liquid Glass behind a blurred window on macOS 26
and later, keep-above and hidden windows, anchored pop-ups on X11
and Windows, the physical key of a key press, images drawn small halved on the CPU first
so they stay sharp, an eased mouse wheel taken by the innermost view that can scroll
(even at its end, so the page around a log stays put), render pipelines shared by the
windows on Linux, the GPU let go 10 minutes after the last window closes, a hidden Wayland window that gives
up its surface, since drawing to it could wait forever, no key repeat carried from a
closed window into the next one, no refresh timer on X11 for a window with nothing to
draw, windows that rest while on another virtual desktop (Windows) or still (macOS 13), a
pinch step that follows the fingers on Linux, a restored Windows window drawn at its new
size, and the thread that frees textures stopped before the
program exits, since the graphics driver could crash under it), pinned by
commit in `Cargo.toml`; cargo fetches it. Beyond what GPUI itself links (Wayland/X11, Vulkan,
fontconfig; on X11 that includes `libxkbcommon-x11`, whose `-devel` package the link needs)
the Linux build needs PipeWire's headers and libclang (`pipewire-devel`,
`clang`; the `pipewire` crate generates its bindings), for recording. No Qt, and
Tesseract is not linked: `libtesseract` (4 or 5) and its language packs are loaded at run time
when OCR uses it. Recording runs the `ffmpeg` program from `PATH` (6.0 or newer, with
libx264 or another H.264 encoder for MP4 and libvpx-vp9 for WebM); it is not linked,
and without it only recording is unavailable. The Windows zip and installer and the macOS
app bring their own copy, pinned by SHA-256 in `packaging/windows/ffmpeg.sh` and
`packaging/macos/build-app.sh`, and `main.rs` puts its folder at the head of `PATH`; the
Linux AppImage does not yet, so there it comes from the system. More programs are used when present: `zip` for the
History page's ZIP export, `wl-copy` as the clipboard fallback, and `pw-play`, `paplay` or
`aplay` (the first found) for the sound cues; `ffmpeg` also writes a still as GIF. The
background removal download uses `curl`, `sha256sum` and `tar`.

On macOS (11 or newer, Apple silicon or Intel) the build needs Xcode's command line tools
and its Metal compiler (`xcodebuild -downloadComponent MetalToolchain` on Xcode 26), nothing
else. At run time: `brew install ffmpeg` for recording with a bare build (Homebrew's folders
are added to `PATH`); `Unisic.app` has its own. Text recognition uses the system's Vision framework. The
first capture asks for Screen Recording and the first microphone recording for Microphone,
in System Settings > Privacy & Security; the app has to be started again after the first.
A build started from a terminal (`target/release/unisic`) asks for the permissions in
the terminal app's name.

The Discord presence belongs to Unisic's Discord application, 1583202185443934240, and
shows the logo from `https://unisic.app/apple-icon.png?v=<version>` (Discord keeps the first
copy of a URL, so a new icon needs a new one). `UNISIC_DISCORD_CLIENT_ID=<id>`
at build time names another application; set to "" it leaves the presence and its
Settings switch out.

```sh
unisic --fullscreen --output shot.png
unisic --window     --output shot.png
unisic --region     --output shot.png
unisic --measure    --output shot.png   # the region overlay with the ruler on
unisic --scroll     --output shot.png   # KWin on Wayland, or X11
unisic --monitor    --output shot.png   # the screen under the pointer
unisic --screen DP-1 --output shot      --format webp
unisic --region --delay 3 --output - | wl-copy   # the image on stdout
unisic --region                                 # the running instance captures
```

`unisic --help` lists every option, as the original's does; `--option=value` works
for `--screen`, `--delay`, `--output` and `--format`. Exit codes of a one-shot capture:
0 saved, 1 failed or cancelled (the reason on stderr), 2 bad arguments. Without
`--output` a capture flag hands the capture to the running instance, or starts one with
the window open, as the original does.

`packaging/linux/install-files.sh <binary> <root>` installs the program with its menu entry,
icon, OCR models, man page and bash and zsh completions; every Linux package goes through it.
Every name in it is the C++ version's, so its shortcuts and pinned launchers keep working.

```sh
unisic --record --fullscreen --output clip.mp4            # until Ctrl+C
unisic --record --region --output clip.webm --duration 10
unisic --gif --area 100,100,640,360 --output clip.gif --fps 15 --quality 2
unisic --record --window --output clip.mp4 --cursor --source kwin-cast
unisic --record --fullscreen --output clip.mp4 --highlight --keys --countdown 3
```

`--highlight` draws a halo around the pointer and a ripple at each click, `--keys`
shows the pressed keys in a badge (both read `/dev/input`; without access to it the
halo is drawn and clicks and keys are not), `--countdown <s>` waits that long first.

`--record` takes the format from the path (`.mp4`, `.webm`), and so does `--gif` (`.gif`, or
`.webp` for an animated WebP). A recording ends after
`--duration` seconds, at the duration limit (30 s for a GIF unless `--duration` says
otherwise) or on Ctrl+C / SIGTERM; the file is finished in each case. On Windows Ctrl+C
does not end it properly yet, so give `--duration` there. `--source` picks
the frame source: `kwin-cast` (KWin's own screencast over PipeWire, no dialog),
`kwin-shot` (repeated KWin stills), `portal` (ScreenCast portal, shows the share
dialog) or `auto`, which tries them in that order.

A release build uses the original Unisic's files and folders, on Linux, Windows and
macOS alike: the settings in Qt's `unisic.conf` (`~/.config/unisic`, `%LOCALAPPDATA%\unisic`
on Windows), the upload servers, themes, sounds and tray icons beside it, the history
(`history.json` + `thumbs/`), `unisic.stats` and models in Qt's data folder
(`~/.local/share/Unisic/unisic`), its logs in `logs` and staged updates in `updates` there; captures in `~/Pictures/Unisic`. Settings are written
key by key into the file as it is on disk, so keys only the original knows stay as they
were; the history is written with the original's keys (`fav`, local `ts`). A release build
takes the original's place (`crates/unisic-shell/src/replace.rs`): at start it asks a running
one to quit through its own socket, unless it records, uploads or keeps an instant replay
(then a message asks the user to close it), takes over its keys in KGlobalAccel, its autostart entry and its menu entry (the names
are the same) and turns off its update timer. Builds up to 0.9.0-beta were called
`unisic-gpui`: one that runs is asked to quit the same way, and its keys, autostart entry,
settings and history are taken over once. Our own menu entry always starts the lasting program: the
AppImage, not the mount it runs from, which KWin gets named in a hidden
`app.unisic.Unisic.KWin.desktop` for the screenshot permission. The original's package stays installed, starting it by hand
brings its entries back, and one inside a Flatpak is neither seen nor closed. A debug build
keeps folders of its own (`unisic-dev`, `app.unisic.UnisicDev`) and copies nothing from the
original's, so its first start is a new user's. To see one again:
`UNISIC_DATA=$(mktemp -d) UNISIC_DIALOG=first-run target/debug/unisic`.

## Packages and releases

`.github/workflows/release.yml` builds every package. A push to `rust` (other than docs) or a
manual run keeps them as artifacts of the run, as test builds stamped with the commit's time. On `main` a `version` in `Cargo.toml` with no
`v<version>` tag yet is released to GitHub, and so it is from another branch by a manual run with
`release` on (`gh workflow run release.yml -R unisic/unisic --ref rust -f release=true`), which
takes only a version with a suffix. It comes out as a pre-release when it has a suffix such as
`-beta`; `CHANGELOG.md` must have its notes: rename `## Not in any release yet` to the version,
there and in `docs/changelog.md`, the full text that the website copies to unisic.app/changelog/
(`gh workflow run follow-changelog.yml -R unisic/unisic-website` brings it there at once; the
format is in that repository's README). A stable version also goes to the
Microsoft Store, the AUR, COPR and the openSUSE Build Service; a pre-release does not, and its Packit check fails on purpose.

| Package | Built by |
| --- | --- |
| AppImage, and the same files as `unisic-<version>-x86_64.tar.gz`, x86_64, glibc 2.39 or newer | `packaging/linux/build-appimage.sh`, on Ubuntu 24.04 |
| Flatpak bundle, x86_64, with ffmpeg from the runtime's `codecs-extra` and PaddleOCR as the only text recognition | `packaging/flatpak/build.sh`, from that archive |
| AUR `unisic` (from source) and `unisic-bin` (from the AppImage) | `packaging/aur`, pushed by `.github/workflows/aur.yml` |
| RPM for Fedora 43 and newer, in COPR `deandark/Unisic` | `unisic.spec`, built by Packit (`.packit.yaml`) |
| deb for Debian and Ubuntu, RPM for openSUSE and an Arch package, in the repositories of `home:unisic` | `packaging/obs`, built by the openSUSE Build Service |
| Windows zip and installer, x64 | `packaging/windows/bundle.sh`, then `packaging/windows/unisic.nsi` |
| Microsoft Store MSIX, x64, unsigned (the Store signs it) | `packaging/windows/pack-msix.ps1` |
| `Unisic.app` as zip and dmg, Apple silicon, signed ad hoc | `packaging/macos/build-app.sh` |

The Flatpak repository at `https://unisic.github.io/unisic` is made by `packaging/flatpak/repo.sh`
in `.github/workflows/flatpak-repo.yml` after every release, pre-releases included: branch `stable`
holds the newest stable release with a `.flatpak` file, branch `beta` the newest of any kind. It
needs GitHub Pages with the source "GitHub Actions", and in the environment `github-pages` the
secret `FLATPAK_GPG_KEY` and leave to deploy from `main` and `rust`. Everyone who added the
repository trusts `packaging/flatpak/unisic.gpg`: with the secret key lost or replaced they have to
add it again by hand. To move the repository, publish it at the new address and run
`flatpak build-update-repo --redirect-url=<new address>` on the old one.

The Store submission needs the repository secrets `MSSTORE_TENANT_ID`, `MSSTORE_CLIENT_ID`,
`MSSTORE_CLIENT_SECRET` (a Microsoft Entra app with the Manager role in Partner Center) and
`MSSTORE_SELLER_ID`, and the variables `MSSTORE_PRODUCT_ID`, `MSSTORE_IDENTITY_NAME`,
`MSSTORE_PUBLISHER` and `MSSTORE_PUBLISHER_DISPLAY_NAME`. Without them the job names the missing
ones and passes; the `store-msix` artifact can be uploaded in Partner Center by hand.

## Layout

```
src/                    the shell: window chrome, navigation rail, header, CLI
crates/unisic-kit       theme tokens and the shared controls (the QML kit's counterpart)
crates/unisic-capture   screenshots and the scrolling-capture stitcher, no gpui dependency
crates/unisic-annotate  annotation model, undo/redo and rasterizer (tiny-skia), no gpui
                        dependency; the same rasterizer draws the preview and the file
crates/unisic-settings  every setting, its file, import/export and the theme palettes, no
                        gpui dependency
crates/unisic-history   history list + thumbnails, no gpui dependency
crates/unisic-log       the activity log: last lines of the run, redacted, and their file; no gpui
crates/unisic-shell     single instance, global hotkeys, tray icon, autostart, System check;
                        one `dispatch` that tiles, tray, hotkeys and a second launch share
crates/unisic-tools     the tool catalogue and the options bar the overlay and the editor share
crates/unisic-ocr       text recognition (ort, loading ONNX Runtime at run time), what to
                        redact (fancy-regex), QR codes (rxing), background removal and its
                        download; no gpui dependency
crates/page-*           one crate per page: capture, record, clips, edit, history,
                        servers, settings
```

`MIGRATION.md` is the guide for moving page code onto the kit.

## What differs from the C++ version

| Area | C++ / Qt Quick | This port |
|---|---|---|
| Language, UI | C++20, Qt 6, QML | Rust, GPUI from our own fork (GPU-rendered, no QML, no scripting layer) |
| Build | CMake, about 20 system `-devel` packages | `cargo build`, with the few `-devel` packages GPUI links plus PipeWire and libclang |
| Capture helpers | `grim` shelled out on wlroots/niri | wlr-screencopy spoken natively, no helper program; a niri window through niri's own socket (`niri.rs`, niri 25.11 or newer, else the portal). niri itself puts that picture on the clipboard and shows its "Screenshot captured" message, whatever Unisic's settings say |
| Capture backends | KWin ScreenShot2, portal, GNOME Shell, grim | the same four, same order per desktop, rewritten; a silent portal shot that gets no answer is given up after 30 s, without a second try through the dialog |
| Windows | supported | run in a Windows 11 VM: GDI and DXGI capture of the screen and of a region (also one across two monitors), the overlay, MP4 and GIF recording of the screen and a region, one window recorded as its own picture through Windows.Graphics.Capture, instant replay with clips of several lengths, the hardware encoders found missing and software used, the card and its corner, the editor, OCR, a clip put on the clipboard as a file, the messages from the tray icon, RegisterHotKey, autostart, the single instance and `--hotkey` through its pipe, Settings, the installer, its upgrade and uninstall, and signed updates of the unzipped and the installed copy. Run on a Windows 11 PC with two monitors: an area dragged across both, saved as a picture and recorded as MP4 and GIF; a clip saved and the replay turned off and on from a virtual Xbox and a virtual DualShock 4 controller. Also run in the VM: scrolling capture, the system's sound and a track per application in recordings (with a virtual sound card), clicks and keys shown in recordings, crash reports, Print to a PDF, a Steam game detected, the tray's menu, W for the active window. Written and type-checked, not run: sound cues, the microphone, the silent microphone warning, Listen to yourself, a theme file reloaded on save, ffmpeg ending with a crashed Unisic, a paper printer, Remove background with a downloaded ONNX Runtime, games from Epic, GOG and Ubisoft Connect and cloud clients, do not disturb through Focus Assist (an undocumented COM interface), the Capture monitor list in the tray's menu. A bare Print Screen opens the Snipping Tool on Windows 11 unless that is turned off in Windows; Ctrl+Print is registered beside it and works |
| macOS | supported | built and run on an arm64 Mac (macOS 27, in a VM), the recording paths checked there: stills through `screencapture` (screen, region, window; displays and windows listed by Core Graphics), recording and instant replay through ScreenCaptureKit (macOS 13 or later; a screen, or a window by itself whatever covers it, picked on the frozen screen, where the window under the pointer lights up and a click selects it, while W or a drawn rectangle records that area of the screen instead; Unisic's own windows and overlays stay out of the picture, and a still screen sends frames only as keepalives) with the microphone and the system sound, which ScreenCaptureKit also gives (no per-application tracks), global hotkeys through Carbon's RegisterEventHotKey (no Accessibility permission needed; Print is F13, Pause F15), the Dock beside the tray (the app icon set at start, since a binary outside an app bundle has none; its menu holds the capture and recording actions, a click on the icon opens the window) and an icon in the menu bar with the same menu plus Open Unisic and Quit, each row with the tray menu's icon (the trayIconPath picture, the app's monochrome ones as a template; a red dot while recording, a green one and a menu row for an update; Minimal Dock icon in Settings, Appearance puts the aperture alone in the Dock while the app runs), autostart as a LaunchAgent, notifications through `osascript` (shown as Script Editor's, no buttons), sound cues through `afplay` (WAV, and OGG as checked on macOS 27), Copy file as a Finder file, the scrolling capture, OCR through the system's Vision framework, Command in place of Ctrl in the window, the editor and the region overlay. No game controller, no keystroke badge or click ripples; updates swap the app bundle (see Self-update) |
| X11 session | supported | the window, the region overlay, the capture card and recording run on Cinnamon under Xvfb, and as an X11 client on two monitors under a nested KWin (an overlay on each, an area across both, the card on the chosen one, beside the panel); never on real hardware. Capture goes through Cinnamon's own service or the portal, never wlr-screencopy. Recording grabs the screen from the X server (MIT-SHM, the pointer from XFixes) as the original does, checked on Xvfb from the command line; a single window still needs the portal. Global hotkeys grab keys with XGrabKey and the screen under the pointer comes from XRandR and XQueryPointer, both tested on a throwaway `kwin_wayland --virtual --xwayland`. Scrolling capture reads the X server's screen and cuts its overlay with XShape, run end to end on a rootful Xwayland |
| Region overlay | layer-shell, annotate before the shot | layer-shell, annotate before the shot: pen, highlighter, line, arrow, rectangle, ellipse, numbered steps, blur, pixelate, spotlight, magnifier, text, callout, ruler, color picker, smart eraser, select/move/resize, undo/redo, a Delete shape chip, pixel loupe (wheel zoom, C copies the color), a right-click that cancels or, on a mark, deletes it, an area dragged across several screens and saved as one picture, or recorded as one video or GIF on Windows, KDE and X11 (new here; without handles or tools on it; the recording was run on Windows and on two screens of a nested KWin, not on X11; the portal and macOS share one screen a stream, so a recording there takes one, as a scrolling capture does everywhere), marks drawn before the area when capture on release is on (new here), Ctrl held while an area is drawn moves it and let go sizes it again (new here), Shift held makes the area, or one pulled by a corner, a square on the screen it began on (new here), W for the active window (KWin); the toolbar takes its place and hidden tools from the settings, with 24 px icons and the mode named in a badge at the top. Measure (`--measure`, the tile, tray and hotkey) opens it with the ruler on the whole screen; Read text (the tile, tray and hotkey) copies the text or barcode found in the region. The tool options start from the editor's and go back to them; the Edit tool takes several marks (a rubber band, Shift+click), resizes them by one box, snaps and copies as in the editor, bends a line or an arrow by the handle in its middle right after drawing it, and turns boxes with the grip; Escape calls a drag off before it cancels the capture; while an area to record is picked, the badge at the top has switches for system audio and the microphone (new here); the color popup has its own hue, opacity and hex. As in the original, the overlay keeps no recent colors and has no window snapping |
| Numbered steps | a click places a number | a click places a number; a drag pulls it away on a pointer to the spot (new here) |
| Scrolling capture | PipeWire frames, any desktop with ScreenCast | repeated KWin area captures at 30 fps, or the X server's screen (MIT-SHM) on X11, the same stitcher ported with its tests; manual and vertical only. The ScreenCast portal path was run on niri 26.04 in a virtual machine (100 and more lines of a terminal in order, none lost or doubled), never on GNOME Shell or wlroots. On a Wayland desktop with no layer shell and no X server (GNOME in a Flatpak without `--socket=x11`) the tile and the hotkey say it needs XWayland instead of opening a black overlay |
| After capture | editor, clipboard, save, upload, notification card, each independent | clipboard (kept after exit, no focus needed), save with the filename template (`%window%` and `%process%` name the window in front when the capture starts, read from KWin, X11 or Windows; on other desktops they drop out with one separator) in PNG, PNG with 256 colors (`png8`, needs `ffmpeg` at run time, else a full PNG), JPEG, WebP (lossy at the quality setting through `ffmpeg`'s libwebp, lossless at 100 or without it) or GIF (needs `ffmpeg` at run time, else PNG), the capture card in five styles, on the screen under the pointer or the primary one (Notification screen), a click opening the editor (or what Settings picks) and drag-out (as from History, the recent captures on every page, search results and the floating preview where it is an ordinary window), or the desktop's own notification (Open, Copy, Upload, Delete, thumbnail) when the card is off or there is no layer shell; the master notification switch and Hide during fullscreen (the server's Inhibited flag); delay in milliseconds, pointer in the shot, repeat last region, one-monitor scope, the editor, the upload with the card's progress and link, a save dialog when asked (askWhereToSave), open after save, trash after upload, per-hotkey task presets with their server, capture on release, the last region kept between captures, KDE's do-not-disturb while capturing (on Windows Focus Assist, written and type-checked), Copy last capture (hotkey, tray), and the external action (the program set up in Settings, run on each capture with `$input` and `$output`, four at a time, stopped after two minutes); the original's sound cues (capture, recording start and finish, trash) through `pw-play`, `paplay` or `aplay` (on Windows PlaySound, never run), the first three picked each on its own row (a bundled cue, a custom sound or Off) with a preview. Every capture gets a History entry, saved or not; the card's QR opens in the floating preview and its OCR copies the text; the card's picture is rounded at all four corners, its countdown runs along the bottom edge and around its corners, and the card waits as long as the pointer is on it (every time, not only the first), leaving after the pointer has passed over it, never while its menu is open or its upload runs. With Hide Unisic while capturing off every Unisic window stays up and is in the picture. The Window tile and shortcut then take the window that is active, Unisic's own too, on every platform; a recording of a window still leaves ours out on Windows and macOS. The main window comes back from the tray where it was (on KWin through a small KWin script, elsewhere through the window system); a GNOME or wlroots Wayland session lets no app place its window, so there only the size comes back |
| History | list, thumbnails, favorites, rename, search, delete, upload links, recordings | the same page: search, kind and Starred/Uploaded filters, selection (click, Shift, Ctrl, keyboard), stars, copy, copy as path/Markdown/HTML, open (a click or Return opens the editor, a recording the trim window; Settings can pick the system's app or the floating preview instead, for the card and the recent captures too), floating preview through Pin as floating preview (a layer-shell surface on the screen under the pointer that stays above fullscreen windows while pinned; without layer shell a window that only KWin keeps above), convert, ZIP export (the `zip` program), drag-out, trash with confirmations, follows captures made by another process, takes in recordings copied by hand into the recording and clip folders (looked for at start and on opening Clips or History; a Medal folder keeps its games and dates), up to 2000 entries (the original keeps 500 and cuts the shared list to that). QR opens in the floating preview, OCR copies the text, Print goes through the print portal; recordings join it as they finish |
| Settings | persisted, export/import | fewer rows than the original, regrouped and renamed so that a name says what the row does without its help: recordings take the screenshot watermark (Capture > Watermark), whose rows show only while a watermark is on, as the notification rows do with notifications and the Discord rows where Discord can be reached; the sound rows of recordings and clips share their volumes, microphone and chosen apps (in Recording); lengths start with a word (Off, No limit, Never) instead of 0; the encoders are named by the maker of the graphics card, the editor's tools are one grid of chips, the clip indicator and dot are one combo each (Off among the choices), the link shortener is one combo (Off, is.gd, TinyURL), the two "Always start with the default" switches are one, and the program run after capture, the file name template, date subfolders, the Unisic note (`imageNote`, the only metadata a saved picture carries, and the comment of an MP4, WebM or GIF recording, clip or cut, set in `ffmpeg::Child::spawn`; in place of the original's metadata stripping, as nothing else is ever written) and the task presets, the clips of other lengths, the statistics and the troubleshooting rows sit in a collapsed "Advanced" section at the bottom of their pane that opens in place, like an HTML `<details>` (a search hit in it opens it). Persisted in one JSON file, hotkey bindings and the shell's options included (an older `hotkeys.json` or `shell.json` is taken over once and renamed `.migrated`); the hotkeys start on the original's default chords, a cleared one is stored as `""` and stays unbound; export/import with the upload servers (also `--export-settings`, `--import-settings`; an import made beside a running Unisic is kept when that instance quits and is in force after a restart); the watermark rows show a live preview of the stamp (text or logo, five patterns), and the same drawing is stamped on every capture before it is saved, copied, uploaded or edited; the capture overlay, capture card, clip indicator and watermark previews are drawn from the settings (the card's buttons are hidden by a click and reordered by a drag); the file name template offers its variables as chips while it has the keyboard; the question mark opens each row's explanation; a color popup behind "More colors"; rows the original hides are hidden; a click on the version opens the release notes (this version's section of `CHANGELOG.md`, in English or Polish); the activity log keeps the last 500 lines of the run with secrets and the home folder taken out, writes them to `<data>/logs/unisic.log` (the two runs before stay as `.1` and `.2`) and has a viewer with a filter; a fatal signal or a panic that ends the app leaves a crash report in `<data>/logs/last-crash.log` (Linux), the next start says once that the app did not shut down properly, and the diagnostics name how the previous run ended. The Statistics group counts your screenshots per day in `unisic.stats`, shows the file and opens the page that charts it. A dev build has the Developer pane: what the compositor offers, a smoke test (also F8, global through KGlobalAccel and XGrabKey, and `--hotkey smoke-test`) that walks 146 steps in the original's order, one at a time, saves the clipboard and puts it back, uploads only to a listener on 127.0.0.1, and ends in the original's PASS/FAIL/SKIP tally; and the original's 151 single actions, plus Emulate a game, which makes Counter-Strike 2 count as detected until a second press, so the clip names, the automatic start and Discord can be checked with no game installed. In the notification pane the card's buttons slide to their new places when one is moved or hidden (none with reduced motion). General has one row the original does not: Mode for weaker computers |
| Recording, GIF | PipeWire frames into an ffmpeg child; audio, cursor effects, keystroke badge, trim | the same pipeline (raw frames with our timestamps into an ffmpeg child, lossless intermediate, two-pass GIF palette, or one `libwebp_anim` pass when the GIF format is WebP, which the trim window and the preview read through a lossless temporary video decoded with the `image` crate on opening, `trim::decoded`, since `ffmpeg` cannot seek in one and before version 9 cannot read one; transparency is lost there): screen, region with the frame and its pause/stop badge, window (on KWin, where a recording leaves Unisic's own windows out); a whole screen, or a region with no room above or below it, has the REC badge at the top center, on KWin, Windows and macOS only, where the frames leave it out: with the portal, X11 and wlroots it would be recorded, so there only the red dot on the tray icon tells; frames taken as mapped memory, or as a linear DMA-BUF read through its own mapping where the compositor shares nothing else (niri up to 26.04, which hands out GPU buffers: where the mapping would read zeros they are read back through EGL, `gpu_read.rs`, one GPU copy a frame and only when `NIRI_SOCKET` is set; run on niri 26.04 in a virtual machine, the reader alone also on NVIDIA); the share dialog's answer kept for next time (portal restore token, none for a full screen on several monitors) and a region's stream checked to be its monitor; pause, duration limit, cursor; sound (system from every sound card output at once, so speakers and headphones both land in the file; microphone; chosen applications; as separate tracks, on by default, where every application that plays gets its own named track beside the mix, on Linux also one that starts mid-recording, on Windows each one with an audio session when the recording starts); pointer halo, click ripples, keystroke badge and countdown, all read from the settings file like every recording option (the command line starts from the defaults and takes flags); recordings in the history, then what the original does after a recording (the "Saved" toast, the file on the clipboard, the external action, the capture card with the VIDEO or GIF badge, Copy file and Trim, or the desktop's notification, upload after capture, clip upload), and do not disturb while recording; recording and instant replay from hotkeys, the tray, `--gif` and `--record`; the header's recording, Saving and Instant replay pills; the trim window (a timeline of clips to split, trim, move, duplicate and delete, each at its own speed, aspect crop, size, track volumes, a lane per track with its waveform where a part picked by a drag is cut out or made louder or quieter, lossless cut, five compression levels that lower the picture quality, the sound's bitrate and a GIF's colors, undo); the `videoEncoder` setting (NVENC, VAAPI, AV1 NVENC for WebM, AMF and Quick Sync, each probed by a real encode and falling back to software; AMF and Quick Sync never run, for want of the hardware); instant replay (a ring of 2 s segments on disk, a clip saved from it without re-encoding the picture) with the Clips page's start, stop, save and clip list; the watermark (the Settings preview's own drawing, blended into every frame), the whole session kept as one file, the on-screen pill and the corner dot (layer-shell surfaces); game detection on Linux (Steam, Proton outside Steam, cloud clients and their app windows, GameMode) that names clips and sessions, fills Recently played, starts the ring while a game runs and picks the game's window as its source; game pictures from Steam, Heroic and Lutris on disk, SteamGridDB (only with the user's own key), Wikipedia (only when switched on) and the game's icon, each asked for once and kept. On Windows Steam games (as in the original), Epic, GOG and Ubisoft Connect games and cloud clients are detected, and a window is recorded as its own picture through Windows.Graphics.Capture (the window's area on the desktop before Windows 10 1903 or with the cursor highlight on; the window's own picture run in a Windows 11 VM, as was Steam's game detection, with a stand-in game; the other launchers not run) |
| Clips (instant replay) | yes | start, stop and save from the Clips page, the tray told what runs; the ring with the clips' own system sound, microphone and key badge switches, apart from the recordings' ones, and the volumes and the Separate audio tracks switch shared with the Record page; Playing now, Recently played cards that narrow the Recordings (whole sessions) and Clips strips to a game, the unavailable state without a ScreenCast portal; a recording opened from History, a drop or Open lands in the trim window. A game controller saves a clip (Home+RB, on Windows Select+RB) or turns the ring on and off (Home+LB, on Windows Select+LB): on Linux its buttons are read from evdev and a controller plugged in later is found through inotify; on Windows XInput is polled 30 times a second while a pad is connected (the guide button through XInputGetStateEx, the triggers as buttons), a DualSense or DualShock 4 is read from its HID reports at the same pace, and a new controller is looked for every 2 s; the chords are recorded in Settings > Hotkeys, under the hotkey for the same action, and an account without access to input devices gets the fix on the row. |
| Editor | yes | the editor window: four layouts, every tool with its options, style presets, crop, turn, resize, insert, shape list, zoom and pan, save in PNG/JPEG/WebP/GIF with a compression level for the window (it starts at `imageCompression` for a capture, at none for a file from outside the screenshots folder; JPEG and WebP quality 75, 50, 30 or 10, a PNG becomes one of 256, 128, 64 or 32 colors through `ffmpeg`), copy, upload to the default server, print through the print portal's dialog (on Windows the system's). Text recognition: Copy text, the text selection mode (copy, highlight, redact), Auto-redact with its review list (new here: a label behind an underscore counts, so `DB_PASSWORD=` is found, and so does `SECRET_KEY=`), the highlighter's Text mode. Remove background (see below). Stickers: Twemoji library with search and skin tones, quick row. Tool options, recent colors, quick stickers, style presets and skin tone are kept in the settings file. GIF goes through `ffmpeg` as in the original (grayed out without it, Save as then writes a PNG). Typing takes input methods (preedit and commits); the words being typed select with the mouse, Shift and Ctrl+A, and copy, cut and paste the selection. Marks being moved or resized follow the pointer frame for frame and shapes draw smoothly; the pointer shows what a press will do (resize arrows along the handle's axis, a pointing hand on the arrow's turn grip, an open and a closed hand to move), and a small mark moves from its body and resizes only from its handles. Arrows also take an open head at both ends, and an arrow or a line bends by the handle in its middle, right after drawing it too (new here; a very short one has only its ends). A click on the file's name in the title renames the file and its History entry in place (the original has no rename). Marks behave as in a vector editor (new here): the window opens with the Edit tool; several marks, and one arrow, stroke or text, get a box with eight handles; a drag snaps to the edges and centers of the other marks and of the picture and shows guide lines (Ctrl held turns it off); Alt+drag leaves a copy (some Linux window managers keep Alt+drag for moving windows, Ctrl+D does the same); the mark under the pointer and what a rubber band touches are outlined; Escape calls a drag off, then goes back to the Edit tool, then closes; Ctrl+C, Ctrl+X and Ctrl+V copy marks within one window while Ctrl+C still puts the picture on the clipboard; a double click beside the marks switches between fit and 100%. A drag on the picture without a tool selects instead of panning (Space, the middle button and the touchpad pan). Not there: groups, locking, aligning and distributing, equal-spacing guides; and a turn or a resize of the picture burns the marks in, as in the original. A right click on a mark opens its menu (duplicate, order, delete) with every tool but Crop, and one beside the marks copies the picture. Style presets can be deleted. Spotlight sets its shape apart from its effect and takes the outside's darkening and blur. The eyedropper reads the color out in hex. Cut out closes its gap with a short animation (none with reduced motion). The white highlighter shows on white and black text, the text selection's lines and OCR boxes are easier to see, and a box takes letters that stick out in full. The image menu has Original orientation. The sticker pointer follows the pointer theme; Duplicate, Layers and Delete have tooltips; the toolbar keeps one width whatever the tool. Text marks draw color emoji where a color emoji font is installed, here and in the overlay. On X11 it opens sized for and centered on the monitor under the pointer; a window manager with a placement policy of its own may still move it |
| OCR | Tesseract or PaddleOCR | both, PaddleOCR the default: PP-OCRv6 tiny on ONNX Runtime 1.20 or newer, loaded at run time (`ORT_DYLIB_PATH`, the 1.31.1 that background removal downloads, then the system's `libonnxruntime.so.1`). Without the runtime Tesseract reads instead, as in the original: the system `libtesseract` through its C API, with the language setting or automatic script detection (the `osd` pack). Without either the editor says so and everything else works. The two models (6 MB, Apache-2.0) are in `crates/unisic-ocr/models` and are looked for beside the binary. In the Flatpak PaddleOCR is the only engine: it carries ONNX Runtime and the models, and no Tesseract. On Windows too (no Windows OCR, no Tesseract): the zip carries `onnxruntime.dll` 1.31.1 beside the exe, with the four Visual C++ runtime DLLs it links (`msvcp140`, `msvcp140_1`, `vcruntime140`, `vcruntime140_1`, app-local from `vc_redist.x64.exe`), since a clean Windows has none and the models in `share/unisic/models` |
| Background removal | yes | the same: "Remove background" in the editor cuts the subject out with the BiRefNet lite model on ONNX Runtime 1.25 or newer, on this computer, one run at a time, with the original's free-memory check; Settings > Editor downloads the model (173 MB) and, on x86_64 outside the Flatpak when no runtime new enough is installed, ONNX Runtime 1.31.1 (11 MB), both checked by size and SHA-256, and deletes them. On Windows x64 too (never run), where the original has none. A runtime downloaded after another one loaded is used from the next start |
| Uploads, link shortener | yes, over Qt Network plus `curl` for FTP/SFTP/S3 | Servers page (add, edit, delete, default, .sxcu import, test upload), `--upload <file>`, "Upload a file…", "Upload clipboard" (file, image or text), the watched folder and a QR code of the copied text, every transfer through the `curl` program; a file over the stated limit of catbox.moe, Litterbox or tmpfiles.org goes straight to the next server; uploads after a capture, from History, the capture card and the editor, with the header's Uploading pill; a still goes up in the "Upload format" (a GIF or an animated file as it is); a right-click on the card's Upload sends to one server with no fallback chain, and a picture with no file (a copied image, an unsaved editor picture) gets a History tile with its link; the QR code opens in the floating preview; the edit sheet draws the template variables as pills and offers them as chips under the focused field; no Imgur Client-ID is shipped |
| Single instance | local socket, CLI flags forwarded | the same, on its own socket `app.unisic.Unisic.<uid>.sock` (`UnisicDev` for a debug build, so it runs beside a release one), `--screen` and `--delay` included; `--output` is not handed over, the launch takes the shot itself after asking the instance whether a capture is in flight there; on Windows a named pipe |
| Global hotkeys | KGlobalAccel, portal, XGrabKey, RegisterHotKey, desktop shortcut stores (COSMIC, GNOME, Cinnamon, Xfce, labwc), commands to paste on niri | KGlobalAccel (component `unisic`) and the portal (written, never run; a slow portal is waited for, one that does not answer does not hold the bind, a failed bind is retried, a portal restart binds again). Ctrl+Escape is the fixed emergency stop, as in the original, with no row; an empty `emergencyStop=` under `[hotkeys]` in `unisic.conf` binds none. Without either, the desktop shortcut stores: COSMIC and labwc files, a `unisic.kdl` of ours beside niri's `config.kdl` and one `include` line in it (the config is kept only if `niri validate` takes it; removing gives the file back byte for byte), gsettings for GNOME and Cinnamon, xfconf for Xfce, pasted commands elsewhere (the gsettings and xfconf calls are pinned by tests, never run on a real desktop). Entries carry `unisic`. KGlobalAccel keeps the keys of an uninstalled C++ app and refuses them to everyone else, so while that app does not run its hold on a chord asked for here is dropped (it registers its keys again at its next start), and a row with no chord takes the one left behind; the C++ app's other entries stay untouched. While a row records a chord KGlobalAccel's hold on ours pauses (the portal cannot do this: a chord already bound there does not reach the recorder). A chord the desktop refuses stays in the settings file and is asked for again at the next start; the C++ app, matching on `unisic`, removes ours when it installs its own. On an X11 session without KGlobalAccel, XGrabKey on the root window with the lock-key variants, as the original (tested on a throwaway KWin with Xwayland). On Windows RegisterHotKey (Ctrl+Shift+Print run in a Windows 11 VM). The default chords are the original's, so on a desktop that also runs the C++ app one of the two holds each key and the other names it on the row. Bindings live in the settings file |
| Tray, autostart | Qt tray, autostart file or Background portal | StatusNotifierItem and dbusmenu over D-Bus (a debug build's icon, in the tray and on its windows, in gray so it is told apart from a release beside it), the same menu and the same rules for what shows (recording, replay, last region, a submenu of screens once something reports them); menu icons in the desktop's text color; the icon recolored when the desktop flips light and dark; a red dot on it while recording (gone once the file encodes) or while the replay ring runs; an important message raised while the window is closed goes out as a desktop notification, a click on it opens the window. Ctrl+W hides the window to the tray, Ctrl+Q and the close button refuse while a recording runs and Ctrl+Q while an editor is open, as in the original, and Ctrl+/ lists the window keys. Autostart file `app.unisic.Unisic.desktop`, written again at start when its Exec names another binary; inside a Flatpak the Background portal writes it instead. On Windows Shell_NotifyIcon and the Run key (the icon, its menu and the key run in a Windows 11 VM); a Microsoft Store copy uses the package's startup task (never run). Stored in the settings file |
| Welcome, System check | yes | both, on first run and from Settings, with the same latches. Welcome: nine steps, with one of the port's own for clips (start instant replay automatically, clip length, the Save clip shortcut, clip microphone, Discord); the tray, autostart and shortcut controls act, the rest is written to the settings (theme, language, capture, popup and clip choices, the folders for screenshots, recordings and clips, picked in the system's folder dialog, and the Mode for weaker computers with whether this computer needs it), with the same live card preview as Settings. System check finds OCR packs by looking in the tessdata folders |
| Errors and crashes | crash notice as a toast, log viewer to copy from | a system notification when the log gets an error that cost you something (a capture not saved, a recording or the replay that stopped, a damaged history), at most one in 10 minutes and none during a recording; a click opens the activity log, where "Report to us" copies a report and opens the form to paste it into. Nothing is sent by itself. The crash notice is a system notification too, also on a start hidden in the tray. On macOS a click on it does nothing, so the text says where the log is |
| Translations | eight languages | the same eight, from the original's `.ts` files compiled into the binary; the system's language or the one picked in Settings, changed at once in every window and the tray menu, sticker names included. The texts only this port has are translated in the same files, in the context `Unisic`; the command line and the logs are English |
| Themes | nine palettes, system bridge, community themes | the same palettes and `themes/*.json`; the five bundled themes are put in the folder once as files you can edit or delete, an empty folder gets a commented example, a file that does not load is named in Appearance, and on Linux a saved file or a new Plasma color scheme shows at once; a file can set every color key the original reads, the editor's `swatches` included; the Theme list shows them with the built-in ones, and a button on such an entry moves its file to the trash; Create theme (the port's own) builds one from its eight required colors with a live preview on every window and writes it as a new `.json` file, never over an existing one; themes other people made are listed on unisic.app/themes only (Browse themes opens it); its Install is a `unisic://theme/<id>` link, which shows that one theme from the gallery of `unisic/unisic-themes` and asks before writing it to the themes folder, through the running instance (`unisic://copy/<host>/<name>` and `unisic://edit/<host>/<name>` from the page of a Funic file take the same way, `src/link.rs`); the link is registered by the Windows installer, by the macOS bundle's `Info.plist` and, in a release build on Linux, by the desktop file the app writes on every desktop (outside KDE through `update-desktop-database`); the system theme reads KDE's kdeglobals only. See-through windows (Settings, Appearance): Off, Frosted glass, Liquid Glass (a clear pane with a light rim) or Custom (opacity and blur); cards and controls let the window through at a lower strength so they stay readable, while menus, dialogs and toasts stay solid. It needs a compositor that blurs: Windows, macOS, or on Linux a Wayland one with `ext-background-effect-v1` (COSMIC, where Frosted follows COSMIC's own setting, GNOME, Plasma 6.7) or KWin's blur; elsewhere the row is grayed out. The original has no glass |
| Accessibility | roles, names, focus rings, full Tab chain | roles, names, states and values on the controls of every page, the dialogs and the toast: a field says its name, text, cursor and selection (a password only that it is one), a slider its value and takes the reader's own steps; Tab and Shift+Tab walk every enabled button, switch, tile, link and field with the original's 2 px accent ring, Enter and Space press, a dialog keeps Tab inside; F11 turns the main window full screen and back (listed in the shortcuts sheet); checked on Linux by reading the AT-SPI tree of the main pages, the Settings tabs but Developer, the dialogs, the image editor and the trim window, not of the capture overlay, the capture card and picture in picture, and not by listening to a screen reader; Narrator and VoiceOver not tried |
| Packaging | deb, rpm, Arch, AppImage, Flatpak, Nix, Windows installer | a per-user NSIS installer for Windows (`packaging/windows/unisic.nsi`, built with `makensis` on any OS, takes the place of the original's per-user install, and comes with ffmpeg when `packaging/windows/ffmpeg.sh` ran before it); an ad hoc signed `Unisic.app` for Apple silicon as zip and dmg; an AppImage; a Microsoft Store MSIX. They come from one GitHub workflow (Packages and releases above). The AUR, COPR (Fedora) and openSUSE Build Service (Debian, Ubuntu, openSUSE, Arch) packages are written and wait for the first stable release. A Flatpak bundle and a plain archive, both attached to the GitHub release; the Flatpak is also in a signed repository on GitHub Pages, is not on Flathub, and its sandbox hides the host's processes, so it has no game detection, game presence on Discord or GameMode. No Nix package yet |
| Self-update | yes | written: automatic checks, the stable, beta or test channel, Check now, the AppImage swap, a restart by itself when idle and one question when in use (a notification whose click restarts; on macOS it points to the menu bar icon), a green arrow in the main window's header and on a row of the tray menu, and a green dot on the tray icon, for as long as a version is out or waits for a restart; every other copy, the rpm or deb package under /usr too, downloads the new version into its own data folder, checks it against the release's SHA-256 and starts it from there at the next launch, with no password, terminal or repository (a newer package installed later wins again, and a version that fails to come up three times in a row gives way to the installed one); on macOS the checked zip unpacks beside `Unisic.app` and trades places with it in one `renamex_np(RENAME_SWAP)`. Run against a local feed, against a local copy of GitHub's release list with one release of the port added (AppImage) and, as an AppImage and on Windows, against the test channel; no update to a release of the port on GitHub itself was run. AUR, Flatpak and Microsoft Store copies (one whose binary runs from `WindowsApps`) leave it to their updater; a debug build never updates itself |
| Card, frame and pill without a layer shell (GNOME, X11) | an X11 helper process | the same: this binary with `--record-border-helper`, override-redirect windows through XWayland; run in a nested KWin, not on GNOME Shell. One helper takes 125 to 160 MB in a debug build |

## Where it is better

- **One toolchain, few system `-devel` packages.** Besides what GPUI links, only
  PipeWire's headers and libclang. The C++ build stops at configure until about twenty
  packages are installed, and each one must be carried by every packaging recipe.
- **No capture helper programs.** wlroots and niri capture does not depend on `grim`
  being installed; the protocol is implemented in the crate.
- **Capture and history are plain libraries.** `unisic-capture` and `unisic-history`
  do not depend on the UI, so the CLI uses them without booting a window, and they are
  unit-tested without a display.
- **Ownership is checked by the compiler.** The class of bug `AGENTS.md` in the C++
  repo spends a chapter on (parentless `QObject`s, dangling lambda captures, deleting
  an object with queued events) cannot be written in safe Rust.
- **One language.** No C++/QML boundary, no context properties, no metaobject strings
  that only fail at run time.
- **Faster and lighter where it was measured.** A cold window shows in a third of the
  time, a capture reaches its file in half, an idle tray instance holds a third of the
  memory and recording takes less CPU; see [Benchmark](#benchmark).
- **A mode for weaker computers.** One switch in Settings, General, and in the welcome tour,
  which also says whether it is recommended for this computer (it is with four processor
  threads or fewer, or with less than 8 GB of memory). On two efficiency cores of a Core
  i5-13400F, a 5 s recording of a moving 1080p screen took 51 to 59% less processor time in
  all, and its file was ready in under a second instead of 2.6 to 5.8 s. With no graphics card
  encoding, the file came out about 2.7 times bigger; with NVENC it was about the same. The
  original has none.
- **Instant replay on very wide screens stays on the graphics card.** H.264 encoders in
  hardware usually take at most 4096 pixels a side, so a wider picture went to the processor.
  The ring now asks its source for a picture within that (`shrink::Limits`), only when the
  area can be wider and such an encoder works. A moving 5120x1440 screen under a nested KWin
  (RTX 4060 Ti, dev build, Unisic and ffmpeg together): 2.1 cores and 58 frames a second
  instead of 5.0 cores and 35. On X11 and through the portal the processor shrinks the frames,
  on up to four threads, 6 ms each. There it saves processor time but not frames: the same
  screen under Cinnamon X11 took 1.2 cores at 19 frames a second instead of 2.4 cores at 22.
  macOS has no hardware encoder in the ring, so nothing changes there.
- **A WebM is encoded once on an NVIDIA card.** The original always records a lossless
  intermediate on the processor and converts it at the stop; beside a busy processor that
  intermediate drops frames. Where AV1 NVENC works, the port encodes a WebM straight to AV1
  while it records, and at the stop encodes the sound only. A 1440p game at 45 fps beside 16
  busy threads (i5-13400F, RTX 4060 Ti) went from 20 to 38 fps and from 10 gaps over 100 ms to
  1, and its file was ready in 0.6 s instead of 4.3 s; per frame the file is about 15%
  bigger at the same quality (VMAF 98). A recording that was paused is still converted at the
  stop. The price: if the card refuses the recording after it passed the check, there is no
  lossless copy to encode in software. Other cards, and Macs, still take the lossless route.
- **Sound from every output, one track per application.** The original records the
  default output's monitor only, so a game on the speakers and a call on the headphones
  never meet in one file. The port records every sound card output (virtual ones such as
  EasyEffects are left out, so nothing doubles) on Linux and Windows, and with separate
  tracks on Linux every application that plays gets its own named track, also one started mid-recording.
- **Parts of a track in the trim window.** The original has one volume per track. In
  the port every track has a lane with its waveform under the timeline: drag across it
  to pick a part of that track only, then the bar over the part cuts it out or makes it
  louder or quieter (0 to 200%; dragging the part up or down and the arrow keys do too).
  The preview plays it and the saved copy has it, with the mix rebuilt from the edited
  tracks. A clip recorded into one track says so there, with the switch that splits it.
- **A clip timeline in the trim window.** The original keeps one selection with dropped parts
  in it and plays everything at one speed for looking only. In the port the timeline holds
  clips side by side with no gaps, and what it shows is what is saved: split at the playhead
  (the second of two cuts leaves the piece between them picked, so Delete takes that one, and a toast with Undo says how much went),
  drag a clip's edges to trim it, drag the clip to move it, duplicate it, delete it, and give
  each its own speed (0.25x to 4x, heard at its pitch, in the saved copy too). At most
  `MAX_CLIPS` of them. The volume parts of a track stay tied to the recording, so they follow
  their clip, and a duplicated clip shares them with the first one. Crop, colors, fades and
  track volumes are for the whole video; only the speed belongs to a clip. A drag inside the selection moved it in the original; here it moves the clip.
- **The trim window keeps up with the pointer.** The first move of the playhead decodes a
  bounded set of small pictures of the whole recording (at most 240 and 64 MB, 0.4 to 1.1 s
  for 30 s at 1440p); a drag shows the nearest of them at once and the exact frame when it is
  ready, about 0.4 s later. Only one exact frame is decoded at a time, always the newest asked
  for. The thumbnails are made from the keyframes, in about 0.3 s instead of 3 for 30 s of it;
  with fewer than 12 of them a second pass over every frame, on 4 threads, replaces the row.
- **A save of a trimmed copy can be canceled**, which removes the unfinished file and keeps the
  edits, and the preview can be muted (M). The original has neither.
- **A lossless cut of several clips.** The original copies the streams of one plain span only.
  The port joins any clips at 1x through the concat demuxer, each start moved back to its
  keyframe, so 20 s of 1440p in two clips is saved in 0.14 s. When the picture must be
  encoded, a WebM uses the hardware encoder a recording would (AV1), and falls back to
  software if it fails: the same 20 s took 6.8 s instead of 37.9 with NVENC, for a file 1.6
  times as large. Recordings and saved copies get a
  keyframe every 2 s, so a lossless start is at most 2 s early; older recordings may have
  them 250 frames apart.
- **Playback in the trim window starts from a ready decoder.** Once the playhead has rested for
  200 ms, a paused ffmpeg holds the first frames, so Play shows a picture after about 0.1 s
  (0.4 s if pressed earlier). It costs about 300 MB for 1440p AV1 and no CPU while it
  waits, and it is ended by a move of the playhead, a pause and a window that loses focus.
- **Copy, upload and delete on the recent captures themselves.** On Capture, Record, Edit and Clips the
  pointer over a tile shows them as buttons (`page_capture::recent_act`); an upload has Copy link in
  place of Upload, and a starred capture cannot be deleted there either. The
  same from the keyboard is in History. The Recordings strip is left out while Keep the whole
  session is off and no session is saved.
- **Clips in a small window on top (picture in picture).** The floating preview also plays
  recordings and GIFs, in a loop, with play, seek and mute: from a button on the Clips page,
  the History menu, or a click when Settings opens captures in the floating preview. One
  recording plays at a time; deleting its file closes it. It opens at the top right and stays
  above other windows on layer-shell Wayland desktops, X11, Windows and macOS. GNOME on
  Wayland gives an app no say in either, so there it is an ordinary window. The picture is
  decoded at 1280x720 at most, by one `ffmpeg` (about 380 MB for a 1440p H.264 clip, a second
  one for the last 3 s of each round). Seen on KWin and on Cinnamon X11 only.
- **A crop drawn by hand in the trim window.** The original crops to 16:9, 9:16 or 1:1. The
  port also has a Custom frame, dragged by its corners and edges or moved whole.
- **Rotation, mirroring, colors and fades in the trim window.** Quarter turns, both flips,
  brightness, contrast and saturation, the same in the preview, the saved frame and the
  export. A clip can also fade in and out, picture and sound together.
- **Glass windows.** Frosted glass, Liquid Glass or a custom opacity and blur behind every
  window of the app, on Windows, macOS, KWin, COSMIC and other Wayland compositors that
  blur. The original's windows are always solid. Windows 11 22H2 and later draw it with the
  system's acrylic backdrop (`chrome::Backdrop`), which Windows turns solid while a window
  is inactive or its transparency effects are off; dark cards there are lighter panes, as
  the acrylic tints what is behind. Where nothing can blur (Windows 10, X11),
  Settings offer the Liquid Glass controls on a solid window instead: the old accent blur
  of Windows 10 also covers the invisible resize frame around the window.
- **Deleting from the editors, a drag that selects.** The image editor's More menu and the
  trim window move the open file to the trash; in History a drag with the right button
  selects the tiles it passes.
- **Clip settings apply at once.** The original takes a clip's sound switches, volumes,
  microphone, tracks, keys and source when instant replay starts, so a change waits for
  it to be stopped and started again. The port restarts a running ring with the change
  once it settles (600 ms); the seconds the old ring held are dropped, since its tracks
  differ from the new ring's.
- **Instant replay in 1080p or 720p.** The original always keeps the full size and only the
  trim window makes a clip smaller. The port makes the frames smaller before the encoder
  gets them (`source::open`'s `side`). KWin's region cast and ScreenCaptureKit render them
  smaller. On Windows a shader does it, so only the small picture is read back from the
  card; a frame the card cannot do, or one GDI had a part in, is averaged on the processor.
  X11, the portal (GNOME) and a window's cast on KDE are always averaged there.
- **Clips of several lengths.** The original saves one length. The port has four more
  hotkeys (`clip-1` to `clip-4`), each with a length of its own, and the ring keeps as
  much as the longest one with keys needs; the ring is on disk, so this costs no memory.
- **Marks in a kept session.** A hotkey or a controller chord (`hotkeyMark`, `gamepadMark`,
  both empty at first) marks the moment while the ring keeps the whole session
  (`unisic_record::marks`). The marks are written into the session's MP4 as chapters, so they
  survive a rename or a move; the trim window reads them back as flags on the ruler (`N`,
  `Shift` `N`). When the ring stops, `clipMarkClips` cuts 15 s either way of each mark into
  the clips' folder without encoding, overlapping ones as one clip. A session holds at most
  1000 marks.
- **Marks set by the game** (`clipAutoMarks`, off at first; `clipKillClips` cuts clips around
  the kills and goals; `unisic_record::events`). Only interfaces the games offer are used. Counter-Strike
  2 and Dota 2 (Game State Integration): `gamestate_integration_unisic.cfg` is written into the
  game's cfg folder in every Steam library, with a random token, and removed when the setting is
  turned off; the game reads it when it starts and then posts its state to `127.0.0.1:24317`.
  Dota 2 does so only with `-gamestateintegration` in its launch options. League of Legends
  (Live Client Data API, `https://127.0.0.1:2999`) and War Thunder (`http://127.0.0.1:8111/hudmsg`)
  are asked through `curl` every 2 s during a match, so a mark can be up to 2 s late. War Thunder
  sends the battle's messages as text in the game's language, so the player is found by
  `clipWarThunderName` and the kill by a list of that game's words (`DOWNED`). Rocket League
  (Stats API): `PacketSendRate` in `TAGame/Config/TAStatsAPI.ini`, or `DefaultStatsAPI.ini`
  without it, goes from 0 to 3 and back to 0 when the setting is turned off; the game then sends
  JSON on a local TCP port. It does not name the player, whose team is the one with its boost
  told. The code is the same on every system, but not every game runs on all of them:
  Counter-Strike 2 and Rocket League have no macOS version, League of Legends no Linux one. On
  Linux only Steam's copy of Rocket League is found. All were tested with made-up reports, not
  with the games. Cost, only while a session is kept with the setting on: up to four threads, ten
  looks a second at the local port (only with Counter-Strike 2 or Dota 2 installed) and up to
  three local connection attempts every 5 s; a request or a message holds at most 64 KB.
- **Clips have a size limit.** The original encodes the ring at constant quality with no
  maximum. The port caps the bitrate by size, frame rate and the Video quality percent
  (at 50% and 60 fps 16 Mbit/s for 1080p and 25 for 1440p, half as much again for the
  software encoder; none at 100%). A hard scene of a 1440p game, captured at 33 fps with
  NVENC, went from 44 to 14 Mbit/s. The picture there is measurably softer (VMAF 92
  instead of 99); a higher percent buys it back. Recordings keep constant quality without
  a cap.
- **A silent microphone is named.** When a recording or the ring starts with the
  microphone on, half a second of the input is read in the background; if it sends only
  digital silence (a dead jack, a muted or unplugged input) a toast says so, instead of
  a clip whose voice track is found empty afterwards.
- **Recording and clipping show in Discord.** With Settings, Clips, "Show recording and
  clipping in Discord" on (the default), a recording or GIF puts "Recording screen with
  Unisic" on the user's Discord profile, and a running ring "Clipping <game>" once a game
  is detected, with a Steam game's cover beside the Unisic logo; both with the time since
  they started and a Get Unisic button. While both run, the recording shows. It goes away
  when they stop, and a restarted Discord gets it again within a minute. "Anonymous mode
  in Discord" below it (off by default) leaves the clipping and the game out: only
  recordings show. The original has none.
- **Shortcuts on a game controller.** The original has none. On Linux and Windows the port reads the
  controller's buttons itself (no Steam Input or helper needed), so Home+RB (Select+RB on Windows,
  where Home opens the Game Bar and the presses after it are lost for a few seconds) saves a clip
  in the middle of a game without reaching for the keyboard, and any other hotkey action
  takes buttons too, one alone or several held together; Settings > Hotkeys records them
  in the same field as the keys, only a controller chord carries the controller icon, and there is no switch: it always works.
  Only Save clip and Instant replay on/off have buttons to begin with. On Linux it waits on the device with no timer and wakes only for
  button presses; Windows has no such wait for XInput, so it polls while a pad is there. XInput
  leaves the PlayStation pads out: a DualSense, DualSense Edge or DualShock 4 is found among the HID
  devices and read beside Steam and the game, on a cable and on Bluetooth, with nothing sent to it.
- **Shortcuts on a mouse.** The wheel click and the two side buttons, alone or with
  modifiers, run any hotkey action on all three systems, recorded in the same field
  (`crates/unisic-shell/src/mouse.rs`). They are only listened to, so the app under the pointer
  gets the click as well. Linux reads evdev and needs the same access to `/dev/input` as a
  controller; Windows asks `GetAsyncKeyState` 60 times a second while such a shortcut is
  set; macOS uses NSEvent monitors. Windows and macOS were compiled only, and no
  physical button was pressed on any of the three.
- **An opening on the first start.** `crates/unisic-shell/src/opening.rs` draws the icon's six
  blades over the welcome tour for 2.6 s: they come together, shut over the window (with the
  capture sound, unless it is off) and part on the tour. A click or a key ends it, and
  the mode for weaker computers leaves it out. It asks for frames only while it plays.
  The first run covers the whole screen, with the tour as a card the size of the main window.
  When the tour ends the blades shut once more, the window leaves the full screen behind
  them and they part on the app where the card was. A replay from Settings stays in the
  window. macOS uses the borderless full screen without a Space of its own, where the
  window cannot be minimized; Windows and Linux use the native one.
- **Import from other apps.** Settings > General, and the welcome window for the apps whose
  settings it finds, read Spectacle, Flameshot, ksnip, Satty, ShareX, Medal, CleanShot X and
  the macOS screenshot tool: shortcuts, folders, format and capture options, from ShareX
  also the custom uploaders. The readers are in `crates/unisic-settings/src/foreign.rs`, the
  list of apps per system in `crates/unisic-shell/src/migrate.rs`. Nothing is written to the
  other app, so KDE keeps giving Spectacle its shortcuts until the user clears them; ours
  stay beside the imported ones. ShareX's built-in accounts are encrypted for its Windows
  user and stay behind, as does a `.sxb` backup. Shottr is left out: its settings sit in its
  sandbox container. The formats of Medal, CleanShot X and ksnip on Windows and macOS come
  from what others published; no import was run on a real installation of these apps.
  The welcome window takes one app only; Settings stays open for another. The apps' logos in
  `assets/apps` come from their repositories, from cleanshot.com and from Medal's App Store page.
- **Opacity of the line and of the fill** as their own controls beside each color.

## Where it is worse

- **It is not finished.** Nearly every feature is written, but some desktops were
  never tried, and there are only test packages; see [Gaps and plans](#gaps-and-plans).
- **Wayland recording is checked on KDE and niri only.** Every other Wayland desktop goes
  through the ScreenCast portal. That path was run on niri in a virtual machine, share
  dialog and its kept answer included, but never on GNOME Shell or a wlroots desktop.
- **The sound of the trim preview on macOS was never heard.** It plays through an audio queue
  there (pw-play or paplay on Linux, WASAPI on Windows), which is type-checked for macOS but
  has not run on a Mac. The saved copy has its sound.
- **Some of the original's settings are gone.** To make Settings shorter the port has
  no separate recording watermark (recordings use the screenshot one), no per-tool icon
  names (the icon style stays), no overlay toolbar icon size, mode indicator style,
  alignment guides or measurement copy format, no automatic image conversion, and
  the program run after capture always stops after two minutes. The removed options' keys
  stay in the settings file (an import keeps them) and are no longer read.
- **It depends on a fork of GPUI.** Twenty-eight commits on top of its `main` of 2026-12-29, ours to
  rebase whenever GPUI moves.
- **Used daily, but by few people.** Its author and about ten friends use it every day and
  report bugs as they find them; the C++ app has years of reports from many more machines.
  Scripted checks run on KDE Plasma on Wayland and in a Windows 11 VM. X11 was
  run in a nested KWin and in Cinnamon, niri 26.04 with the Noctalia shell in a virtual
  machine (one screen, and two with scales 1 and 1.25; never on real hardware), macOS by its tests and without clicks. Typing
  through an input method was checked with ibus on X11 only (Japanese with Anthy, Chinese
  with libpinyin), not on Wayland, Windows or macOS, nor with fcitx. GNOME, wlroots,
  Windows 10 and Intel graphics were not checked by us; AMD graphics only in the speed measurements, fractional scales only on niri.
- **File dialogs on niri need Nautilus or one line of configuration.** niri hands them to
  GNOME's portal, which asks Nautilus for them. Without Nautilus nothing opens, and Unisic
  now says so in a message (tested; the dialog with Nautilus installed is not). `org.freedesktop.impl.portal.FileChooser=gtk;` in
  `~/.config/xdg-desktop-portal/niri-portals.conf` (a copy of the system file) gives the GTK
  dialog instead.
- **GPUI is younger than Qt.** Things Qt gives for free had to be worked around or are
  missing: no four-way move cursor (moving a mark shows the open hand), a hand-written
  tray, and names for screen readers that every
  control has to be given by hand, where Qt's bridge finds many by itself. A screen reader
  gets a multi-line text as one run, without lines.
- **Known limits of scrolling capture:** it follows a page up to about the view's
  height 30 times a second (measured on a 380 px view: exact at 9000 px/s, lost at
  12000 px/s), and a bar that pins itself in the very last frame stays in the picture,
  as in the C++ app: without a later frame it cannot be told from the page.
- **The old and the new Unisic use the same settings and history.** That is why nothing is
  lost when you switch. The catch is running both at once:
  - Neither notices what the other has just saved. If you change the same setting in both,
    the one saved last stays.
  - If both add a capture to the history in the same instant, one entry can go missing.
  - Each shortcut works in one of them only, and with instant replay on in both, both record.

  Normally this does not come up, because the new one closes the old one:
  - **Linux:** when it starts. It leaves the old one running if that one is recording,
    converting, uploading or keeping a replay, if either is a Flatpak, or if the old one does
    not quit within 5 seconds. Starting the old one again by hand also gives you both. Run
    once, in a sealed Plasma session against the 0.8.7 AppImage.
  - **Windows:** in the installer, which closes the old one by force without asking what it is
    doing, then replaces it. Finish a recording before you install. Not run against the old
    app.

  For developers: a save takes the same `unisic.conf.lock` as QSettings, waits up to 3 s for it,
  then writes regardless. An entry that cannot be read is left out and the file kept aside as
  `*.broken-<time>`. The C++ app rewriting the history drops the port's own keys (sizes,
  `origin`). Builds up to 0.9.0-beta kept folders of their own; the first start of a release
  build takes them in once (`src/migrate.rs`, checked by unit tests only) and renames the old
  `settings.json` to `settings.json.migrated`.
- **Game controllers are only lightly tested.** A real Xbox controller on Linux and a real
  DualSense on Windows both work, but not every button and case was tried. Bluetooth on
  Windows, the DualSense Edge, and LT and RT on Windows are covered by unit tests alone, as far
  as we know. On Linux a pad is read from evdev, on
  Windows from XInput and, for the PlayStation pads, from their HID reports; decoding, chords
  and detection have unit tests, and virtual pads were run on both. Recording
  a chord keeps listening while another window is active, since the Home button often
  raises one. The Xbox Series pad's Share button is seen on Linux only: XInput does not
  report it. On Linux the analog triggers (LT and RT on an Xbox pad read by `xpad`) work as
  buttons, checked with unit tests and not yet on a real pad; older pads without the standard
  button codes are not seen, and Steam may also act on the Home button.
- **A second codebase to keep in step, for now.** Every change to the C++ app's interface has
  to be copied here by hand. The C++ app will be removed once this port is judged fully ready.

## Benchmark

Measured on 2026-12-13: the C++ app 0.8.11 (Fedora RPM) against a release build of this
port (`cargo build --release`, the default profile: `opt-level = 3`, no LTO). Both ran in
an isolated virtual KWin 6.8.4 at 1920x1080 with their own D-Bus (no portal, a stand-in
tray watcher) and their own home folder, never on the real desktop. Machine: Ryzen 5 5600,
31 GB RAM, Radeon RX 6600, Fedora KDE Plasma. The two programs took turns in every test;
the figures are medians, and the first run of each test was a discarded warm-up. Times to
a first frame come from each program's Wayland log (`WAYLAND_DEBUG`). The screen showed a
photo; the motion recording added a 1080p30 test pattern on top of it.

| Measurement | C++ (Qt) | Port (GPUI) |
|---|---|---|
| Binary | 24 MB | 59 MB stripped (79 MB as built) |
| Libraries in `ldd` | 109 (140 MB) | 9 (5 MB) |
| Libraries mapped by the idle tray instance | 344 (527 MB) | 13 (6.5 MB) |
| `--version` | 33 ms | 2 ms |
| Cold start to the instance socket (1) | 71 ms | 5 ms |
| Cold start to the window's first frame | 664 ms | 220 ms |
| Window opened from the running tray instance | 130 ms | 191 ms |
| `--region` overlay from the tray instance | 453 ms | 320 ms |
| One-off `--fullscreen --output` | 1625 ms, peak 260 MB | 257 ms, peak 36 MB |
| Capture through the instance, to a finished file | 504 ms | 236 ms |
| Idle tray: RSS / PSS / USS | 191 / 78 / 53 MB | 31 / 27 / 27 MB |
| Idle with the window open: PSS / USS | 110 / 81 MB | 86 / 76 MB |
| Idle CPU (60 s) | 0.0% | 0.0-0.03% |
| Threads in the tray instance | 16 | 37 |
| 10 s 1080p recording, still picture: CPU while recording / total CPU time | 74% / 16.9 s | 50% / 15.1 s |
| 10 s 1080p recording, motion: CPU while recording / total CPU time | 80% / 21.2 s | 62% / 20.5 s |
| Stop to finished file (motion) | 1.89 s | 2.18 s |
| Peak memory while recording (USS) | 181-190 MB | 149-160 MB |

(1) The port opens its socket earlier in its start, so this is not full readiness; the
first-frame and capture rows are the fair ones.

The captures of both are pixel-identical, both recordings are valid (H.264, 1920x1080) and
neither left an `ffmpeg` behind. The port starts recording sooner after the hotkey: 298
frames in the same 10 s against 280.

Where this side lost:

- **Memory is not handed back.** Over 50 captures through one instance both climb to
  about 235-253 MB USS and level off, so it is not a leak per capture. After 30 idle
  seconds the C++ app is back at 105 MB; the port stays at 247 MB. Fixed since; two
  causes. The Recent strip, History and the search results kept every thumbnail they
  had ever decoded (0.6 MB each, one more a capture): their image cache now drops a
  picture not drawn for a frame. And glibc gave each thread its own malloc arena, 64 MB
  reserved apiece, which the freed thumbnails and capture buffers left half used: the
  app now asks for two arenas at start. Re-measured with a debug build in a 1280x800
  sandbox, 150 captures through one instance: before, 176 MB at start and 460 MB at the
  end, still climbing; after, 150 MB at start, 193 MB after 25 captures and 199 MB after
  150. The comparison with the C++ app was not re-run. The built-in smoke test, run four
  times in a row, still climbed from 160 MB to 537 MB, for two more causes. Its editor
  layout check measured the text options outside a draw; gpui puts such elements in a
  fallback arena it never clears, and each one held its editor (a 2400x1500 picture and
  its render, 29 MB): the check now reads the size the last draw measured, and the
  editor check test, built with `GPUI_LEAK_DETECTION=1`, fails on any editor left alive.
  And glibc kept 286 MB of what closed windows had freed: two seconds after a window
  closes the app hands it back (`malloc_trim`, off the main thread, 1 to 10 ms in a
  debug build). Re-measured, same
  sandbox: 160 MB at start, then 265, 267 and 244 MB after the three runs.
- **PNGs were 36% larger** (3.16 MB against 2.33 MB for the same pixels): saved as RGBA
  with the fastest zlib level. Fixed since: an opaque capture is saved as RGB at zlib
  level 2. Re-measured on a 2326x1310 screenshot the C++ app saved at 3.91 MB, the port
  now writes 3.63 MB (was 4.32 MB), in 85 ms instead of 21 ms. The 50-capture benchmark
  itself was not re-run.
- **Stopping a recording took about 0.3 s longer** the first time in a run, as the hardware
  encoders were probed then. Fixed since: they are probed while the first recording runs.
  Opening the window from the tray was about 60 ms slower.

### The port before and after the optimization of 2026-12-22

The port alone, release builds of 4bf56a54 and of the optimized tree, in the same kind of
sandbox. Another machine than above, so the two tables do not compare: Core i5-13400F,
31 GB RAM, GeForce RTX 4060 Ti, Fedora KDE Plasma.

| Measurement | Before | After |
|---|---|---|
| Frame rate of a 1080p30 recording with the default audio | 10 | 30 |
| Idle tray: CPU / wakeups per second | 0.004% / 2.2 | 0.001% / 0.2 |
| Idle with the window open: CPU / wakeups per second (1) | 0.08% / 21 | 0.01% / 4.5 |
| Idle with the window open: USS | 144 MB | 128 MB |
| Tray menu asked for: answer / USS after it | 138 ms / 61 MB | 5 ms / 33 MB |
| 40 captures in a row, USS after them / 10 s later | 176 / 143 MB | 135 / 126 MB |
| The same with notifications | 362 / 125 MB | 105 / 42 MB |
| Editor opened and closed for 16 captures | 133 / 133 MB | 92 / 44 MB |
| History thumbnail of a 1080p / 4K capture | 30 / 53 ms | 7 / 5 ms |
| CPU time to the window's first frame | 0.53 s | 0.45 s |

(1) Four of the 4.5 are a thread of NVIDIA's own driver.

The time to a first frame (about 0.3 s), a window or an overlay opened from the tray and a
capture to its file (about 0.1 s) stayed within the spread of the runs. The recording lost
its frames because each silent application track took 100 ms to open and the picture waited
for all of them. The memory went to a fixed 1 MB `M_MMAP_THRESHOLD`, as in the C++ app, to
one picture shared by the capture, its file, the clipboard and the editor, and to at most
eight capture notifications on screen (Linux).

Binary size: `opt-level = 3` is already the release default and shrinks nothing. The
optimized build is 92 MB, 71 MB of it without symbol names. Measured on 4bf56a54 (91 MB),
`lto = "fat"` with `codegen-units = 1` gives 63 MB (55 MB stripped, 18 MB instead of 22 as a
zstd download), but builds about three times longer and none of the timings above changed;
`lto = "thin"` grew it to 93 MB. So LTO stays off. `strip` stays off too: the crash log
names its functions from the symbols. `opt-level = "s"` or `"z"` would save more, but slows
the hot paths (frame copies, annotation drawing). `panic = "abort"` is out: the text
recognition and the X11 recorder rely on `catch_unwind`. Even then the binary stays larger
than the C++ app's 24 MB, because the UI stack is linked in.

## Gaps and plans

`feature-coverage.md` lists every feature of the original, row by row, with where
it lives in both codebases, its state and the test that covers it.

Partly done or not proven:

- **Windows and macOS:** our own checks run in one virtual machine each (Windows 11, macOS 27).
  macOS was never run on real hardware. The rows above say what each has.
- **Portal dialogs:** recording and scrolling capture through the ScreenCast portal were run
  on niri in a virtual machine, with GNOME's share dialog. GNOME Shell itself was never run.
- **Updater:** works against a local copy of GitHub's release list (AppImage, the bundle swap
  on a Mac, the staging on Windows 11), against a local feed (the staging on Linux) and against
  the test channel (AppImage, Windows 11). The port's one release is `0.9.0-beta`, and no
  update was ever installed from GitHub itself. Test builds are a third channel that installs signed builds from
  unisic.deandark.me between releases, and a public release, beta or stable, once one is newer.
  A beta is newer than the test builds of the same version whose commit is older than its own.
  A build made with `UNISIC_BUILD` (below) starts on it.
- **Packaging:** a Windows installer and zip, a Linux AppImage and a macOS zip and dmg, as test
  builds and as the pre-release `0.9.0-beta`. No stable release yet.
- **Verification:** GNOME and wlroots desktops are tested in code only, X11 in a nested KWin
  and in Cinnamon, niri in a virtual machine. Sound cues and the microphone on Windows were
  not run by us.
  On macOS the last merges were only type-checked: the redrawn capture toolbar, the sound
  switches while picking an area, the editor's new selecting and snapping, and the title and
  start folder of the folder dialog were not run there.

Plans, in order:

1. Fix what daily use on Linux and Windows finds.
2. GNOME and wlroots sessions, niri on real hardware, and X11 on real hardware.
3. macOS on a real machine.
4. Packages and a first release. Once the port is judged fully ready, the C++ app is removed.

## Dev switches

Environment variables for driving the app without input, used to verify changes:
`UNISIC_PAGE`, `UNISIC_PANE`, `UNISIC_OPEN`, `UNISIC_FOCUS`,
`UNISIC_TYPE` (start on a page, pane, open flyout, focused field, typed text),
`UNISIC_REGION="x,y,w,h[@screen]"` and `UNISIC_REGION_CANCEL=<ms>` (confirm or
cancel a region with no pointer), `UNISIC_REGION_FAKE="WxH,ms"` (the overlay in an
ordinary window over a generated picture), `UNISIC_REGION_DRAW` (scripted marks:
`tool [#rrggbb] [width] x,y x,y; ...`), `UNISIC_REGION_PLAIN` (save without the
marks), `UNISIC_SCROLL_PAGE` and `UNISIC_SCROLL_PAGE_REF` (a self-scrolling
test page and its reference image), `UNISIC_SCROLL="<n>f|<n>ms"` (end a scrolling
capture by itself), `UNISIC_EDITOR=<file>|WxH` (only an editor window, on a file or
on a generated picture), `UNISIC_EDITOR_DRAW` (a script for it: the overlay's strokes
in image pixels plus `crop`, `turn`, `resize`, `insert`, `zoom`, `pan`, `undo`, `redo`,
`layout`, `save`, `saveas`, `copy`, `paste`, `pastetext`, `colors`, `hsv`, `alpha`, `key`,
`menu`, `quick`, `library`, `ocr`, `copytext`, `redact`, `review`, `upload`, `settle`, `wait`,
`close`, `back` and `state <file>`; the full
grammar is at the top of `crates/page-edit/src/editor/dev.rs`), `UNISIC_EDITOR_QUIT=<ms>`
(quit that long after the script), `UNISIC_DROP="<path>:<path>"` (a drop of those
files on the main window), `UNISIC_DRAG="<path>:<path>"` (holds them over it without
dropping) and `UNISIC_PASTE=1` (a Ctrl+V there),
`UNISIC_MODELS=<folder>` (where the OCR models are, for a run from the build folder:
`crates/unisic-ocr/models`) and `ORT_DYLIB_PATH=<file>` (the ONNX Runtime library to load; a
missing file shows what the editor does without one),
`UNISIC_OPTIONS="key=value;..."` (the
after-capture options: `copy`, `save`, `popup_style`, `popup_secs`, `last_region`, ...),
`UNISIC_SHOOT=fullscreen|window|region|measure|ocr|last|monitor` (take that shot at start),
`UNISIC_CARD=window|<action>` (the capture card in an ordinary window, or one of
its actions run by itself), `UNISIC_HISTORY="select=0,2;star;menu=1;..."` (what a
pointer or the keyboard would do on the History page, one step every half second;
after `trash` the steps go to the trash view: `list`, `restore`, `restore-all`, `back`, ...),
`UNISIC_FUNIC="trash;files;refresh;select=0,1;star;unstar;details;tag=<tags>;save;settings;set=tidy:<n>|compress|originals|<size>:<text>;delete;restore;empty;confirm;search=<words>;sort=new|old|name|size;key=<key>;focus;wait"`
(the same on the Funic page, which needs a connected server),
`UNISIC_PICTURES` and `UNISIC_DATA` (point
captures and the history at other folders; recording keeps its temporary files under
`UNISIC_DATA/cache` and background removal its model and runtime under `models` and `onnxruntime` there), `UNISIC_SERVERS_EDIT=<server name or +>`
(open the Servers edit sheet; `funic:<address>` opens Connect Funic), `UNISIC_SERVERS_DO=test|cancel|save|chain|delete:<name>|import:<path>|connect`
(what the Servers buttons do), `UNISIC_SERVERS_DRAG=<name>:<slot>[:hold]` (drag a
server to a slot and drop it, or keep it in hand), `UNISIC_SERVERS_KEYS=tab,shift-tab,escape,...`
(press these keys on the Servers page), `UNISIC_CLIPBOARD=text:<text>|file:<path>|image:<png path>`
(what "Upload clipboard" and the QR code take for the clipboard), `UNISIC_UPLOAD_LOCAL` (refuse every upload that
does not go to this machine's loopback),
`UNISIC_RECORD="gif|video:screen|region|window[:seconds[:source]]"`
(the Record page starts that recording when it opens; with `region`, set
`UNISIC_REGION` too), `UNISIC_RECORD_WINDOW_PID=<pid>` (the window source
records that process's biggest window, not the active one), `UNISIC_TRIM=<file>`
(opens that recording in the trim window),
`UNISIC_REPLAY="x,y,w,h[:start,save@<s>,mark@<s>,stop@<s>,<setting>=<value>@<s>]"` (instant
replay records that rectangle of the first screen, and the steps run at those seconds
after start; a setting step changes it as its control would) and
`UNISIC_TRIM_DO="seek:2,s,delete,seek:4,s,speed:2,earlier,zoom:2,aspect:3,size:2,compress:3,crop:0.2,frame:40:20:200:160,gain:0.5,region:1:1:2:0,lossless,name:x,undo,redo,save,close,state"`
(drives it, a step every 400 ms; `speed:n` is for the clip under the playhead and `speeds:n` for all of them, `earlier` and `later` move that clip; `region:track:from:to:level` sets a part of a track and
selects it, level 0 cuts it out; `frame:x:y:w:h` is the crop drawn by hand; `turn:left` and `turn:right`, `flip:horizontal` and `flip:vertical`, `look:brightness:contrast:saturation` (each -100 to 100) change the picture; `fade:in:out` takes seconds; `compress:n` is the level, 0 (none) to 4; any other word is a key such as `space`, `i`, `shift-n`).

A run with `UNISIC_DATA` or `UNISIC_PAGE` set stays off the desktop: no
instance socket, hotkeys, tray, autostart upkeep or portal screenshot grant (a run with
`UNISIC_CONFIG` set leaves the autostart entry alone too).
`UNISIC_SHELL=on|off|instance,hotkeys,tray,autostart` overrides
that, `UNISIC_INSTANCE=<suffix>` gives a test run its own socket,
`UNISIC_HOTKEYS=portal` forces the portal backend, `=x11` the XGrabKey one, and `=none` plays a desktop with no
backend (the shortcut stores then follow `XDG_CURRENT_DESKTOP` and `XDG_CONFIG_HOME`),
`UNISIC_PANE=hotkeys:end` opens a settings pane scrolled to its end (`capture:2` at its third card),
`UNISIC_HOTKEY_RECORD="<action id>=<gpui keystroke>"` records a chord on the Hotkeys pane
(an empty keystroke leaves the recorder listening, for a key or a controller), `UNISIC_DIALOG=system-check|welcome[:<step>]|log|notes|shortcuts`
opens that dialog and `UNISIC_DIALOG=first-run` runs the first-run check, which a dev
run otherwise skips. `UNISIC_CONFIG` is the folder that holds `unisic.conf` and
`themes/` (by default `UNISIC_DATA/config` when that is set, else the original's,
`~/.config/unisic`, or `~/.config/unisic-dev` for a debug build), `UNISIC_VIDEOS` the default recordings
folder, and `UNISIC_SET="name=value;name=value"` changes settings at start by their
original names, e.g. `themeName=light;imageQuality=80`. `UNISIC_LOG=0` keeps the
activity log in memory only, with no file under `<data>/logs`.

`UNISIC_DEV_BUTTON=<label>` presses that button of the Developer pane a second after
the start, `UNISIC_HELPER=1` uses the X11 helper wherever an X server answers (`0`
never), `UNISIC_STOP_STALL_MS=<ms>` is how long a stopped encoder may make no progress
before the recording is given up (25000), `UNISIC_SCROLL_LOOK=going|lost|full|covered`
shows the scrolling capture's overlay in a plain window, `UNISIC_UPDATE_FEED_URL`
points the updater at a feed of your own and `UNISIC_THEMES_URL` the gallery of a theme link at
an index of your own (a debug build also takes `http://127.0.0.1:<port>`).

`UNISIC_BUILD=<YYYYMMDDHHMM>` while building makes a test build: the stamp is part of the
version (`0.9.0-beta-202612220100`) and the update channel starts on Test builds.
`UNISIC_COMMIT_TIME`, in the same form, is for a release: the version stays plain, and the
updater can tell the test builds made before that commit from those made after it. Both are
UTC; the release workflow sets them.

## License

GPLv3, as Unisic.

The sticker art in `crates/page-edit/assets/stickers` is Twemoji, CC BY 4.0 (its licence
and the Unicode data's are beside it); `resvg` draws it, `flate2` unpacks it and
`serde_json` reads its catalogue, all three already in the build. The OCR models in
`crates/unisic-ocr/models` are PaddleOCR's PP-OCRv6 tiny, Apache-2.0, converted to ONNX by
RapidOCR (see `NOTICE` there).
