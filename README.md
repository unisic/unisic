# unisic-gpui

An experimental rewrite of [Unisic](https://github.com/unisic/unisic) in Rust on
[GPUI](https://www.gpui.rs), the UI framework of the Zed editor. The C++/Qt Quick app is
the product; this is a port in progress that copies its interface 1:1 and is replacing
its subsystems one at a time.

**State today:** all seven pages are drawn, screenshots work (full screen, active
window, region with annotation tools, scrolling capture on KDE) with a capture history,
and the screen can be recorded to MP4, WebM or GIF without sound (screen, region, window; KDE checked).
Everything else on the pages is a faithful skeleton: the controls are there and respond, but the editor, uploads, global
hotkeys and persisted settings are not behind them yet. Do not use it in place of Unisic.

## Build and run

```sh
cargo build --workspace
cargo run                       # the window
cargo test --workspace
```

Needs a Rust toolchain with edition 2024. GPUI comes from our fork,
[unisic/gpui](https://github.com/unisic/gpui) (branch `unisic`: release 0.3.0 plus
`Window::with_paint_scale`, which the pressed-button scale needs), pinned by commit in
`Cargo.toml`; cargo fetches it. Beyond what GPUI itself links (Wayland/X11, Vulkan,
fontconfig) the Linux build needs PipeWire's headers and libclang (`pipewire-devel`,
`clang`; the `pipewire` crate generates its bindings), for recording. No Qt and no
Tesseract. Recording runs the `ffmpeg` program from `PATH` (6.0 or newer, with
libx264 or another H.264 encoder for MP4 and libvpx-vp9 for WebM); it is not linked,
and without it only recording is unavailable.

```sh
unisic-gpui --fullscreen --output shot.png
unisic-gpui --window     --output shot.png
unisic-gpui --region     --output shot.png
unisic-gpui --scroll     --output shot.png   # KWin on Wayland only
```

Exit codes: 0 saved, 1 failed, 2 bad arguments, 3 cancelled (region, scroll).

```sh
unisic-gpui --record --fullscreen --output clip.mp4            # until Ctrl+C
unisic-gpui --record --region --output clip.webm --duration 10
unisic-gpui --gif --area 100,100,640,360 --output clip.gif --fps 15 --quality 2
unisic-gpui --record --window --output clip.mp4 --cursor --source kwin-cast
```

`--record` takes the format from the path (`.mp4`, `.webm`). A recording ends after
`--duration` seconds, at the duration limit (30 s for a GIF unless `--duration` says
otherwise) or on Ctrl+C / SIGTERM; the file is finished in each case. `--source` picks
the frame source: `kwin-cast` (KWin's own screencast over PipeWire, no dialog),
`kwin-shot` (repeated KWin stills), `portal` (ScreenCast portal, shows the share
dialog) or `auto`, which tries them in that order.

Captures from the tiles go to `~/Pictures/Unisic-gpui`, the history to
`~/.local/share/app.unisic.UnisicGpui/` (`history.json` + `thumbs/`). Both are separate
from the real Unisic's folders on purpose, so the two can live side by side.

## Layout

```
src/                    the shell: window chrome, navigation rail, header, CLI
crates/unisic-kit       theme tokens and the shared controls (the QML kit's counterpart)
crates/unisic-capture   screenshots and the scrolling-capture stitcher, no gpui dependency
crates/unisic-annotate  annotation model, undo/redo and rasterizer (tiny-skia), no gpui
                        dependency; the same rasterizer draws the preview and the file
crates/unisic-history   history list + thumbnails, no gpui dependency
crates/unisic-shell     single instance, global hotkeys, tray icon, autostart, System check;
                        one `dispatch` that tiles, tray, hotkeys and a second launch share
crates/unisic-tools     the tool catalogue and the options bar the overlay and the editor share
crates/unisic-ocr       text recognition (ort, loading ONNX Runtime at run time), what to
                        redact (fancy-regex), QR codes (rxing); no gpui dependency
crates/page-*           one crate per page: capture, record, clips, edit, history,
                        servers, settings
```

`MIGRATION.md` is the guide for moving page code onto the kit.

## What differs from the C++ version

| Area | C++ / Qt Quick | This port |
|---|---|---|
| Language, UI | C++20, Qt 6, QML | Rust, GPUI from our own fork (GPU-rendered, no QML, no scripting layer) |
| Build | CMake, about 20 system `-devel` packages | `cargo build`, crates only |
| Capture helpers | `grim` shelled out on wlroots/niri | wlr-screencopy spoken natively, no helper program |
| Capture backends | KWin ScreenShot2, portal, GNOME Shell, grim | the same four, same order per desktop, rewritten |
| Windows capture | GDI BitBlt | GDI BitBlt (compiles; never run) |
| X11 session | supported | the window is built for Wayland only; capture routing knows an X11 session (portal, no wlr-screencopy) but was never run on one |
| Region overlay | layer-shell, annotate before the shot | layer-shell, annotate before the shot: pen, highlighter, line, arrow, rectangle, ellipse, numbered steps, blur, pixelate, spotlight, magnifier, text, callout, ruler, colour picker, smart eraser, select/move/resize, undo/redo. Missing: custom colour dialog, recent colours, rotation, multi-select, window snapping |
| Numbered steps | a click places a number | a click places a number; a drag pulls it away on a pointer to the spot (new here) |
| Scrolling capture | PipeWire frames, any desktop with ScreenCast | repeated KWin area captures at 30 fps, the same stitcher ported with its tests; KWin on Wayland only, manual and vertical only |
| After capture | editor, clipboard, save, upload, notification card, each independent | save to disk only |
| History | list, thumbnails, favourites, rename, search, delete, upload links, recordings | list and thumbnails of screenshots only |
| Settings | persisted, export/import | controls drawn, nothing persisted |
| Recording, GIF | PipeWire frames into an ffmpeg child; audio, cursor effects, keystroke badge, trim | the same pipeline (raw frames with our timestamps into an ffmpeg child, lossless intermediate, two-pass GIF palette): screen, region with the frame and its pause/stop badge, window; pause, duration limit, cursor. No audio, no cursor halo or keystroke badge, no trim window, no countdown; a recording is not added to the history |
| Clips (instant replay) | yes | page only |
| Editor | yes | the editor window: four layouts, every tool with its options, style presets, crop, turn, resize, insert, shape list, zoom and pan, save in PNG/JPEG/WebP/GIF, copy, upload to the default server, print through `lp`. Text recognition: Copy text, the text selection mode (copy, highlight, redact), Auto-redact with its review list, the highlighter's Text mode. Stickers: Twemoji library with search and skin tones, quick row. Differences: the layout, style presets, recent colours, quick stickers and skin tone last for the run only; Save as GIF is greyed out without ffmpeg as in the original although this build would not need it; the window opens on the primary display, not the one under the pointer; no print dialog |
| OCR | Tesseract or PaddleOCR | PP-OCRv6 tiny on ONNX Runtime 1.20 or newer, loaded at run time from the system (`libonnxruntime.so.1`); without it the editor says so and everything else works. The two models (6 MB, Apache-2.0) are in `crates/unisic-ocr/models` and are looked for beside the binary |
| QR, background removal | yes | page only |
| Uploads, link shortener | yes, over Qt Network plus `curl` for FTP/SFTP/S3 | Servers page (add, edit, delete, default, .sxcu import, test upload) and `--upload <file>`, every transfer through the `curl` program; not yet called after a capture or from History; no floating chip bar for template variables in the edit sheet (the variables are drawn as pills and named in the hints); no Imgur Client-ID is shipped |
| Single instance | local socket, CLI flags forwarded | the same, on its own socket `app.unisic.UnisicGpui.<uid>`; Linux only |
| Global hotkeys | KGlobalAccel, portal, XGrabKey, RegisterHotKey | KGlobalAccel (component `unisic-gpui`) and the portal (written, never run); no X11 or Windows grabs. No default bindings: the C++ app owns those chords. Only the bindings are persisted (`hotkeys.json`) |
| Tray, autostart | Qt tray, autostart file or Background portal | StatusNotifierItem and dbusmenu over D-Bus, the same menu; autostart file `app.unisic.UnisicGpui.desktop`. Linux only; close-to-tray, autostart and the hidden tray entries are not persisted |
| Welcome, System check | yes | both, opened from Settings. Welcome: all seven steps; only the tray, autostart and shortcut controls act, the rest waits for stored settings; no live card preview, no step fade, no first-run latch. System check finds OCR packs by looking in the tessdata folders |
| Translations | eight languages | English only |
| Themes | nine palettes, system bridge, community themes | the default palette only |
| Accessibility | roles, names, focus rings, full Tab chain | roles on kit controls; not audited with a screen reader |
| Packaging, self-update | deb, rpm, Arch, AppImage, Flatpak, Nix, Windows installer | none |

## Where it is better

- **One toolchain, no system `-devel` packages.** `cargo build` on a fresh machine is
  the whole setup. The C++ build stops at configure until about twenty packages are
  installed, and each one must be carried by every packaging recipe.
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

## Where it is worse

- **It does a fraction of the job.** See the table: of the capture, annotate, share and
  record workflow, only "capture, annotate on the overlay and save" and silent
  recording exist.
- **Recording is checked on KDE only.** The KWin screencast and KWin stills were run;
  the portal path (every other desktop) is written but its share dialog was never
  answered, so it has never produced a frame. Recordings have no sound. A window that
  is resized ends its recording. Windows has no frame source.
- **It depends on a fork of GPUI.** One commit on top of 0.3.0 today, but it is ours to
  rebase whenever GPUI moves.
- **Barely tested in use.** Verified on one machine, KDE Plasma on Wayland, mostly by
  checking image sizes and screenshots of a scripted overlay. Real pointer input on the
  overlay (drawing, toolbar clicks, hover tips, the pressed-button animation), scrolling
  capture in a real application, text input through an input method, the portal path after the
  last refactor, GNOME, wlroots, niri, X11, Windows, fractional and mixed scales are
  all unverified. The C++ app has years of bug reports behind each of those.
- **GPUI is younger than Qt.** Things Qt gives for free had to be worked around or are
  missing: no four-way move cursor, a window cannot hide itself on Wayland, colour
  emoji draw blank, no native file dialogs, a hand-written tray, no input-method support checked,
  no accessibility tree comparable to Qt's AT-SPI bridge.
- **Size and memory are not measured against the C++ app.** Only a debug build exists
  (about 155 MB resident on the History page; a debug figure, not a fair one). Qt is
  shared with the rest of a KDE desktop while GPUI is linked into the binary, so do not
  assume this side wins until a release build has been compared.
- **Known defects:** the slider does not follow a drag, Backspace deletes by `char`
  rather than by grapheme, the Settings search field is static, the Window tile
  captures the app's own window, a single monitor cannot be captured through the portal
  or GNOME, emoji in overlay text draw blank, scrolling capture loses track above roughly
  3000 px/s and can keep a bar that pins itself in the very last frame, a control
  disabled from outside still shrinks when pressed, a CLI capture shows in a running app only after a restart.
- **A second codebase to keep in step.** Every change to the C++ app's interface has to
  be copied here by hand until one of the two is retired.

## Dev switches

Environment variables for driving the app without input, used to verify changes:
`UNISIC_GPUI_PAGE`, `UNISIC_GPUI_PANE`, `UNISIC_GPUI_OPEN`, `UNISIC_GPUI_FOCUS`,
`UNISIC_GPUI_TYPE` (start on a page, pane, open flyout, focused field, typed text),
`UNISIC_GPUI_REGION="x,y,w,h[@screen]"` and `UNISIC_GPUI_REGION_CANCEL=<ms>` (confirm or
cancel a region with no pointer), `UNISIC_GPUI_REGION_FAKE="WxH,ms"` (the overlay in an
ordinary window over a generated picture), `UNISIC_GPUI_REGION_DRAW` (scripted marks:
`tool [#rrggbb] [width] x,y x,y; ...`), `UNISIC_GPUI_REGION_PLAIN` (save without the
marks), `UNISIC_GPUI_SCROLL_PAGE` and `UNISIC_GPUI_SCROLL_PAGE_REF` (a self-scrolling
test page and its reference image), `UNISIC_GPUI_SCROLL="<n>f|<n>ms"` (end a scrolling
capture by itself), `UNISIC_GPUI_EDITOR=<file>|WxH` (only an editor window, on a file or
on a generated picture), `UNISIC_GPUI_EDITOR_DRAW` (a script for it: the overlay's strokes
in image pixels plus `crop`, `turn`, `resize`, `insert`, `zoom`, `pan`, `undo`, `redo`,
`layout`, `save`, `saveas`, `copy`, `paste`, `pastetext`, `colors`, `hsv`, `alpha`, `key`,
`menu`, `quick`, `library`, `ocr`, `copytext`, `redact`, `review`, `upload`, `settle`, `wait`,
`close`, `back` and `state <file>`; the full
grammar is at the top of `crates/page-edit/src/editor/dev.rs`), `UNISIC_GPUI_EDITOR_QUIT=<ms>`
(quit that long after the script), `UNISIC_GPUI_DROP="<path>:<path>"` (a drop of those
files on the main window), `UNISIC_GPUI_DRAG="<path>:<path>"` (holds them over it without
dropping) and `UNISIC_GPUI_PASTE=1` (a Ctrl+V there),
`UNISIC_GPUI_MODELS=<folder>` (where the OCR models are, for a run from the build folder:
`crates/unisic-ocr/models`) and `ORT_DYLIB_PATH=<file>` (the ONNX Runtime library to load; a
missing file shows what the editor does without one),
`UNISIC_GPUI_PICTURES` and `UNISIC_GPUI_DATA` (point
captures and the history at other folders; recording keeps its temporary files under
`UNISIC_GPUI_DATA/cache`), `UNISIC_GPUI_SERVERS_EDIT=<server name or +>`
(open the Servers edit sheet), `UNISIC_GPUI_SERVERS_DO=test|cancel|save|chain|delete:<name>|import:<path>`
(what the Servers buttons do), `UNISIC_GPUI_SERVERS_DRAG=<name>:<slot>[:hold]` (drag a
server to a slot and drop it, or keep it in hand), `UNISIC_GPUI_UPLOAD_LOCAL` (refuse every upload that
does not go to this machine's loopback),
`UNISIC_GPUI_RECORD="gif|video:screen|region|window[:seconds[:source]]"`
(the Record page starts that recording when it opens; with `region`, set
`UNISIC_GPUI_REGION` too) and `UNISIC_GPUI_RECORD_WINDOW_PID=<pid>` (the window source
records that process's biggest window, not the active one).

A run with `UNISIC_GPUI_DATA` or `UNISIC_GPUI_PAGE` set stays off the desktop: no
instance socket, hotkeys or tray. `UNISIC_GPUI_SHELL=on|off|instance,hotkeys,tray` overrides
that, `UNISIC_GPUI_INSTANCE=<suffix>` gives a test run its own socket,
`UNISIC_GPUI_HOTKEYS=portal` forces the portal backend,
`UNISIC_GPUI_HOTKEY_RECORD="<action id>=<gpui keystroke>"` records a chord on the Hotkeys pane
(an empty keystroke leaves the recorder listening), `UNISIC_GPUI_DIALOG=system-check|welcome[:<step>]`
opens that dialog.

## License

GPLv3, as Unisic.

The sticker art in `crates/page-edit/assets/stickers` is Twemoji, CC BY 4.0 (its licence
and the Unicode data's are beside it); `resvg` draws it, `flate2` unpacks it and
`serde_json` reads its catalogue, all three already in the build. The OCR models in
`crates/unisic-ocr/models` are PaddleOCR's PP-OCRv6 tiny, Apache-2.0, converted to ONNX by
RapidOCR (see `NOTICE` there).
