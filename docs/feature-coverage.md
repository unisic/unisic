# Feature coverage: unisic-gpui against Unisic (Qt Quick)

This file compares every user-facing feature of the original Unisic (Qt Quick, C++) with this GPUI port, one table per subsystem. It is an audit, not a plan: nothing in the code was changed for it.

Compared trees:

- Original: `unisic` at `c08f761` (2026-12-06) and `unisic-kit` at `284c3ed` (2026-12-01).
- Port: this repository at `48c81d1` (2026-12-13).

## How to read the tables

- **Original** paths are relative to the `unisic` repository; paths starting with `unisic-kit/` are in the kit repository.
- **Port** paths are relative to this repository. "missing" in the Port column means no code was found.
- **Status** is one of `done`, `partial (reason)`, `missing` or `not applicable (reason)`. A setting that is stored and shown but read by no feature is `partial`, not `done`. A path the original has on Windows or X11 and the port lacks is `partial` or `missing`, never `not applicable`.
- **Test** names a `#[test]` or `#[gpui::test]` function with its file and line, `none`, or `manual: needs ...` where only a run on a real desktop can prove the row.
- The audit was done by reading code. No test was run and the app was not started, so a named test proves that the test exists and covers the row, not that it passes today.
- About 33 rows appear in two parts because two subsystems share them (the `--hotkey` ids in CLI and Hotkeys, the drawing tools in Editor and Overlay, the trash sound, the tray red dot, the replay clip opening in Trim). They are counted in both parts. CLI and Hotkeys disagree on three of them (`capture-scroll`, `edit-image`, `trim-video`): Hotkeys also counts the missing in-flight guard and the missing file filter, so both views are kept.

Sizes in the gap list: **S** is up to a day, **M** a few days, **L** a new subsystem or a week and more.

## Totals

| Part | Section | Rows | Done | Partial | Missing | Not applicable | Named test | Manual |
|---|---|---|---|---|---|---|---|---|
| CLI | Command line and batch modes | 126 | 94 | 0 | 4 | 28 | 83 | 9 |
| Pages A | Main window and the Capture and Edit pages | 71 | 62 | 6 | 1 | 2 | 25 | 19 |
| Pages B | Record and Clips pages | 87 | 82 | 4 | 0 | 1 | 22 | 23 |
| Settings A | Settings: General, Capture, Recording, Clips panes | 103 | 96 | 5 | 2 | 0 | 85 | 3 |
| Settings B | Settings: page chrome, Editor, After capture, Notifications, Appearance, Hotkeys panes, hidden settings | 156 | 152 | 4 | 0 | 0 | 112 | 16 |
| Editor | Editor and annotation tools | 131 | 126 | 4 | 0 | 1 | 112 | 9 |
| Overlay | Region overlay | 102 | 98 | 2 | 0 | 2 | 73 | 25 |
| Capture | Capture backends, modes and after-capture pipeline | 81 | 75 | 3 | 3 | 0 | 55 | 15 |
| Recording | Recording, GIF and instant replay | 142 | 130 | 3 | 7 | 2 | 82 | 43 |
| Trim | Trim window | 82 | 77 | 4 | 0 | 1 | 35 | 7 |
| History | History page, store and floating preview | 112 | 103 | 3 | 4 | 2 | 52 | 12 |
| Uploads | Uploads and Servers | 121 | 115 | 3 | 0 | 3 | 81 | 21 |
| Hotkeys | Global hotkeys | 82 | 73 | 4 | 2 | 3 | 43 | 27 |
| Notify | Capture card, notifications, toasts and sounds | 80 | 74 | 4 | 0 | 2 | 33 | 25 |
| Shell | Shell: tray, first run, updates, themes, languages, accessibility, settings files, diagnostics | 103 | 78 | 8 | 15 | 2 | 58 | 25 |
| Developer | Developer pane and smoke tests | 200 | 64 | 123 | 11 | 2 | 113 | 29 |
| **All parts** | | **1779** | **1499** | **180** | **49** | **51** | **1064** | **308** |

Of 1779 rows, 84% are done, 10% partial, 3% missing and 3% not applicable. 60% name a test and 17% need a manual run on a real desktop. The Developer part weighs on the partial count: 112 of its buttons are drawn disabled. Recounted on 2026-12-15 after the merges up to the Developer branch and scrolling capture on X11; each row was updated by the change that touched it.

## Prioritized gaps

Priority 1 is what a daily user of the original notices first. Each gap names the parts whose tables hold the rows.

### Priority 1: everyday features

| # | Gap | Size | Depends on | Parts |
|---|---|---|---|---|
| 1 | Recording and instant replay from hotkeys, tray and the command line: done. The actions go to `page_record::run` (`src/main.rs:767-771`); a bare `--gif` or `--record` is a launch (`src/cli.rs:150-160`), with `--output` it goes to `page_record::cli`. | S to M | none | CLI, Hotkeys, Recording, Developer |
| 2 | Instant replay Start and Save clip in Settings are drawn disabled. | S | A hook registered from `src/main.rs`, because page-record depends on page-settings (`crates/page-record/Cargo.toml:17`). | Settings A |
| 3 | Done: `captureDelayMs` is waited in milliseconds, with the toast countdown from 1 s (`crates/page-capture/src/lib.rs:376`). | S | None | Settings A, Capture |
| 4 | Pinned (starred) History entries are dropped at the 500 entry cap like any other. | S | None | History |
| 5 | Settings that are stored and shown but read by no feature. Read now: ask where to save, open after save, trash after upload, the per-hotkey task presets, upload format and auto-convert, strip metadata, do not disturb while capturing, capture on release, remember region, measure copy format, the overlay toolbar, icon size, mode badge and guides, hidden tools, clip upload, clip volumes and keystrokes (`crates/page-capture/src/after.rs:209`, `crates/page-capture/src/upload.rs:82`). Still unread: convert incoming (the editor's), the master notification switch, use system decoration. | S each | none | Settings A, Settings B, Editor |
| 6 | Done: captures are stamped once before save, copy, upload, History and the editor, `--output` included, by the code behind the Settings preview (`crates/page-capture/src/after.rs:224`). | S | None | Settings A, Capture |
| 7 | Controls drawn with no click handler. Done: Capture page Open image, Paste, the four "More ways" tiles (they send the hotkey actions, whose handlers are other parts'), "Manage" and "Open History"; the Edit page Share tiles and Manage; the hotkey "set one" link, which opens Settings at Hotkeys or at a search as the original (`crates/unisic-kit/src/kit.rs:1265-1280`). Left: Clips "All clip settings". | S together | None | Pages A, Pages B, Uploads, Hotkeys |
| 8 | Pixel loupe with wheel zoom and C to copy its colour (on by default in the original). | M | None: the overlay holds the frozen image. | Overlay |
| 9 | Region overlay keys: Ctrl+C capture and copy, Ctrl+A whole screen, Tab for the ruler, Esc deselects a mark first, double-click to capture (S each); W for the active window (M); recording pickers named as "Scrolling screenshot" (S). | S each, M for W | W needs the active window geometry from KWin or Win32. | Overlay |
| 10 | Editor memory: recent colours, quick stickers, style presets, skin tone and the tool options live in statics for one run; the two reset switches have nothing to reset. | S to M | None: the keys exist in `crates/unisic-settings/src/defs.rs`. | Editor, Settings B |
| 11 | Done (`crates/unisic-shell/src/sound.rs`): sound playback for capture, recording start and finish, trash, volume, preview and custom sounds. | M | One player module (pw-play, paplay, PlaySound) and the bundled cue files. | Notify, Settings B, Recording, History |
| 12 | Done: after a recording, a clip, a session or a trimmed copy, `session::finished` runs finishRecordingEntry (toast, sound, clipboard, external action, card, upload). | M | None | Recording, Trim, Notify |
| 13 | Done: `--help` and `--version` exit 0 with the original's help text (`src/cli.rs:12`), bash and zsh completions read it (`resources/completions/`), and the man page is `resources/unisic-gpui.1`. | S | Completions parse `--help`, so help text first. | CLI |

### Priority 2: features used less often

| # | Gap | Size | Depends on | Parts |
|---|---|---|---|---|
| 14 | Measure mode and OCR region (Read text): done, the region overlay with `Purpose::Measure` and `Purpose::Ocr` (`crates/page-capture/src/lib.rs:485-500`). | M each | none | Overlay, Capture, Hotkeys, CLI |
| 15 | Done: the last capture is kept as PNG bytes and the action copies it, "No capture to copy yet" before the first (`crates/page-capture/src/after.rs:147`). | S to M | Keep the last encoded capture in memory. | Capture, Hotkeys, CLI |
| 16 | History: Copy text (OCR) and Print are disabled. Editor Print goes straight to `lp` with no dialog. | M each, OCR S | Print dialog needs the print portal, which gpui does not expose. | History, Editor |
| 17 | Done: the external action runs on every capture as the original's runner (`crates/page-capture/src/action.rs:25`, `crates/unisic-after/src/action.rs`); a recording calls the same `page_capture::action::run`. | M | None | Capture, Settings B |
| 18 | Done (`crates/unisic-shell/src/notify.rs`): native desktop notifications (`org.freedesktop.Notifications`) and the tray red dot while recording, gone when the file starts encoding. | M and S | zbus is already a dependency. | Notify, Shell, Recording |
| 19 | Header search results: done (`src/search.rs`). The recording, upload and replay pills are done. | M | none | Pages A |
| 20 | Done: Clips page "Playing now", game card filter, recordings strip, unavailable state; game pictures from Heroic, Lutris, the desktop icon, SteamGridDB and Wikipedia; the API key field is masked. | M | none | Pages B, Recording, Settings A |
| 21 | Done: the trim preview plays the tracks at their gains, the icon buttons and the file name have hover tips, the preview pauses when the window loses focus. | M, S, S | none | Trim |
| 22 | Capture statistics (`unisic.stats`) and the Settings row. | M | The signing scheme of the original's `src/history/CaptureStats.cpp`. | History, Settings A, Shell |
| 23 | Done (`crates/unisic-log/src/crash.rs`, `crates/unisic-shell/src/dialogs.rs`): crash report on a fatal signal or a panic out of `main`, the previous run in diagnostics, the once-per-crash toast. | M | `crates/unisic-log` already writes the clean-exit line. | Shell |
| 24 | Editor background removal. | L | A model, its download and a runner (decision). | Editor, Settings B |
| 25 | Done: the editor is sized for the screen the compositor puts it on (KWin's active output, else the first) at that screen's scale, and on X11 for the monitor under the pointer, centred on it (`crates/page-edit/src/editor/mod.rs:31-55`, `unisic_capture::pointer_screen`); text typing takes an input method's preedit and commits (`crates/page-edit/src/editor/stage.rs:353`); the words being typed select with the mouse, Shift and Ctrl+A and copy, cut and paste the selection (`crates/unisic-tools/src/draw.rs:853-985`). | S | None | Editor |

### Priority 3: platforms and infrastructure

| # | Gap | Size | Depends on | Parts |
|---|---|---|---|---|
| 26 | Scrolling capture on GNOME and Windows. Done: X11 (`unisic_record::x11` stills, an XShape-cut override-redirect overlay, `crates/page-capture/src/scroll/shape.rs`). The ScreenCast portal path is wired but not run (its dialog needs a user) and needs a layer shell for the overlay, so GNOME has none; Windows DXGI has no still source. | M | Shared with the recording grabbers. | Capture, Overlay, Recording |
| 27 | X11: override-redirect helper for the card, frame and pill on GNOME and X11. Done: XGrabKey hotkeys (`crates/unisic-shell/src/hotkeys.rs:740-925`), the monitor under the pointer (`crates/unisic-capture/src/linux/x11.rs`), the recording grabber (`unisic_record::x11`). | M each | None: gpui is built with X11. | Hotkeys, Notify |
| 28 | Windows: recording (L), RegisterHotKey and Print Screen relay (M), tray and autostart (M), single instance and console signals (M), pointer in GDI captures (S). | S to L | Decision on Windows scope. | Recording, Hotkeys, Shell, CLI, Capture |
| 29 | Updater: automatic checks, channel, Check now, AppImage and package update, restart. | L | Decision on a release channel for the port. | Shell, Settings A |
| 30 | Translations: every string is an English literal; the original ships `i18n/unisic_{de,en,es,fr,it,pl,ru,zh_CN}.ts`. | L | Decision on the catalogue format and reuse of the `.ts` files. | Shell, Settings A |
| 31 | Done: Tesseract is an OCR engine with language packs and automatic script detection, loaded at run time (`crates/unisic-ocr/src/tesseract.rs`); PaddleOCR stays the default. | - | Decided: implement. | Settings A, Editor |
| 32 | Done for the kit and the shell (`tab_stop` in `crates/unisic-kit/src/anim.rs`, `crates/unisic-shell/src/dialogs.rs`): dialog roles and names, buttons and switches as tab stops, the focus ring; the Trim window and the overlay chips use the same `tab_stop` but were not checked. | M | None | Shell, Trim, Overlay |
| 33 | Portal robustness for hotkeys (retry, re-bind after a portal restart, host Registry). The recording's restore tokens are done (`crates/unisic-record/src/portal.rs`). | M | None | Hotkeys |

### Priority 4: developer tooling

| # | Gap | Size | Depends on | Parts |
|---|---|---|---|---|
| 34 | Developer pane: 112 buttons drawn disabled (`Run::Off`); the smoke test walks the original's 140 steps, but the 95 that need the app print "SKIP (needs the app)" until the app registers its probes (`Probes` in `crates/page-settings/src/dev.rs:446-451`). F8 is global through KGlobalAccel only. | S each, M to L overall | Many buttons and probes need their feature first. | Developer |

## Decisions for the user

1. **Default hotkeys.** The port ships every hotkey empty so it does not fight the original on the same desktop. Restore the original defaults (including Meta+Shift+I for Save clip), or keep them empty?
2. **Emergency stop.** Ctrl+Escape is left to the real Unisic (`crates/unisic-shell/src/lib.rs:112-114`). Bind it in the port once recording hotkeys work?
3. **Windows.** When are the Windows paths (recording, hotkeys, tray, single instance) in scope?
4. **Updater.** Does the port get its own release channel and self-update, or does it rely on packages?
5. **Translations.** Which catalogue format, and should the original's `.ts` files be reused?
6. **OCR engine.** Decided: implement Tesseract (done, row 31); PaddleOCR stays the default.
7. **Background removal.** Which model and runner, and is a model download acceptable?
8. **Behaviour the port changed on purpose or by accident:** a cancelled `--output` exits 3 (original 1, now matched); a fresh launch with a capture flag stays in the tray (original shows the window, now matched); GIFs are saved with captures, not in the video folder (now matched); closing the trim window during a save cancels it (original finishes; now matched); the card margin is measured to the visible card (now matched); hotkey groups are greyed instead of hidden (now matched). Keep or match the original, one by one.
9. **Floating History preview.** Decided: a layer-shell surface where the compositor has one (done, the gpui fork already makes them); keep-above for a plain window outside KWin needs a gpui change (History notes).
10. **Sounds.** Bundle the original's cue files?

## Not determined

- Whether `manual:` rows count as tested: no test drives a real compositor, portal or tray.
- Whether tests that skip without ffmpeg or ONNX Runtime ever run in CI; no test was run for this audit.
- Whether current kglobalacceld still sends `yourShortcutGotChanged`; if not, edits in the KDE shortcut settings never reach the port.
- Whether gpui pop-up windows are click-through and topmost on Windows and X11, and whether gpui's layer surface on COSMIC hits the disconnect the original avoids.
- Whether the original's Windows OCR path (`src/ocr/WindowsOcr.cpp`) matters for builds this port targets.
- Whether the editor's frameless edge resize matches the original (port zones at `crates/page-edit/src/editor/parts.rs:110`).
- Whether a running port instance picks up settings written by `--import-settings` (the original asks for a restart).
- The README says hotkey bindings live in `hotkeys.json` (line 114); the code keeps them in the settings file and takes `hotkeys.json` over once (`crates/unisic-shell/src/store.rs:81-110`).

## Command line and batch modes

Every command-line flag, batch mode, exit code and second-launch forwarding rule: original `src/main.cpp`, the CLI half of `src/AppContext.cpp` and the shell completions (paths relative to the `unisic` repo); port `src/main.rs`, `crates/unisic-shell/src/instance.rs`, `crates/page-record/src/cli.rs` and where they lead (paths relative to the worktree).

### Help, version and completion

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| `--help`: help on stdout, exit 0, before any UI starts | src/main.cpp:50-79, src/main.cpp:684-688 | src/main.rs:511-516 (before the batch modes, the recording CLI and the instance), src/cli.rs:12 | done | `help_and_version_answer_first_and_exit_0` (tests/cli.rs:12), `the_help_lists_every_option_the_parsers_know` (src/cli.rs:260) |
| `--version`: version on stdout, exit 0 | src/main.cpp:77, src/main.cpp:689-692 | src/main.rs:511-516 (`CARGO_PKG_VERSION`) | done | `help_and_version_answer_first_and_exit_0` (tests/cli.rs:12) |
| Help text: every option by section (Capture, Capture options, Other options) with its value name (NAME, SECONDS, PATH, FORMAT, ID) | src/main.cpp:52-78 | src/cli.rs:12-51 (the original's three sections, plus this port's recording-to-a-file options and --upload) | done | `the_help_lists_every_option_the_parsers_know` (src/cli.rs:260) |
| Bad arguments print the error and the help on stderr | src/main.cpp:716-732 | src/main.rs:517-520, src/cli.rs:95-148 | done | `a_bad_command_line_exits_2_with_the_help_on_stderr` (tests/cli.rs:22) |
| Bash completion read from `--help` (options, files for PATH, png/jpg/webp/gif for FORMAT), checked by its own test | resources/completions/unisic.bash:6-32, tests/bash-completion.sh:42-57, CMakeLists.txt:568-571, CMakeLists.txt:775-777 | resources/completions/unisic-gpui.bash, tests/bash-completion.sh, install path in README.md (Install) | done | `bash_completion_reads_the_help` (tests/cli.rs:36) |
| zsh completion read from `--help` | resources/completions/_unisic:1-19, CMakeLists.txt:572-573 | resources/completions/_unisic-gpui, install path in README.md (Install) | done | manual: `unisic-gpui --<Tab>` in zsh (not run: no zsh on the test machine) |
| Man page unisic(1) with options, examples, exit status | resources/unisic.1.in:1-200, CMakeLists.txt:564-567 | resources/unisic-gpui.1 (version checked against Cargo.toml by a test, as CMake configured it in the original), install path in README.md (Install) | done | `the_help_lists_every_option_the_parsers_know` (src/cli.rs:260) |

### Capture and start flags (no --output: a fresh launch or the running instance does it)

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| No arguments: open the main window | src/main.cpp:311, qml/Main.qml:18 | src/cli.rs:165, src/main.rs:645 | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:192) |
| `--fullscreen` | src/main.cpp:56, src/main.cpp:273, src/main.cpp:390, src/main.cpp:1083 | src/cli.rs:74-82, src/main.rs:736-773 | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:202) |
| `--region` | src/main.cpp:57, src/main.cpp:274, src/main.cpp:391, src/main.cpp:1084 | src/cli.rs:74-82, src/main.rs:736-773 | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:202) |
| `--scroll` | src/main.cpp:58, src/main.cpp:275, src/main.cpp:392, src/main.cpp:1085 | src/cli.rs:74-82, src/main.rs:736-773 | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:202) |
| `--window` | src/main.cpp:59, src/main.cpp:276, src/main.cpp:393, src/main.cpp:1086 | src/cli.rs:74-82, src/main.rs:736-773 | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:202) |
| `--monitor` (screen under the pointer) | src/main.cpp:60, src/main.cpp:278, src/main.cpp:395, src/main.cpp:1088, src/AppContext.cpp:1680-1688 | src/cli.rs:74-82, crates/page-capture/src/lib.rs:370 | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:192) |
| `--screen NAME` (one monitor by name) | src/main.cpp:61, src/main.cpp:280-282, src/main.cpp:396, src/main.cpp:1090-1091 | src/cli.rs:128-131, crates/unisic-shell/src/lib.rs:419-427 (`Shell::picked_monitor`), crates/page-capture/src/lib.rs:372-375 | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:192), `commands_cross_the_wire` (crates/unisic-shell/src/instance.rs:240) |
| `--screen`: a wrong name lists the connected monitors | src/AppContext.cpp:1695-1700 | crates/unisic-capture/src/linux/mod.rs:104-111, crates/unisic-capture/src/linux/mod.rs:130-134, crates/unisic-capture/src/windows.rs:114-121 | done | `one_screen_is_cut_from_the_workspace` (crates/unisic-capture/src/linux/mod.rs:304) |
| `--recapture` (last region again) | src/main.cpp:62, src/main.cpp:279, src/main.cpp:397, src/main.cpp:1089 | src/cli.rs:74-82, crates/page-capture/src/lib.rs:377, with --output crates/page-capture/src/lib.rs:417-425 | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:192), `output_takes_one_shot` (src/cli.rs:217) |
| `--measure` | src/main.cpp:63, src/main.cpp:277, src/main.cpp:394, src/main.cpp:1087 | src/cli.rs:64-82, crates/page-capture/src/lib.rs:485-500 (`shot_of`: the region overlay with `Purpose::Measure`); with --output crates/page-capture/src/lib.rs:563 (`cli_shot`), src/main.rs:621 | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:202), `output_takes_one_shot` (src/cli.rs:234) |
| `--gif` (record a selected region as a GIF in the app) | src/main.cpp:64, src/main.cpp:299, src/main.cpp:398, src/main.cpp:1092 | src/cli.rs:150-160 (a bare `--gif` or `--record` is a launch; with --output `records` hands it to page_record::cli, src/cli.rs:181), src/main.rs:767-771, crates/page-record/src/lib.rs:162-226 | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:202), `recordings_go_to_their_own_parser` (src/cli.rs:273), `cli` (crates/page-record/src/cli.rs:198) |
| `--tray-only`: start in the tray, no window | src/main.cpp:75, src/main.cpp:310, src/main.cpp:991-993 | src/cli.rs:165, src/main.rs:656-669 | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:192) |
| `--tray-only` with no tray host: window revealed after 30 s unless a tray appears | src/main.cpp:1104-1120 | src/main.rs:656-669 | done | manual: needs a tray host |
| Fresh launch with a capture flag or --hotkey: the window opens too, the action runs, the app stays as the instance | src/main.cpp:991-993, src/main.cpp:1074-1095, qml/Main.qml:18 | src/main.rs:648-655 (the window opens, the action runs 300 ms later through `unisic_shell::launch`) | done | manual: needs a desktop (a window and a capture) |
| Several capture flags at once | src/main.cpp:273-282 (first by a fixed order wins) | src/cli.rs:74-82, src/cli.rs:127-131 (cliCommand's order) | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:192) |

### --hotkey ID (one row per action id)

All rows: original `src/main.cpp:74`, `src/main.cpp:303-307`, `src/main.cpp:399`, `src/main.cpp:1093-1094` into the branch named; port parse at `crates/unisic-shell/src/instance.rs:41-45` into the handler named.

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Ids are the original's, so desktop shortcuts written for it work | src/AppContext.cpp:592-667 | crates/unisic-shell/src/lib.rs:163-183, crates/unisic-shell/src/lib.rs:185-187 | done | `action_ids_round_trip` (crates/unisic-shell/src/lib.rs:462) |
| `capture-fullscreen` (with the fullScreenTask preset and its server) | src/AppContext.cpp:607-615 | src/main.rs:748-762, crates/unisic-shell/src/lib.rs:425, crates/page-capture/src/lib.rs:79-89 | done | `a_hotkey_task_replaces_the_four_switches` (crates/unisic-after/src/options.rs:194) |
| `capture-region` (with the regionTask preset) | src/AppContext.cpp:616-620 | src/main.rs:748-762, crates/unisic-shell/src/lib.rs:425, crates/page-capture/src/lib.rs:79-89 | done | `a_hotkey_task_replaces_the_four_switches` (crates/unisic-after/src/options.rs:194) |
| `capture-scroll` | src/AppContext.cpp:621-623 | src/main.rs:565-579 | done | none |
| `capture-window` (with the windowTask preset) | src/AppContext.cpp:624-629 | src/main.rs:748-762, crates/unisic-shell/src/lib.rs:425, crates/page-capture/src/lib.rs:79-89 | done | `a_hotkey_task_replaces_the_four_switches` (crates/unisic-after/src/options.rs:194) |
| `ocr-region` | src/AppContext.cpp:630 | crates/page-capture/src/lib.rs:397, crates/page-capture/src/lib.rs:449, crates/page-capture/src/after.rs:41 | done | `read_text_takes_its_crop_and_the_others_go_on` (crates/page-capture/src/lib.rs:1153) |
| `copy-last` | src/AppContext.cpp:606 | src/main.rs:747, crates/page-capture/src/after.rs:179-195 (`copy_last`) | done | `copy_last_before_any_capture_says_so` (crates/page-capture/src/after.rs:358) |
| `measure` | src/AppContext.cpp:655-657 | crates/page-capture/src/lib.rs:396, src/main.rs:565 | done | none |
| `record-video` | src/AppContext.cpp:634-636 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| `record-gif` | src/AppContext.cpp:631-633 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| `record-screen` | src/AppContext.cpp:644-646 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| `gif-screen` | src/AppContext.cpp:647-649 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| `record-window` | src/AppContext.cpp:650-652 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| `pause-recording` | src/AppContext.cpp:653-654 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| `stop-recording` (emergency stop, recordings and replay ring) | src/AppContext.cpp:596-603 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168, crates/unisic-shell/src/lib.rs:389 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| `instant-replay` | src/AppContext.cpp:637-639 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| `replay-toggle` | src/AppContext.cpp:640-643 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| `edit-image` | src/AppContext.cpp:659 | src/main.rs:583 (one Open dialog for images and videos) | done | none |
| `trim-video` | src/AppContext.cpp:660 | src/main.rs:583 (one Open dialog for images and videos) | done | none |
| `upload-file` | src/AppContext.cpp:661 | src/main.rs:584 | done | none |
| `upload-clipboard` | src/AppContext.cpp:662 | src/main.rs:585 | done | none |
| `qr-clipboard` | src/AppContext.cpp:663 | src/main.rs:586 | done | none |
| `smoke-test` (dev builds) | src/AppContext.cpp:664-666 | refused at crates/unisic-shell/src/instance.rs:43; the port's smoke test is F8 (src/main.rs:295-297) | missing | none |

### One-shot capture to a file or stdout

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| `--output PATH`: capture, write PATH, exit when written, failed or cancelled with the reason on stderr (cliCaptureFinished) | src/main.cpp:68, src/main.cpp:1060-1082, src/AppContext.h:904-909, src/AppContext.cpp:1175-1191, src/AppContext.cpp:4023-4034, src/AppContext.cpp:4210-4211 | src/main.rs:383-402, crates/page-capture/src/lib.rs:417-450 (`cli_shot`: `--delay` or captureDelayMs, then the shot), crates/page-capture/src/after.rs:160-172 | done | `output_takes_one_shot` (src/cli.rs:217) |
| `--output` with fullscreen, region, scroll, window, monitor, screen | src/main.cpp:743-761 | src/cli.rs:74-82, src/cli.rs:149-155 | done | `output_takes_one_shot` (src/cli.rs:217) |
| PATH's image suffix decides the format; a path without one gets --format's | src/AppContext.cpp:4071-4079 | crates/unisic-after/src/save.rs:187-196 | done | `exact_save_keeps_the_name_it_was_given` (crates/unisic-after/src/save.rs:437) |
| Existing file replaced, never renamed; a JPEG that would lose alpha fails instead of going elsewhere | src/AppContext.cpp:4080-4085 | crates/unisic-after/src/save.rs:181-189 | done | `exact_save_keeps_the_name_it_was_given` (crates/unisic-after/src/save.rs:295) |
| CLI shot leaves clipboard, history, editor, upload, notification, stats, external action and the %i% counter alone (setNextCaptureOutput) | src/AppContext.cpp:1163-1173, src/AppContext.cpp:4119-4137, src/AppContext.cpp:4203 | crates/page-capture/src/after.rs:160-172 (writes the file or stdout, nothing else) | done | manual: needs a capture on a desktop |
| `--output -`: image bytes on stdout, main window hidden (cliCaptureReady) | src/main.cpp:68, src/main.cpp:294-295, src/main.cpp:992-993, src/main.cpp:1043-1059, src/AppContext.h:903, src/AppContext.cpp:4190-4194 | crates/page-capture/src/after.rs:308-330 (encoded in --format, written to stdout); no window opens | done | `output_takes_one_shot` (src/cli.rs:234), manual: `unisic-gpui --fullscreen --output - \| file -` |
| `--format png` (default) | src/main.cpp:69, src/main.cpp:260-265 | src/cli.rs:140-148 | done | `output_takes_one_shot` (src/cli.rs:217) |
| `--format jpg` (and `jpeg`) | src/main.cpp:262 | src/cli.rs:140-148 | done | `output_takes_one_shot` (src/cli.rs:217) |
| `--format webp` | src/main.cpp:773 | src/cli.rs:140-148 | done | `bad_arguments_get_the_original_messages` (src/cli.rs:228) |
| `--format gif` and a `.gif` PATH (still GIF) | src/main.cpp:774, src/AppContext.cpp:4078 | src/cli.rs:146, crates/unisic-after/src/save.rs:133 (a still GIF through ffmpeg, as FfmpegUtil::encodeStillGif) | done | `output_takes_one_shot` (src/cli.rs:234), `exact_save_keeps_the_name_it_was_given` (crates/unisic-after/src/save.rs:437) |
| `--delay SECONDS`: 0 to 60 s for this one capture, never saved, cleared when the capture is refused (setNextCaptureDelayMs) | src/main.cpp:67, src/main.cpp:225-246, src/main.cpp:1075-1076, src/AppContext.cpp:1156-1161, src/AppContext.cpp:1183, src/AppContext.cpp:1195-1197 | src/cli.rs:120-126, crates/unisic-shell/src/lib.rs:419-427 (`Shell::next_delay_ms`), crates/page-capture/src/lib.rs:384-387 (taken by the capture, a refused one too) | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:192), `bad_arguments_get_the_original_messages` (src/cli.rs:228), `commands_cross_the_wire` (crates/unisic-shell/src/instance.rs:240), `the_delay_is_milliseconds_and_a_countdown_rounds_up` (crates/page-capture/src/lib.rs:1127) |
| `--option=value` form (`--output=`, `--format=`, `--delay=`, `--screen=`) | src/main.cpp:84-91, src/main.cpp:108-111, src/main.cpp:248-258 | src/cli.rs:70-71, src/cli.rs:84-91 | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:192), `output_takes_one_shot` (src/cli.rs:217) |

### Batch modes

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| `--export-settings PATH` | src/main.cpp:72, src/main.cpp:869-877, src/AppContext.cpp:6504-6555 | src/main.rs:722, crates/unisic-upload/src/lib.rs:531-533, crates/unisic-settings/src/lib.rs:367-387 | done | `settings_cli_exports_and_imports_the_servers_too` (crates/unisic-upload/src/tests.rs:156), `export_carries_defaults_and_import_takes_them_back` (crates/unisic-settings/src/tests.rs:168); manual: scratch `UNISIC_GPUI_DATA`, the file held the seven servers, mode 600 |
| `--import-settings PATH` | src/main.cpp:73, src/main.cpp:878-886, src/AppContext.cpp:6557-6613 | src/main.rs:722, crates/unisic-upload/src/lib.rs:534-547, crates/unisic-settings/src/lib.rs:389-430, crates/unisic-upload/src/lib.rs:477-489 (replaceAllDestinations: the file's list, its active server on top, the built-ins added back) | done | `export_carries_defaults_and_import_takes_them_back` (crates/unisic-settings/src/tests.rs:168), `a_settings_import_replaces_the_servers` (crates/unisic-upload/src/tests.rs:142), `settings_cli_exports_and_imports_the_servers_too` (crates/unisic-upload/src/tests.rs:156) |
| Batch modes run headless and never touch the running instance | src/main.cpp:858-892 | src/main.rs:593-611 (all before the handshake at src/main.rs:667) | done | `settings_cli_answers_before_any_store_is_touched` (crates/unisic-upload/src/tests.rs:151) |
| `--upload FILE`: upload to the active server, link on stdout, exit 0 or 1 | none | src/main.rs:597-603, src/main.rs:360-385 | not applicable (port-only addition) | none |
| `--gif --output PATH`: record a GIF to a file and exit | none (the original's `--gif` records inside the app) | src/main.rs:521-525, src/cli.rs:170-173, crates/page-record/src/cli.rs:20-117 | not applicable (port-only addition) | `cli` (crates/page-record/src/cli.rs:182) |
| `--record --output PATH.mp4/.webm`: record a video to a file and exit | none | crates/page-record/src/cli.rs:21-28, crates/page-record/src/cli.rs:105, crates/page-record/src/cli.rs:111-114 | not applicable (port-only addition) | `cli` (crates/page-record/src/cli.rs:182) |
| Recording target `--fullscreen`, `--window`, `--region` | none | crates/page-record/src/cli.rs:37-39, crates/page-record/src/cli.rs:100-102 | not applicable (port-only addition) | `cli` (crates/page-record/src/cli.rs:182) |
| `--area x,y,w,h` (recording rectangle without a picker) | none | crates/page-record/src/cli.rs:40-48 | not applicable (port-only addition) | `cli` (crates/page-record/src/cli.rs:182) |
| `--screen NAME` for a recording | none | crates/page-record/src/cli.rs:53-56 | not applicable (port-only addition) | none |
| `--duration SECONDS` | none | crates/page-record/src/cli.rs:73-81, crates/page-record/src/cli.rs:109, crates/page-record/src/cli.rs:113 | not applicable (port-only addition) | `cli` (crates/page-record/src/cli.rs:182) |
| `--fps N` | none | crates/page-record/src/cli.rs:73-81, crates/page-record/src/cli.rs:107, crates/page-record/src/cli.rs:112 | not applicable (port-only addition) | `cli` (crates/page-record/src/cli.rs:182) |
| `--quality N` (0..2 GIF, 0..100 video) | none | crates/page-record/src/cli.rs:73-81, crates/page-record/src/cli.rs:107, crates/page-record/src/cli.rs:112 | not applicable (port-only addition) | `cli` (crates/page-record/src/cli.rs:182) |
| `--cursor` | none | crates/page-record/src/cli.rs:57-60 | not applicable (port-only addition) | `cli` (crates/page-record/src/cli.rs:182) |
| `--highlight` (pointer halo and click ripples) | none | crates/page-record/src/cli.rs:61-64 | not applicable (port-only addition) | none |
| `--keys` (keystroke overlay) | none | crates/page-record/src/cli.rs:65-68 | not applicable (port-only addition) | none |
| `--countdown SECONDS` | none | crates/page-record/src/cli.rs:69-72 | not applicable (port-only addition) | none |
| `--audio system,mic,app=NAME,tracks` | none | crates/page-record/src/cli.rs:82-92 | not applicable (port-only addition) | none |
| `--source auto, kwin-cast, kwin-shot, portal` | none | crates/page-record/src/cli.rs:93-97, crates/unisic-record/src/source.rs:102-110 | not applicable (port-only addition) | `cli` (crates/page-record/src/cli.rs:182) |
| Recording summary line on stdout (size, frames, fps, dropped, bytes) | none | crates/page-record/src/cli.rs:127-145 | not applicable (port-only addition) | none |
| Ctrl+C or SIGTERM ends a CLI recording with a finished file | none | crates/page-record/src/cli.rs:121, crates/page-record/src/cli.rs:154-168 | not applicable (port-only addition) | none |

### Exit codes

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| 0 after `--help` or `--version` | src/main.cpp:684-692 | src/main.rs:511-516 | done | `help_and_version_answer_first_and_exit_0` (tests/cli.rs:12) |
| 2: unknown option | src/main.cpp:716-722 | src/cli.rs:96-103, src/main.rs:517-520 | done | `bad_arguments_get_the_original_messages` (src/cli.rs:228), `a_bad_command_line_exits_2_with_the_help_on_stderr` (tests/cli.rs:22) |
| 2: stray positional argument | src/main.cpp:117-130, src/main.cpp:728-732 | src/cli.rs:110-118 | done | `bad_arguments_get_the_original_messages` (src/cli.rs:228) |
| 2: option without its value | src/main.cpp:95-115, src/main.cpp:723-727 | src/cli.rs:104-109 | done | `bad_arguments_get_the_original_messages` (src/cli.rs:228) |
| 2: `--delay` not whole seconds 0 to 60 | src/main.cpp:737-742 | src/cli.rs:120-126 | done | `bad_arguments_get_the_original_messages` (src/cli.rs:228), `a_bad_command_line_exits_2_with_the_help_on_stderr` (tests/cli.rs:22) |
| 2: `--delay` without a capture flag | src/main.cpp:743-755 | src/cli.rs:132-135 | done | `bad_arguments_get_the_original_messages` (src/cli.rs:228) |
| 2: `--output` without a capture flag | src/main.cpp:756-761 | src/cli.rs:136-139 | done | `bad_arguments_get_the_original_messages` (src/cli.rs:228) |
| 2: `--format` without `--output` | src/main.cpp:762-771 | src/cli.rs:141-145 | done | `bad_arguments_get_the_original_messages` (src/cli.rs:228), `a_bad_command_line_exits_2_with_the_help_on_stderr` (tests/cli.rs:22) |
| 2: `--format` not png, jpg, webp or gif | src/main.cpp:772-778 | src/cli.rs:146-148 | done | `bad_arguments_get_the_original_messages` (src/cli.rs:228) |
| 2: settings batch mode without a path | src/main.cpp:873-876, src/main.cpp:879-882 | crates/unisic-upload/src/lib.rs:526-529 | done | `settings_cli_answers_before_any_store_is_touched` (crates/unisic-upload/src/tests.rs:151) |
| 1: settings batch mode failed, reason on stderr | src/main.cpp:887-890 | crates/unisic-upload/src/lib.rs:549-554 | done | `settings_cli_answers_before_any_store_is_touched` (crates/unisic-upload/src/tests.rs:151) |
| 0: settings batch mode done | src/main.cpp:891 | crates/unisic-upload/src/lib.rs:550 | done | manual: scratch export and import both exited 0 |
| 0: command handed to the running instance | src/main.cpp:901-902 | crates/unisic-shell/src/instance.rs:147-150, src/main.rs:668 | done | none |
| 0 or 1: `--output` capture written or failed | src/main.cpp:1067-1072 | src/main.rs:383-402 | done | manual: needs a capture on a desktop |
| Cancelled `--output` selection | src/AppContext.cpp:1537, src/AppContext.cpp:1189-1190, src/main.cpp:1067-1072 (exit 1, "Capture canceled") | src/main.rs:391 ("Capture canceled" on stderr, exit 1) | done | manual: Escape on the overlay of `unisic-gpui --region --output a.png` |
| 1: QML root object failed to load | src/main.cpp:1018-1022 | none | not applicable (the port has no QML) | none |
| 2: unknown `--hotkey` id | none (the original ignores it, src/AppContext.cpp:592-667) | src/cli.rs:159-163 | not applicable (port-only addition) | `bad_arguments_get_the_original_messages` (src/cli.rs:228) |
| 1: the running instance does not know the forwarded command | none | crates/unisic-shell/src/instance.rs:147, crates/unisic-shell/src/instance.rs:177 | not applicable (port-only addition) | none |
| 0, 1, 3: recording saved, failed, cancelled | none | crates/page-record/src/cli.rs:126-151 | not applicable (port-only addition) | none |

### Single instance and forwarding

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| One instance per user, socket named after the UID only | src/main.cpp:197-220, src/main.cpp:894 | crates/unisic-shell/src/instance.rs:89-104 | done | none |
| Dev build has its own socket, runs beside the stable one | src/main.cpp:215-216 | crates/unisic-shell/src/instance.rs:151-166 (`app.unisic.UnisicGpuiDev.<uid>` for a debug build), crates/unisic-shell/src/lib.rs:244-251 (dev variables skip the socket) | done | `a_debug_build_has_a_socket_of_its_own` (crates/unisic-shell/src/instance.rs:330) |
| Start lock serializes near-simultaneous launches | src/main.cpp:475-485 | crates/unisic-shell/src/instance.rs:128-139 | done | none |
| Stale socket from a crash removed | src/main.cpp:507-510 | crates/unisic-shell/src/instance.rs:152-153 | done | none |
| A peer that took the name meanwhile gets the command, no duplicate start | src/main.cpp:487-505, src/main.cpp:512-520 | crates/unisic-shell/src/instance.rs:154-161 | done | none |
| Socket removed on quit | src/main.cpp:915-918 | crates/unisic-shell/src/instance.rs:106-114, src/main.rs:666-670 | done | none |
| Windows single instance (named pipe) | src/main.cpp:209-211 (QLocalServer on Windows) | crates/unisic-shell/src/instance.rs:183-188 (none: a second launch opens a second window) | missing | none |
| A forwarding launch leaves the running instance's log file alone | src/main.cpp:920-924 | crates/unisic-shell/src/lib.rs:345-346 (log installed only in the window process) | done | none |
| No flags: the running instance raises its window ("show") | src/main.cpp:311, src/main.cpp:401 | crates/unisic-shell/src/instance.rs:43-47, crates/unisic-shell/src/instance.rs:88-92, src/main.rs:645 | done | `commands_cross_the_wire` (crates/unisic-shell/src/instance.rs:240) |
| `--tray-only`: the running instance does nothing ("tray") | src/main.cpp:310, src/main.cpp:400 | crates/unisic-shell/src/instance.rs:43-47, crates/unisic-shell/src/instance.rs:88-92 | done | `commands_cross_the_wire` (crates/unisic-shell/src/instance.rs:240) |
| Capture flags forwarded: the running instance captures (fullscreen, region, scroll, window, monitor, recapture) | src/main.cpp:270-297, src/main.cpp:390-397, src/main.cpp:996-1016 | src/cli.rs:74-82, crates/unisic-shell/src/instance.rs:43-87, crates/unisic-shell/src/lib.rs:393, src/main.rs:736-773 | done | `commands_cross_the_wire` (crates/unisic-shell/src/instance.rs:306) |
| `--measure` forwarded | src/main.cpp:394 | crosses the wire (crates/unisic-shell/src/instance.rs:43-87), then crates/page-capture/src/lib.rs:498 (`Purpose::Measure`) | done | `commands_cross_the_wire` (crates/unisic-shell/src/instance.rs:306) |
| `--gif` forwarded | src/main.cpp:398 | crosses the wire as `run record-gif`, then src/main.rs:767-771 (page_record::run) | done | `commands_cross_the_wire` (crates/unisic-shell/src/instance.rs:306) |
| `--screen NAME` forwarded (name in base64 on the wire) | src/main.cpp:280-282, src/main.cpp:340-342, src/main.cpp:396 | crates/unisic-shell/src/instance.rs:43-87 (`name=` last on the line, so a name with spaces arrives whole; no base64) | done | `commands_cross_the_wire` (crates/unisic-shell/src/instance.rs:240) |
| `--delay` forwarded (delay in ms, bounded) | src/main.cpp:283-286, src/main.cpp:328-332, src/main.cpp:367-368 | crates/unisic-shell/src/instance.rs:43-87 (`delay=<ms>`, refused above 60000) | done | `commands_cross_the_wire` (crates/unisic-shell/src/instance.rs:240) |
| `--hotkey ID` forwarded | src/main.cpp:303-307, src/main.cpp:399 | crates/unisic-shell/src/instance.rs:43-87 (`hotkey <id>`) | done | `commands_cross_the_wire` (crates/unisic-shell/src/instance.rs:240) |
| `--output PATH` handed to the running instance, which answers OK or ERR (busy: "Another capture is already active") once written | src/main.cpp:287-296, src/main.cpp:356-389, src/main.cpp:406-453, src/main.cpp:896-900 | not forwarded: the launch captures itself (src/main.rs:675-684) and answers with its exit code; first it asks the running instance `busy?` (crates/unisic-shell/src/instance.rs:111-143) and, while a capture or region pick is in flight there (crates/page-capture/src/lib.rs:228-231), exits 1 with "Another capture is already active" | done (a capture started in the running instance while the launch's own is open is not refused, since the two run in separate processes) | `a_launch_asking_is_told_whether_a_capture_is_in_flight` (crates/unisic-shell/src/instance.rs:298) |
| `--output -` handed over: the running instance sends the bytes back | src/main.cpp:294-295, src/main.cpp:370-380, src/main.cpp:442-452 | not forwarded: the launch writes the bytes itself (crates/page-capture/src/after.rs:160-172), after the same `busy?` question (src/main.rs:677) | done | `a_launch_asking_is_told_whether_a_capture_is_in_flight` (crates/unisic-shell/src/instance.rs:298) |
| A forwarded action is dropped while a shortcut recorder listens | src/AppContext.cpp:604-605 | crates/unisic-shell/src/lib.rs:391-392 (only `--hotkey`, the emergency stop excepted, as dispatchHotkey) | done | none |

### Signals and other start paths

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| SIGINT, SIGTERM, SIGHUP quit through the app (settings flushed, socket removed) | src/main.cpp:157-194, src/main.cpp:914 | crates/unisic-shell/src/instance.rs:190-213, src/main.rs:614 | done | none |
| The log's quit reason names the signal | src/main.cpp:177-186 | crates/unisic-shell/src/instance.rs:280-302 (`SIGNAL` kept by the signal thread, `quit_reason`), crates/unisic-shell/src/lib.rs:353 ("signal 15 (SIGTERM)" or "quit") | done | `the_quit_reason_names_the_signal` (crates/unisic-shell/src/instance.rs:322) |
| Windows Ctrl+C, Ctrl+Break and console close quit cleanly | src/main.cpp:131-155 | crates/unisic-shell/src/instance.rs:215-216 (no-op) | missing | none |
| A launch hands its flags to a staged newer build | src/main.cpp:779, src/update/StagedUpdate.cpp:30-74 | missing | missing | none |
| Internal helper modes `--record-border-helper`, `--notification-helper`, `--osd-helper` | src/main.cpp:701-715 | none | not applicable (helper processes the app spawns itself; their features belong to other parts) | none |
| `UNISIC_GPUI_PAGE=<page>`: first page of the window | none | src/main.rs:700-709 | not applicable (port-only addition) | none |
| `UNISIC_GPUI_SCROLL_PAGE`: only the self-scrolling test page | none | src/main.rs:633-642 | not applicable (port-only addition) | none |
| `UNISIC_GPUI_SCROLL_LOOK`: only the scroll overlay in a given state | none | src/main.rs:643-652, crates/page-capture/src/scroll.rs:717 | not applicable (port-only addition) | none |
| `UNISIC_GPUI_EDITOR`: only an editor window | none | src/main.rs:653-664, crates/page-edit/src/editor/dev.rs:44 | not applicable (port-only addition) | none |
| `UNISIC_GPUI_SHELL`: socket, hotkeys and tray on or off | none | crates/unisic-shell/src/lib.rs:244-251 | not applicable (port-only addition) | none |
| `UNISIC_GPUI_INSTANCE`: socket name suffix for test runs | none | crates/unisic-shell/src/instance.rs:96-99 | not applicable (port-only addition) | none |

### Notes

- **`--help`, `--version`, help text (missing, S):** two early checks before the settings batch mode in `src/main.rs:594`, and a help text in the original's layout (option, value name in capitals, description), which the completions need.
- **Shell completions and man page (missing, S):** copy `unisic.bash` and `_unisic` once `--help` exists (they parse it), plus a man page; packaging decides where they install. The port has no install step yet, so a user decision is needed on shipping.
- **Hotkey and forwarded actions without a handler (missing, M to L):** `src/main.rs:585` drops copy-last, every recording action, pause, stop and instant replay; the recording session exists in `crates/page-record/src/session.rs:139`, so recording verbs are M.
- **Per-hotkey task presets (done):** a `--hotkey capture-*` run carries the action to `options_for` (`crates/page-capture/src/lib.rs:79`), which takes the task's four switches and its server, as `taskFromId`.
- **`--delay` and its forwarding (missing, S):** parse 0..60 s, a one-shot override in `page_capture::headless` and the Capture page, carried on the wire as `run <id> delay=<ms>`.
- **`--screen NAME` without --output and its forwarding (missing, S):** `Command` needs a variant with the name; `Shell::picked_monitor` and `Action::CaptureMonitor` already capture a named screen.
- **`--recapture` with --output, `--format gif`, `--option=value` (missing or partial, S each):** parser additions in `parse_cli`; GIF needs a still GIF encoder in `crates/unisic-after/src/save.rs`.
- **`--output -` (missing, S):** encode and write to stdout in the in-process one-shot; no socket protocol needed while --output stays in-process.
- **`--output` side effects (partial, S):** drop `unisic_history::record` from `save_cli` and apply `captureDelayMs` to match the original, or keep them and decide it is intended.
- **Cancelled --output exits 3 (partial, S):** a user decision: the port's 3 is more useful than the original's 1, but scripts written for the original expect 1 and a message.
- **Settings export and import without destinations (partial, S to M):** needs `unisic-upload` to read and replace `destinations.json` from the batch mode; the settings crate deliberately leaves them out.
- **Fresh launch with a capture flag stays in the tray (partial, S):** a user decision; the original shows the window.
- **Windows single instance and console signals (missing, M):** named pipe plus mutex, and `SetConsoleCtrlHandler`; marked as a shortcut in `crates/unisic-shell/src/instance.rs:183`.
- **Staged update redirect (missing, M):** belongs with the updater port; nothing stages builds yet.
- **Dev build socket (partial, S):** key the socket name on `cfg!(debug_assertions)` if a debug build must run beside an installed release.
- **Undetermined:** whether a running port instance picks up a file written by `--import-settings` (the original asks for a restart, `src/main.cpp:885`); the original's environment variables in the man page (`UNISIC_LOG`, `UNISIC_HOTKEY_BACKEND`, `UNISIC_RECORD_BORDER`) are left to the logging, hotkeys and recording parts; the original's own `tests/bash-completion.sh` was read, not run.

## Main window and the Capture and Edit pages

The main window (`qml/Main.qml`, `qml/components/HeaderSearch.qml`), the Capture page (`qml/pages/CapturePage.qml`) and the Edit page (`qml/pages/EditPage.qml`), with the AppContext actions their controls call. Original paths are relative to the `unisic` repo root, port paths to the worktree root. Window keys, close to tray, the version chip and first run are in the Shell part; toasts (drawn by `src/main.rs:328`) are in the Notifications part; the capture pipeline is in the Capture part.

### Main window

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Window 1060x700, minimum 880x560, title "Unisic" | qml/Main.qml:11-19 | src/main.rs:509-519 | done | none |
| Rail: Capture, Record, Clips, Edit, divider, History, Servers, Settings at the bottom | qml/Main.qml:649-708 | src/main.rs:59-102, src/pages.rs:20-45 | done | none |
| Only the shown page is loaded; a switch builds it anew | qml/Main.qml:862-868 | src/main.rs:51-57, src/pages.rs:50-58 | done | none |
| Frameless title bar: drag past 6 px moves, double click maximizes | qml/Main.qml:262-280 | src/main.rs:161-183 | done | manual: needs real pointer |
| Resize edges of the frameless window | qml/Main.qml:1187 | src/main.rs:232-240, src/main.rs:329-340 | done | manual: needs the compositor |
| Minimize, maximize, close buttons | qml/Main.qml:622-646 | src/main.rs:140-148, src/main.rs:307-311 | done (hidden with useSystemDecoration on, or when the compositor refuses client decorations; manual: verified hidden under virtual KWin) | manual: needs the compositor |
| Window shortcuts Ctrl+1 to Ctrl+7, Ctrl+comma, Ctrl+W, Ctrl+Q, Ctrl+/ | qml/Main.qml:158-176 | src/main.rs:765-776 | done | `a_close_hides_or_waits_and_ctrl_q_never_leaves_work_behind` (src/main.rs:865) |
| Header search field, 440x30, Ctrl K cap, narrower (to 160) to stay clear of the pills | qml/Main.qml:437-446, qml/components/HeaderSearch.qml:26 | crates/unisic-kit/src/input.rs:694-700, src/main.rs:275, src/main.rs:329-360 | done | `a_save_takes_the_activity_pill_before_an_upload` (src/main.rs:956) |
| Ctrl+K focuses the search | qml/Main.qml:169 | src/main.rs:407-409, src/main.rs:734 | done | none |
| Escape leaves and clears the search | qml/components/HeaderSearch.qml:30, qml/components/HeaderSearch.qml:245 | crates/unisic-kit/src/input.rs:807, crates/unisic-kit/src/input.rs:893-899 | done | none |
| Search results: six actions, pages, Settings tabs, "Search settings for", four captures; arrows and Enter run one | qml/components/HeaderSearch.qml:36-108, qml/components/HeaderSearch.qml:245-249, qml/components/HeaderSearch.qml:278-370 | src/search.rs:54-117 (matches, captures, run, open), src/main.rs:79-186 (the flyout under the field, Up/Down/Return at :116, closing with words is a cancel at :100 via :572-578) | done | `actions_then_panes_then_the_settings_search` (src/search.rs:182), `four_captures_at_most_found_by_file_name_or_link` (src/search.rs:200); manual: Up/Down/Return and a press elsewhere need real input (drawn in the headless KWin with UNISIC_GPUI_FOCUS=search UNISIC_GPUI_TYPE=rec) |
| Recording pill: elapsed time, pause, stop | qml/Main.qml:459-535 | src/main.rs:224-246, src/main.rs:273-301, src/main.rs:627-639 | done | manual: start a recording; the pill shows from the share dialog on with a blinking dot, "(paused)" and a steady dot while paused, and goes while the file is written |
| Saving or Uploading pill with progress | qml/Main.qml:538-580, src/AppContext.cpp:2061-2076, src/upload/UploadManager.cpp:859-869 | src/main.rs:248-256, src/main.rs:303-318, crates/page-record/src/saves.rs, crates/unisic-upload/src/curl.rs:52-91 | done (the upload bar averages the transfers' fractions, the original weighs them by bytes; a recording's encode and a clip report no fraction, so they show "Saving…" without a bar) | `a_save_takes_the_activity_pill_before_an_upload` (src/main.rs:883), `the_bar_shows_the_save_furthest_from_done` (crates/page-record/src/saves.rs:48), `the_header_pill_reads_the_uploads_under_way` (crates/unisic-upload/src/tests.rs:601) |
| Instant Replay pill with stop | qml/Main.qml:585-620 | src/main.rs:320-329 | done | manual: start instant replay; the Clips pill with a steady dot shows, its stop ends the ring |
| Version chip opens the release notes | qml/Main.qml:323-362 | src/main.rs:256-272 (`CARGO_PKG_VERSION`; a click, or Tab then Enter or Space, shows the release notes and marks them seen, as the Settings version row; "What's new" tip with the build number and date) | done | `the_notes_stay_unseen_until_this_version_is_marked` (crates/unisic-shell/src/notes.rs:398); manual: click the chip |
| Drop a file: overlay says where it goes, a still opens in the editor, a recording in trim | qml/Main.qml:1011-1017, qml/Main.qml:1082-1085, src/AppContext.cpp:4473 | src/main.rs:283-289, crates/page-edit/src/open.rs:142-154, crates/page-edit/src/open.rs:209-260 | done | `a_drop_opens_its_first_file_and_says_where_the_rest_went` (crates/page-edit/src/open.rs:361), `the_overlay_promises_what_the_first_openable_name_says` (crates/page-edit/src/open.rs:388) |
| Browser drag of an http link: "only files from this computer" toast | src/AppContext.cpp:4481-4491 | crates/page-edit/src/open.rs:142, src/main.rs:288-289 | partial (gpui hands over local paths only, so the toast never shows) | none |
| Ctrl+V opens a clipboard image or file in the editor unless a text field takes it | qml/Main.qml:161-167, src/AppContext.cpp:4555 | src/main.rs:419-422, crates/page-edit/src/open.rs:155-178 | done | `a_focused_field_takes_ctrl_v_and_the_window_never_hears_it` (crates/unisic-kit/src/input.rs:1081), the field's half; manual: an image or file on the real clipboard opens in the editor |
| Drop and Ctrl+V stand down while a dialog is up or a page drags out | qml/Main.qml:108-120, qml/Main.qml:903 | src/main.rs:79-90 (`page_modal`: History's confirmations, the Servers edit sheet, a Settings row's help; crates/page-history/src/lib.rs:156, crates/page-servers/src/lib.rs:75, crates/page-settings/src/lib.rs:564), src/main.rs:409, src/main.rs:425 (the router only while no shell or page dialog is up); a drag out of History comes back as the app's own drag (the gpui fork's `restore_platform_drag`), never as an `ExternalPaths` drop | done (the Settings background-model delete confirmation does not exist in the port; the .sxcu picker is the system's file dialog) | manual: History's Clear all confirmation up, Ctrl+V and a dropped file open nothing |
| Pages open Settings at a tab with a search query | qml/Main.qml:62 | crates/unisic-kit/src/kit.rs:1112-1119 (`open_settings`), crates/page-settings/src/lib.rs:601-618 (`open_at`, on creation and while open); callers: crates/page-edit/src/lib.rs:97, the kit's set one link, src/search.rs | done | `a_link_from_another_page_opens_a_pane_or_a_search` (crates/page-settings/src/lib.rs:4080), `set_one_opens_settings_and_never_starts_the_tile` (crates/unisic-kit/src/kit.rs) |

### Capture page

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Title and one-line subtitle | qml/pages/CapturePage.qml:95-100 | crates/page-capture/src/lib.rs:522-529 | done | none |
| Open image button (file dialog, then the editor) | qml/pages/CapturePage.qml:113-126, src/AppContext.cpp:4411 | crates/page-capture/src/lib.rs:617, crates/page-edit/src/open.rs:186 | partial (the click opens the editor's dialog, which has no title, image filter or start folder: gpui's PathPromptOptions takes none) | manual: needs the file portal |
| Paste button (Ctrl V cap) | qml/pages/CapturePage.qml:115-126, src/AppContext.cpp:4555 | crates/page-capture/src/lib.rs:618-622, crates/page-edit/src/open.rs:155 | done | manual: needs a real clipboard |
| Screenshot tiles: Full screen, Region, Window, Scrolling | qml/pages/CapturePage.qml:213-233 | crates/page-capture/src/lib.rs:544-565, src/main.rs:565-579 | done | manual: needs the compositor |
| Full screen subtitle follows fullscreenScope | qml/pages/CapturePage.qml:213 | crates/page-capture/src/lib.rs:539-543 | done | none |
| Scrolling tile greyed until the desktop is known to scroll-capture | none (always enabled) | crates/page-capture/src/lib.rs:551-552 | not applicable (port-only addition) | none |
| Hotkey caps on the tiles | qml/components/SourceTile.qml:117, qml/components/ActionTile.qml:81 | crates/unisic-kit/src/kit.rs:1244-1245, crates/unisic-kit/src/kit.rs:1166-1172 | done | `a_tile_shows_the_first_binding_key_by_key` (crates/unisic-kit/src/settings.rs:196) |
| "No hotkey yet, set one" opens Settings at Hotkeys | qml/pages/CapturePage.qml:227, qml/components/SourceTile.qml:128 | crates/unisic-kit/src/kit.rs:1265-1280, crates/unisic-kit/src/kit.rs:1102-1119, crates/page-settings/src/lib.rs:601-620 | done | `set_one_opens_settings_and_never_starts_the_tile` (crates/unisic-kit/src/kit.rs:1600), `a_link_from_another_page_opens_a_pane_or_a_search` (crates/page-settings/src/lib.rs:4080) |
| More ways: Copy text, Measure, Record GIF, Record video, live subtitles | qml/pages/CapturePage.qml:259-285, src/AppContext.cpp:1785, src/AppContext.cpp:1497, src/AppContext.cpp:1841, src/AppContext.cpp:1880 | crates/page-capture/src/lib.rs:795-816 | partial (each tile sends its hotkey's action through unisic_shell::dispatch: Copy text and Measure open their overlays, Record GIF and Record video pick a region and record; no live subtitles tile, and a tile pressed while a recording runs stops it as the hotkey does, where the original's tile does nothing) | none |
| Recent strip of real captures, grid fit to the room left | qml/pages/CapturePage.qml:291-299 | crates/page-capture/src/lib.rs:599-616 | done | `recent_grid_follows_gridview` (crates/unisic-kit/src/kit.rs:1651) |
| Recent empty text "Your captures will show up here." | qml/pages/CapturePage.qml:298 | crates/page-capture/src/lib.rs:667-680, crates/unisic-kit/src/kit.rs:1521-1528 (the strip's empty text while the history is empty) | done | manual: screenshot of the Capture page on an empty history (/tmp/pc-shot/empty.png, virtual KWin) |
| Recent tile click: still to the preview window, recording to the system player | qml/components/RecentStrip.qml:156-160, src/AppContext.cpp:5117, src/AppContext.cpp:6360 | crates/page-capture/src/lib.rs:570-572 (`open_recent`), crates/page-capture/src/lib.rs:669, crates/page-capture/src/lib.rs:685-690 (an upload that kept no file opens nothing, as `enabled: filePath !== ""`) | done | manual: click a still and a recording tile |
| Recent "Uploaded" badge | qml/components/RecentStrip.qml:148-150 | crates/page-edit/src/lib.rs:33-62 (`recent_item`, shared; also the link or "(not saved)" as the name of an entry without a file) | done | `an_upload_is_badged_and_one_that_kept_no_file_opens_nothing` (crates/page-edit/src/lib.rs:416) |
| Recent "Open History" link | qml/components/RecentStrip.qml:79-80, qml/pages/CapturePage.qml:299 | crates/page-capture/src/lib.rs:685-696, crates/unisic-kit/src/kit.rs:1102-1108 | done | none |
| After capture: five numbered steps with switches (save, copy, upload, copy link, open editor) | qml/pages/CapturePage.qml:331-420 | crates/page-capture/src/lib.rs:460-470, crates/page-capture/src/lib.rs:619-690 | done | none |
| Copy link step nested under Upload, dim while Upload is off | qml/pages/CapturePage.qml:374-375, qml/pages/CapturePage.qml:392-393 | crates/page-capture/src/lib.rs:633, crates/page-capture/src/lib.rs:645-652, crates/page-capture/src/lib.rs:658 | done | none |
| Save step shows the save folder, elided in the middle | qml/pages/CapturePage.qml:365-366 | crates/page-capture/src/lib.rs:622, crates/page-capture/src/lib.rs:627, crates/page-capture/src/lib.rs:643 | done | none |
| Delay: Off, 3 s, 5 s, 10 s (Off keeps up to the 200 ms default) | qml/pages/CapturePage.qml:476-510 | crates/page-capture/src/lib.rs:716-733 | done | none |
| Include mouse cursor switch, off where the backend cannot draw it | qml/pages/CapturePage.qml:512-520 | crates/page-capture/src/lib.rs:278-292 (asked off the UI thread per visit), crates/page-capture/src/lib.rs:891-901, crates/unisic-capture/src/linux/mod.rs:99-118 (the first backend of the full-screen chain draws the pointer unless it is the portal; a dev build keeps the switch on, as App.devBuild) | done | `the_status_line_names_the_first_backend_and_whether_it_draws_the_pointer` (crates/unisic-capture/src/linux/mod.rs:288) |
| Repeat last region row with its size, dim while there is none | qml/pages/CapturePage.qml:526-584, src/AppContext.cpp:1706 | crates/page-capture/src/lib.rs:708-714, crates/page-capture/src/lib.rs:744-771 | done | `a_region_is_cropped_in_the_screens_logical_pixels` (crates/page-capture/src/lib.rs:1133) |
| Upload to: Manage link to the Servers page | qml/pages/CapturePage.qml:616-619 | crates/page-capture/src/lib.rs:923 | done | none |
| Upload to: server combo over the real servers, "No server yet" with a hint | qml/pages/CapturePage.qml:625-690, qml/pages/CapturePage.qml:370-372 | crates/page-capture/src/lib.rs:244-252 (`servers`, the Servers page's store, read per visit), crates/page-capture/src/lib.rs:290-300 (`pick_server`: the pick moves to the top and becomes `activeDestination`, as UploadManager::moveActiveToTop), crates/page-capture/src/lib.rs:763, crates/page-capture/src/lib.rs:911-973 (face, curl kind, inert while the list is empty) | done | `chain_and_store` (crates/unisic-upload/src/tests.rs:137, set_active); manual: Capture page with a scratch data folder lists the built-in servers with the top one ticked, and after moving uguu.se to the top the face and the After capture step name it (/tmp/pc-shot/servers.png, /tmp/pc-shot/servers2.png, virtual KWin, UNISIC_GPUI_OPEN=destination) |
| Status line: session and backends of the next capture | qml/pages/CapturePage.qml:706-773 | crates/page-capture/src/lib.rs:996-1040, crates/unisic-capture/src/linux/mod.rs:99-118 (CaptureManager::backendName's words, wlr-screencopy where the original names grim), crates/unisic-shell/src/dialogs.rs:166 (recordingAvailable: the ScreenCast portal; the port has no XShm, so the second word is PipeWire) | done | `the_status_line_names_the_first_backend_and_whether_it_draws_the_pointer` (crates/unisic-capture/src/linux/mod.rs:288); manual: "Screenshots only on Wayland", "KWin ScreenShot2" in a virtual KWin with no portal (/tmp/pc-shot/status.png) |
| Compact layout below 760 px high or when four tiles do not fit | qml/pages/CapturePage.qml:28 | crates/page-capture/src/lib.rs:660-666, crates/page-capture/src/lib.rs:765-777, crates/unisic-kit/src/kit.rs:936 (`main_column_at`), and the compact flag on the tiles, inspector sections, step rows and status line | done | manual: the 1060x700 window is compact (/tmp/pc-shot/status.png), a 1500x950 one roomy with one-line subtitles and wider gaps (/tmp/pc-shot/roomy.png) |

### Edit page

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Title and subtitle | qml/pages/EditPage.qml:73-78 | crates/page-edit/src/lib.rs:211-213 | done | none |
| Paste button opens the clipboard image in the editor | qml/pages/EditPage.qml:92-95, src/AppContext.cpp:4555 | crates/page-edit/src/lib.rs:216-219, crates/page-edit/src/open.rs:155-178 | done | none |
| Edit an image tile: dialog for images, then the editor | qml/pages/EditPage.qml:121-126, src/AppContext.cpp:4411 | crates/page-edit/src/lib.rs:234, crates/page-edit/src/open.rs:180-205 | partial (bare dialog: no title, filter or start folder) | none |
| Trim a video tile: dialog for recordings, then the trim window | qml/pages/EditPage.qml:132-137, src/AppContext.cpp:4411 | crates/page-edit/src/lib.rs:235-236, crates/page-edit/src/open.rs:180-205 | partial (the same bare dialog as Edit an image) | none |
| "No hotkey yet, set one" on the Open tiles opens the Settings search | qml/pages/EditPage.qml:125, qml/pages/EditPage.qml:136 | crates/page-edit/src/lib.rs:179-181, crates/page-edit/src/lib.rs:234-236, crates/unisic-kit/src/kit.rs:1265-1280 | done | `set_one_opens_settings_and_never_starts_the_tile` (crates/unisic-kit/src/kit.rs:1600), `a_link_from_another_page_opens_a_pane_or_a_search` (crates/page-settings/src/lib.rs:4080) |
| Share tiles: Upload a file, Upload clipboard, QR code (rest in the Uploads part) | qml/pages/EditPage.qml:164-185 | crates/page-edit/src/lib.rs:179-183, src/main.rs:765-767 | done | manual: needs the file portal and a real clipboard |
| Compact layout below 760 px high or when two tiles do not fit | qml/pages/EditPage.qml:34 | crates/page-edit/src/lib.rs:162-164 | done | none |
| Recent strip opens a still in the editor, a recording in trim | qml/pages/EditPage.qml:191-201, src/AppContext.cpp:4446 | crates/page-edit/src/lib.rs:247-261, crates/page-edit/src/open.rs:95 | done | `the_router_goes_by_the_name_and_says_why_not` (crates/page-edit/src/open.rs:330) |
| Recent "Open History" link | qml/pages/EditPage.qml:201 | crates/page-edit/src/lib.rs:259 | done | none |
| Recent "Uploaded" badge | qml/components/RecentStrip.qml:148-150 | crates/page-edit/src/lib.rs:33-62 | done | `an_upload_is_badged_and_one_that_kept_no_file_opens_nothing` (crates/page-edit/src/lib.rs:416) |
| Editor defaults: Manage opens Settings at Editor | qml/pages/EditPage.qml:237-247 | crates/page-edit/src/lib.rs:94-98 | done | `a_link_from_another_page_opens_a_pane_or_a_search` (crates/page-settings/src/lib.rs:4080) |
| Layout combo: Panels, Top bar, Bottom bar, Floating | qml/pages/EditPage.qml:255-263 | crates/page-edit/src/lib.rs:16-17, crates/page-edit/src/lib.rs:106-113, crates/page-edit/src/editor/window.rs:55 | done | none |
| Stroke color: the theme's first five swatches | qml/pages/EditPage.qml:269-283 | crates/page-edit/src/lib.rs:66-70, crates/page-edit/src/lib.rs:114-124 | done | none |
| Stroke width and Text size value combos (preset or typed) | qml/pages/EditPage.qml:290-312 | crates/page-edit/src/lib.rs:18-23, crates/page-edit/src/lib.rs:125-126 | done | `value_combo_takes_a_preset_and_a_typed_number` (crates/unisic-kit/src/combo.rs:641) |
| Always start with the default colors, default tool options | qml/pages/EditPage.qml:318-334 | crates/page-edit/src/lib.rs:127-138, crates/unisic-tools/src/memory.rs:88-105 | done | `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| Good to know text | qml/pages/EditPage.qml:348-353 | crates/page-edit/src/lib.rs:143-145 | done | none |
| Install qt6-qtmultimedia note without video playback | qml/pages/EditPage.qml:362-363 | crates/page-edit/src/lib.rs:13, crates/page-edit/src/lib.rs:147-151 | not applicable (the port has no Qt Multimedia; the note sits behind a constant `true`) | none |

### AppContext actions behind these pages (wired or not)

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| captureFullScreen, captureRegion, captureWindow, captureScroll | src/AppContext.cpp:1446, src/AppContext.cpp:1492, src/AppContext.cpp:1806, src/AppContext.cpp:1502 | crates/page-capture/src/lib.rs:224-230, crates/page-capture/src/lib.rs:365-373, src/main.rs:565-579 | done | none |
| recaptureLastRegion | src/AppContext.cpp:1706 | crates/page-capture/src/lib.rs:762 | done | none |
| captureRegionOcr, captureMeasure | src/AppContext.cpp:1785, src/AppContext.cpp:1497 | crates/page-capture/src/lib.rs:394-397, crates/page-capture/src/lib.rs:449, crates/page-capture/src/after.rs:41 | done | `read_text_takes_its_crop_and_the_others_go_on` (crates/page-capture/src/lib.rs:1153) |
| startGifRegion, startVideoRegion from the Capture tiles | src/AppContext.cpp:1841, src/AppContext.cpp:1880 | crates/page-capture/src/lib.rs:795-816 (the tiles send RecordGif and RecordVideo), crates/page-record/src/lib.rs:162-226 | done | none |
| openFileForEditing | src/AppContext.cpp:4411 | crates/page-edit/src/open.rs:186, src/main.rs:583 | partial (one bare dialog for both kinds) | none |
| pasteFromClipboard | src/AppContext.cpp:4555 | crates/page-edit/src/open.rs:155 | done | none |
| openPath (router: still to editor, recording to trim) | src/AppContext.cpp:4446 | crates/page-edit/src/open.rs:95 | done | `the_router_goes_by_the_name_and_says_why_not` (crates/page-edit/src/open.rs:330) |
| openDroppedUrls | src/AppContext.cpp:4473 | crates/page-edit/src/open.rs:142 | done | `a_drop_opens_its_first_file_and_says_where_the_rest_went` (crates/page-edit/src/open.rs:361) |
| openImageData: a drop that carries image bytes, not a file | src/AppContext.cpp:4541, qml/Main.qml:1026-1036 | missing (gpui drops hand over paths only) | missing | none |
| previewFromHistory, openFile from a Capture Recent tile | src/AppContext.cpp:5117, src/AppContext.cpp:6360 | crates/page-capture/src/lib.rs:719 (`open_recent`: preview window or system player), also the header search's capture rows (src/search.rs:108-117) | done | manual: click a still and a recording tile |

### Notes

- **Dead controls (done):** Capture's Open image and Paste (`crates/page-capture/src/lib.rs:617-622`), the four More ways tiles (`:658-673`, they send the hotkey actions), "Manage" (`:861`), "Open History" (`:685-696`), the Edit page's Share tiles (`crates/page-edit/src/lib.rs:167-180`) and Manage (`:94-98`), and the kit's "set one" link, which stops the click there so the tile under it starts nothing (`crates/unisic-kit/src/kit.rs:1265-1280`). Settings opens at a pane or a search through `kit::open_settings` (`crates/unisic-kit/src/kit.rs:1110-1119`), Main.qml's openSettingsAt.
- **Header search results (done):** `src/search.rs` lists six actions at most, every matching Settings pane, the "Search settings for" row and four captures; the flyout under the field (`src/main.rs:140`) picks with Up and Down and runs with Return, and Settings opens at a pane or a query through `kit::open_settings`.
- **Capture page placeholders (done):** the Recent strip, the server list, the status line, the compact and roomy geometry and the cursor switch's state all come from the app now.
- **Recent strip (done):** Capture's tiles open a still in the preview window and a recording in the system player (`page_capture::open_recent`), Edit's open to edit; both pages badge an upload. The kit's global opener (`set_recent_open`) now serves only `recent_strip` (Record and Clips pages), so the Record page's own row stays with that page.
- **Open dialog (partial, S, blocked on gpui):** `PathPromptOptions` takes no title, filter or start folder, so Edit an image and Trim a video share one bare dialog.
- **Drops (partial, blocked on gpui):** only local paths arrive, so image bytes from a browser and the "only files from this computer" toast are out of reach; drop and Ctrl+V ignore page dialogs and drags out.
- **Ctrl+V in a text field (determined):** gpui runs a key's bindings before any key-down listener and a handled action stops the event, so a focused field's `PasteText` takes Ctrl+V and the window's `on_key_down` (`src/main.rs:419-422`) never hears it; `a_focused_field_takes_ctrl_v_and_the_window_never_hears_it` (crates/unisic-kit/src/input.rs) holds it. The "set one" link stops its click (`set_one_opens_settings_and_never_starts_the_tile`). The Edit page's Share tiles now send the same actions as their hotkeys (`src/main.rs:502-504`).

## Record and Clips pages

The Record page (`qml/pages/RecordPage.qml`) and the Clips page (`qml/pages/ClipsPage.qml`) with the components they use and the AppContext actions behind their controls. Original paths are relative to the `unisic` repo root, port paths to the worktree root. The recording and replay pipelines themselves, the trim window and the Settings page belong to other parts: rows here say whether a control is drawn, stored and wired.

### Record page: header and mode

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Title follows the mode ("Screen recording" / "GIF recording") | qml/pages/RecordPage.qml:90-93 | crates/page-record/src/lib.rs:273 | done | none |
| Video / GIF switch, kept in recordPageMode across navigation and restarts | qml/pages/RecordPage.qml:15-19, qml/pages/RecordPage.qml:124-135, src/Settings.h:832 | crates/page-record/src/lib.rs:252-253, crates/page-record/src/lib.rs:284-298 | done | none |
| Hint line naming the tiles that start a recording, per mode | qml/pages/RecordPage.qml:107-112 | crates/page-record/src/lib.rs:385-393 | done | manual: a desktop without a ScreenCast portal shows the unavailable line in red (seen in a virtual KWin with no portal) |
| Recording unavailable (no ScreenCast backend): red explanation, tiles and replay disabled | qml/pages/RecordPage.qml:28, qml/pages/RecordPage.qml:113-114, qml/pages/RecordPage.qml:253 | crates/page-record/src/lib.rs:36-47 (the probe at start, optimistic until it answers), crates/page-record/src/lib.rs:94-101, crates/page-record/src/lib.rs:365-366, crates/page-record/src/lib.rs:494-512 | done | manual: run where no ScreenCast portal answers; the line is red, the source tiles and Start replay are disabled |
| Result line of the last recording (saved name or error) | none (port-only) | crates/page-record/src/lib.rs:197-221, crates/page-record/src/lib.rs:274-276 | not applicable (port-only addition) | none |

### Record page: sources

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Screen tile: GIF mode runs startGifFullScreen, Video mode startVideoScreen | qml/pages/RecordPage.qml:158-170 | crates/page-record/src/lib.rs:303-314, crates/page-record/src/lib.rs:349-350, crates/page-record/src/lib.rs:188-198 | done | manual: needs the portal |
| Region tile: region picker, then startGifRegion / startVideoRegion | qml/pages/RecordPage.qml:171-183 | crates/page-record/src/lib.rs:315-326, crates/page-record/src/session.rs:202-226 | done | manual: needs real pointer |
| Window tile: Video only, disabled in GIF mode with "GIF has no single-window source" | qml/pages/RecordPage.qml:184-201 | crates/page-record/src/lib.rs:327-339 | done | manual: needs the compositor |
| Window tile disabled with "this desktop has no window picker" (X11 backend) | qml/pages/RecordPage.qml:194, qml/pages/RecordPage.qml:197-198 | crates/page-record/src/lib.rs:441-452 (follows the portal probe) | done | manual: with no ScreenCast portal the tile reads "Unavailable: this desktop has no window picker" and is disabled |
| Tiles stay in place, disabled while a recording runs or is saved | qml/pages/RecordPage.qml:28, qml/pages/RecordPage.qml:144-148, qml/pages/RecordPage.qml:166 | crates/page-record/src/lib.rs:255, crates/page-record/src/lib.rs:312, crates/page-record/src/lib.rs:324, crates/page-record/src/lib.rs:337 | done | none |
| Subtitle follows the mode | qml/pages/RecordPage.qml:163-164, qml/pages/RecordPage.qml:176-177, qml/pages/RecordPage.qml:193-195 | crates/page-record/src/lib.rs:308, crates/page-record/src/lib.rs:320, crates/page-record/src/lib.rs:332 | done | none |
| Hotkey caps per mode (hotkeyGifScreen / hotkeyRecordScreen, hotkeyGif / hotkeyRecord, hotkeyRecordWindow) | qml/pages/RecordPage.qml:165, qml/pages/RecordPage.qml:179, qml/pages/RecordPage.qml:196 | crates/page-record/src/lib.rs:309, crates/page-record/src/lib.rs:321, crates/page-record/src/lib.rs:334 | done | `a_tile_shows_the_first_binding_key_by_key` (crates/unisic-kit/src/settings.rs:196) |
| "No hotkey yet, set one" link opens Settings at that hotkey | qml/pages/RecordPage.qml:167-168, qml/pages/RecordPage.qml:181, qml/components/SourceTile.qml:124-147 | crates/unisic-kit/src/kit.rs:1265-1280, crates/page-record/src/lib.rs:311, crates/page-record/src/lib.rs:324, crates/page-record/src/lib.rs:338 | done | `set_one_opens_settings_and_never_starts_the_tile` (crates/unisic-kit/src/kit.rs:1600) |
| Recording tile art (TileArt with the rec dot) | qml/pages/RecordPage.qml:545-547 | crates/page-record/src/lib.rs:343 | done | none |
| Keyboard: Tab focus, Space / Enter activate a source or action tile | qml/components/SourceTile.qml:152-155, qml/components/ActionTile.qml:92-95 | crates/unisic-kit/src/kit.rs:1214-1224 (`interactive` makes every enabled tile a `tab_stop`, crates/unisic-kit/src/anim.rs:208) | done | `tab_reaches_the_tiles_and_enter_or_space_presses_them` (crates/unisic-kit/src/kit.rs:1714) |

### Record page: while recording

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Pause / Resume tile (togglePauseRecording), enabled only while a recording can pause | qml/pages/RecordPage.qml:219-229 | crates/page-record/src/lib.rs:376, crates/page-record/src/lib.rs:393, crates/page-record/src/session.rs:129-135 | done | manual: needs the portal |
| Pause tile shows hotkeyPauseRecording | qml/pages/RecordPage.qml:227 | crates/page-record/src/lib.rs:376 | done | none |
| Status under Pause: Not recording / Recording / Paused | qml/pages/RecordPage.qml:224-225 | crates/page-record/src/lib.rs:362-369 (adds the clock, "Starting in N" and "Saving the file") | done | none |
| Countdown before a recording (recordCountdownSec, at most 10 s; none for the replay ring) | src/AppContext.cpp:2367-2375 | crates/page-record/src/session.rs:240-261, crates/page-record/src/lib.rs:365 | done | manual: needs the portal |
| Stop tile (stopRecording), "Save the file", enabled while recording | qml/pages/RecordPage.qml:230-239 | crates/page-record/src/lib.rs:377, crates/page-record/src/lib.rs:394, crates/page-record/src/session.rs:123-127 | done | manual: needs the portal |
| Replay tile: Start replay, then Save replay, in both modes; never locked by a recording | qml/pages/RecordPage.qml:240-255 | crates/page-record/src/lib.rs:378-387, crates/page-record/src/lib.rs:395 | done | manual: needs the portal |
| Replay tile subtitle "Last N s, always a video", N capped by the running ring | qml/pages/RecordPage.qml:249-250 | crates/page-record/src/lib.rs:384, crates/page-record/src/replay.rs:37-41 | done | none |
| Replay tile shows hotkeyInstantReplay; accessible note "always saves a video" | qml/pages/RecordPage.qml:251-252 | crates/page-record/src/lib.rs:517-531 | done | none |

### Record page: video and GIF options

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Option groups swap whole by mode, heading "Video options" / "GIF options" | qml/pages/RecordPage.qml:283-301, qml/pages/RecordPage.qml:372-375 | crates/page-record/src/lib.rs:425-427 | done | none |
| Format MP4 / WebM (videoFormat) | qml/pages/RecordPage.qml:306-317 | crates/page-record/src/lib.rs:442-455, crates/page-record/src/lib.rs:130 | done | none |
| Video frame rate 15 / 30 / 45 / 60, a stored rate lights the nearest | qml/pages/RecordPage.qml:33-46, qml/pages/RecordPage.qml:318-336 | crates/page-record/src/lib.rs:238-244, crates/page-record/src/lib.rs:454-457 | done | `options_are_read_by_their_number_and_their_word` (crates/unisic-kit/src/settings.rs:205) |
| Video quality percent, presets plus custom, with its help line | qml/pages/RecordPage.qml:337-355 | crates/page-record/src/lib.rs:458-463, crates/page-record/src/lib.rs:131 | done | none |
| Video maximum duration, presets plus custom, "0 = unlimited" tooltip | qml/pages/RecordPage.qml:356-369 | crates/page-record/src/lib.rs:612, crates/page-record/src/lib.rs:152, crates/unisic-kit/src/combo.rs:227-231 (tip shown while the list is shut, also the accessible description) | done | none |
| GIF frame rate 15 / 30 / 45 / 60 | qml/pages/RecordPage.qml:377-395 | crates/page-record/src/lib.rs:428-431, crates/page-record/src/lib.rs:126 | done | `options_are_read_by_their_number_and_their_word` (crates/unisic-kit/src/settings.rs:205) |
| GIF quality list Fast / small, Balanced, Best (gifQuality) | qml/pages/RecordPage.qml:396-408 | crates/page-record/src/lib.rs:432-434, crates/page-record/src/lib.rs:127 | done | none |
| GIF maximum duration, presets plus custom, "0 = unlimited" tooltip | qml/pages/RecordPage.qml:409-424 | crates/page-record/src/lib.rs:583, crates/page-record/src/lib.rs:150, crates/unisic-kit/src/combo.rs:227-231 | done | none |
| Include mouse cursor, one switch for both modes (includeCursor) | qml/pages/RecordPage.qml:427-438 | crates/page-record/src/lib.rs:470-471, crates/page-record/src/lib.rs:133 | done | none |
| Cursor halo, click ripple, keystrokes: not on this page in either app (Settings), passed to the recorder | src/Settings.h:445-454 | crates/page-record/src/lib.rs:134-138 | done | none |

### Record page: audio and replay (UAppAudioPicker)

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Record system audio (recordSystemAudio) | qml/pages/RecordPage.qml:459-467 | crates/page-record/src/lib.rs:511, crates/page-record/src/lib.rs:141 | done | manual: needs real audio |
| Record microphone (recordMicrophone) | qml/pages/RecordPage.qml:468-476 | crates/page-record/src/lib.rs:512, crates/page-record/src/lib.rs:142 | done | manual: needs real audio |
| Application audio only: a chip per playing app, any number ticked, stored by app in recordAppAudioApps | qml/pages/RecordPage.qml:477-495, qml/components/UAppAudioPicker.qml:8-11, qml/components/UAppAudioPicker.qml:36-44 | crates/page-record/src/lib.rs:494-509, crates/page-record/src/lib.rs:144 | done | `reads_the_graph_like_pwdump` (crates/unisic-record/src/audio.rs:279) |
| App list refreshes every 3 s, only while the picker shows (Video mode) | qml/components/UAppAudioPicker.qml:13-16, qml/components/UAppAudioPicker.qml:65-71 | crates/page-record/src/lib.rs:163-185 | done | none |
| Chips never reorder or vanish; a quiet app is dimmed, "Not playing audio right now" | qml/components/UAppAudioPicker.qml:46-57, qml/components/UAppAudioPicker.qml:82-83 | crates/page-record/src/lib.rs:541-556, crates/page-record/src/lib.rs:500 | done | `app_chips_keep_their_place` (crates/page-record/src/lib.rs:585) |
| Seen list forgotten when the picker is hidden | qml/components/UAppAudioPicker.qml:59 | crates/page-record/src/lib.rs:362-375 (`picker_shows`, from the draw at crates/page-record/src/lib.rs:405; shown again it asks at once, crates/page-record/src/lib.rs:713) | done | `a_hidden_picker_forgets_its_apps_and_asks_again_when_shown` (crates/page-record/src/lib.rs:803) |
| A ticked app not seen yet still gets a chip to untick | qml/components/UAppAudioPicker.qml:25-34 | crates/page-record/src/lib.rs:483-487 | done | none |
| "App (N streams)" label | qml/components/UAppAudioPicker.qml:79-80 | crates/page-record/src/lib.rs:497 | done | none |
| App icon on its chip | qml/components/UAppAudioPicker.qml:78 | crates/page-record/src/lib.rs:788-812 (13 px before the text), crates/page-record/src/lib.rs:738 (each name read once off the UI thread by `icon_png`, crates/unisic-record/src/art.rs:369), crates/page-record/src/lib.rs:678 | partial (a theme name is looked up in hicolor and pixmaps only, not the desktop's own icon theme; a monochrome icon is not tinted) | `each_app_icon_is_read_once` (crates/page-record/src/lib.rs:865) |
| Empty text: nothing playing / needs pw-dump and pw-record / needs Windows 10 2004 | qml/components/UAppAudioPicker.qml:88-99 | crates/page-record/src/lib.rs:488-493 | partial (no Windows WASAPI text) | none |
| Separate audio tracks, with its help line | qml/pages/RecordPage.qml:496-507 | crates/page-record/src/lib.rs:514-520, crates/page-record/src/lib.rs:145 | done | `plans_the_tracks` (crates/unisic-record/src/audio.rs:288) |
| Replay length 10 s to 3600 s (instantReplaySeconds) | qml/pages/RecordPage.qml:508-518 | crates/page-record/src/lib.rs:521-525, crates/page-record/src/lib.rs:147 | done | none |
| GIF mode: "Good to know" with four tips instead of audio | qml/pages/RecordPage.qml:450, qml/pages/RecordPage.qml:521-541 | crates/page-record/src/lib.rs:95-100, crates/page-record/src/lib.rs:473-481 | done | none |

### Record page: recent recordings

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Recent strip, newest first, as many whole rows as fit | qml/pages/RecordPage.qml:259-269, qml/components/RecentStrip.qml:84-124 | crates/page-record/src/lib.rs:411-421, crates/unisic-kit/src/kit.rs:1355-1371 | done | `recent_grid_follows_gridview` (crates/unisic-kit/src/kit.rs:1651) |
| One category per mode: recordings without replay clips in Video, GIFs in GIF | qml/pages/RecordPage.qml:48-55, src/history/HistoryFilterModel.cpp:117-118 | crates/page-record/src/lib.rs:520 (`Entry::category`) | done | `replay_is_its_own_category` (crates/unisic-history/src/filter.rs) |
| Empty text per mode | qml/pages/RecordPage.qml:266-267 | crates/page-record/src/lib.rs:415 | done | none |
| Tile: thumbnail or icon, GIF / MP4 badge, file name, age and size | qml/components/RecentStrip.qml:129-245 | crates/page-capture/src/lib.rs:481-498, crates/unisic-kit/src/kit.rs:1393-1475 | done | none |
| "2 min ago" lines refresh every minute while the page shows | qml/components/RecentStrip.qml:36-43 | crates/unisic-kit/src/kit.rs:1454-1465 (`minute_redraw`, one 60 s timer per page, dropped with it), held by crates/page-record/src/lib.rs:171, crates/page-capture/src/lib.rs:218 and crates/page-clips/src/lib.rs:34 | done | `the_recent_ages_redraw_once_a_minute` (crates/unisic-kit/src/kit.rs:1749) |
| Click a recording opens it in the default player (openFile) | qml/components/RecentStrip.qml:156-161, src/AppContext.cpp:6360-6363 | crates/page-record/src/lib.rs:521-523, crates/page-record/src/lib.rs:540-543 | done | manual: click a tile on the Record page; the system player opens it |
| "Open History" link | qml/components/RecentStrip.qml:75-81, qml/pages/RecordPage.qml:268 | crates/page-record/src/lib.rs:103-108, crates/page-record/src/lib.rs:542 | done | manual: the link opens the History page |

### Clips page: header and instant replay tiles

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Title "Clips" and the lede for off / running / running with a longer length pending | qml/pages/ClipsPage.qml:89-106, qml/pages/ClipsPage.qml:239-248 | crates/page-clips/src/lib.rs:146-158, crates/page-clips/src/lib.rs:333-339, crates/page-record/src/replay.rs:43-46 | done | none |
| Replay unavailable (no ScreenCast backend): red lede, Start disabled | qml/pages/ClipsPage.qml:16, qml/pages/ClipsPage.qml:96-97, qml/pages/ClipsPage.qml:133 | crates/page-clips/src/lib.rs:148, crates/page-clips/src/lib.rs:163-182, crates/page-record/src/game.rs:93 (no automatic start either) | done | manual: run where no ScreenCast portal answers (seen in a virtual KWin) |
| Start / Stop replay tile (startInstantReplay / stopInstantReplay), icon, colour and "Running" / "Off" follow the ring | qml/pages/ClipsPage.qml:125-135 | crates/page-clips/src/lib.rs:162-176 | done | manual: needs the portal |
| Toggle tile shows hotkeyReplayToggle | qml/pages/ClipsPage.qml:132 | crates/page-clips/src/lib.rs:168 | done | none |
| Save clip tile (saveInstantReplay), enabled only while running, "The last 30 s" / "The last 2 min" | qml/pages/ClipsPage.qml:136-146 | crates/page-clips/src/lib.rs:177-191 | done | manual: needs the portal |
| Save clip tile shows hotkeyInstantReplay | qml/pages/ClipsPage.qml:143 | crates/page-clips/src/lib.rs:184 | done | none |
| Edit a clip tile: open dialog, then the trim window (openFileForEditing("video")), hotkeyTrimVideo | qml/pages/ClipsPage.qml:147-155, src/AppContext.cpp:4411-4443 | crates/page-clips/src/lib.rs:192-214 | partial (bare dialog: no title, filter or start folder; a picked image goes to the trim window, not the editor) | none |
| Keyboard: Tab focus, Space / Enter on the tiles and game cards | qml/components/ActionTile.qml:92-95, qml/components/GameCard.qml:127-140 | crates/unisic-kit/src/kit.rs:1214-1224 (tiles), crates/page-clips/src/lib.rs:491-493 (game cards, ring 4 px outside) | done | `tab_reaches_the_tiles_and_enter_or_space_presses_them` (crates/unisic-kit/src/kit.rs:1714), `tab_reaches_the_game_cards_and_enter_or_space_toggles` (crates/page-clips/src/lib.rs:526) |

### Clips page: recently played (GameCard)

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Note: "Playing now: X", "No game seen yet", or how games are found | qml/pages/ClipsPage.qml:164-176 | crates/page-clips/src/lib.rs:228, crates/page-clips/src/lib.rs:240-250, crates/page-clips/src/lib.rs:42-43 (redrawn when the game changes) | done | manual: start a game with the detector on; the note names it |
| Game cards from recentGames, newest first, one row of as many as fit | qml/pages/ClipsPage.qml:37-41, qml/pages/ClipsPage.qml:177-202 | crates/page-clips/src/lib.rs:224, crates/page-clips/src/lib.rs:236-247, crates/unisic-settings/src/filename.rs:132-145 | done | `a_recent_game_is_split_into_name_and_time` (crates/unisic-settings/src/filename.rs:175) |
| A detected game goes on top once, list of 12, an older cover kept | src/AppContext.cpp:2109-2136 | crates/page-record/src/game.rs:121-150 | done | `a_game_goes_on_top_once_and_keeps_its_picture` (crates/page-record/src/game.rs:304) |
| Card picture: game art, else the newest clip's thumbnail, else the first letter; an icon sits whole | qml/components/GameCard.qml:7-10, qml/components/GameCard.qml:23-73, src/AppContext.cpp:2211 | crates/page-clips/src/lib.rs:390-480, crates/unisic-history/src/filter.rs:46-53 | done | `game_tag_narrows_replays` (crates/unisic-history/src/filter.rs:151) for the clip thumbnail; manual: a cover, an icon and a thumbnail card side by side (seen in a virtual KWin) |
| Name over a shade, accent border when checked, hover tint | qml/components/GameCard.qml:82-117 | crates/page-clips/src/lib.rs:389-424 | done | none |
| "Last played <date>" description | qml/pages/ClipsPage.qml:198 | crates/page-clips/src/lib.rs:363, crates/unisic-settings/src/filename.rs:135-187 (the system locale's glibc D_FMT and T_FMT without seconds) | partial (glibc patterns, not Qt's CLDR ones: en_US gives 11/28/2026 09:42 PM where the original gives 11/28/26 9:42 PM) | `a_recent_game_is_split_into_name_and_time` (crates/unisic-settings/src/filename.rs:216) |
| Click a card narrows Recordings and Clips to that game; again clears | qml/pages/ClipsPage.qml:21-35, qml/pages/ClipsPage.qml:196, qml/pages/ClipsPage.qml:199 | crates/page-clips/src/lib.rs:229-238, crates/page-clips/src/lib.rs:254-268, crates/unisic-record/src/replay.rs:177 (`game_tag`) | done | `game_tag_narrows_replays` (crates/unisic-history/src/filter.rs:151) |

### Clips page: recordings and clips strips

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Recordings strip: whole replay sessions | qml/pages/ClipsPage.qml:30-35, qml/pages/ClipsPage.qml:205-220 | crates/page-clips/src/lib.rs:229-238, crates/page-clips/src/lib.rs:314-324 | done | manual: stop a ring with Keep the whole session on; the session shows |
| Recordings empty text follows clipKeepSession | qml/pages/ClipsPage.qml:214-216 | crates/page-clips/src/lib.rs:250-254 | done | none |
| Strips share the height: sessions half, clips the rest | qml/pages/ClipsPage.qml:211-212, qml/pages/ClipsPage.qml:228 | crates/page-clips/src/lib.rs:300-302, crates/page-clips/src/lib.rs:312 | done | none |
| Clips strip: saved replay clips (category "replay") | qml/pages/ClipsPage.qml:24-29, qml/pages/ClipsPage.qml:222-235 | crates/page-clips/src/lib.rs:229-238, crates/page-clips/src/lib.rs:326-335 | done | `replay_is_its_own_category` (crates/unisic-history/src/filter.rs:121) |
| Click a clip or session opens it in the trim window (openPath) | qml/pages/ClipsPage.qml:217, qml/pages/ClipsPage.qml:231-232, qml/components/RecentStrip.qml:156-158 | crates/page-record/src/lib.rs:33, crates/page-edit/src/open.rs:95-103 | done | `the_router_goes_by_the_name_and_says_why_not` (crates/page-edit/src/open.rs:330) |
| Tile names "Game · 20:00" from the file name | qml/pages/ClipsPage.qml:42-61, qml/pages/ClipsPage.qml:218, qml/pages/ClipsPage.qml:233 | crates/page-clips/src/lib.rs:363-389 | done | `a_tile_names_the_game_and_the_time` (crates/page-clips/src/lib.rs:509) |
| "Open History" links of both strips | qml/pages/ClipsPage.qml:219, qml/pages/ClipsPage.qml:234 | crates/page-clips/src/lib.rs:324, crates/page-clips/src/lib.rs:336, crates/page-record/src/lib.rs:103-108 | done | manual: the link opens the History page |

### Clips page: side panel

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Replay length (instantReplaySeconds), shared with the Record page | qml/pages/ClipsPage.qml:270-280 | crates/page-clips/src/lib.rs:74-78 | done | none |
| What to record: Whole screen / Game window (clipSource) | qml/pages/ClipsPage.qml:281-294 | crates/page-clips/src/lib.rs:79-86, crates/page-record/src/replay.rs:135 | done | manual: needs the compositor |
| Start automatically: Off / When Unisic starts / While a game is running (instantReplayAuto) | qml/pages/ClipsPage.qml:295-315 | crates/page-clips/src/lib.rs:87, crates/page-record/src/game.rs:50-66, crates/page-record/src/lib.rs:54 | done | none |
| Record system audio / microphone for the ring (clipSystemAudio, clipMicrophone) | qml/pages/ClipsPage.qml:316-333 | crates/page-clips/src/lib.rs:88-89, crates/page-record/src/replay.rs:151-152 | done | manual: needs real audio |
| On-screen indicator (clipIndicator) | qml/pages/ClipsPage.qml:334-342 | crates/page-clips/src/lib.rs:90, crates/page-record/src/osd.rs:113 | done | none |
| Indicator style Pill / Compact / Dot / Tinted, dimmed while the indicator is off | qml/pages/ClipsPage.qml:343-358 | crates/page-clips/src/lib.rs:91-100, crates/page-record/src/osd.rs:116 | done | none |
| Keep the whole session (clipKeepSession) | qml/pages/ClipsPage.qml:359-366 | crates/page-clips/src/lib.rs:102, crates/page-record/src/replay.rs:157 | done | none |
| Open saved clips in the editor (clipOpenReplay) | qml/pages/ClipsPage.qml:380-388 | crates/page-clips/src/lib.rs:108, crates/page-record/src/replay.rs:316 | done | none |
| Default frame As recorded / 16:9 / 9:16 / 1:1 (clipAspect) | qml/pages/ClipsPage.qml:389-402 | crates/page-clips/src/lib.rs:109-116, crates/page-record/src/trim.rs:176 | done | none |
| Default clip size As recorded / 1080p / 720p / 480p (clipShortSide) | qml/pages/ClipsPage.qml:403-416 | crates/page-clips/src/lib.rs:117-124, crates/page-record/src/trim.rs:176 | done | none |
| "All clip settings" opens Settings at the Clips section | qml/pages/ClipsPage.qml:417-424 | crates/page-clips/src/lib.rs:127 (`open_settings("Clips", "")`, crates/unisic-kit/src/kit.rs:1185) | done | none |
| Combo widths fit the longest entry | qml/pages/ClipsPage.qml:45-50 | crates/page-clips/src/lib.rs:43-49 | done | none |

`qml/components/FilterToggle.qml` is used only by `qml/pages/HistoryPage.qml`, so it belongs to the History part. The record page's `filter_chip` (crates/page-record/src/lib.rs:557) stands in for UFilterChip in the app-audio picker.

## Settings: General, Capture, Recording, Clips panes

The first four Settings panes: every setting row (the setting, its default, the control, and whether the code it steers reads it) and every other control on them (buttons, previews, notes, warnings, pickers, visibility rules). What the steered features do is audited in their own parts. Original paths are relative to the original repo root, port paths to the worktree. A setting is `done` when its default and choices match the original, its control shows where the original shows it, and something outside the Settings pane reads it. `every_bound_row_names_a_setting_its_control_can_hold` checks every bound row's setting, kind and shown default without a click; it is named only where no more specific test exists.

### General

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Support Unisic banner, Donate on Ko-fi | qml/pages/SettingsPage.qml:1330, qml/pages/SettingsPage.qml:1367-1374 | crates/page-settings/src/lib.rs:2574, crates/page-settings/src/lib.rs:2343-2364 | done | none |
| Language (uiLanguage, default system, nine choices) | src/Settings.h:825, qml/pages/SettingsPage.qml:1385-1396 | crates/unisic-settings/src/defs.rs:181, crates/page-settings/src/lib.rs:2584, crates/unisic-shell/src/notes.rs:167, crates/unisic-shell/src/store.rs:39 | partial (only the release notes and the welcome picker read it; the interface is English only) | `the_settings_hold_what_the_shell_changes` (crates/unisic-shell/src/store.rs:130) |
| Closing the window minimizes to tray (minimizeToTrayOnClose) | src/Settings.h:553, qml/pages/SettingsPage.qml:1400-1404 | crates/unisic-settings/src/defs.rs:69, crates/page-settings/src/lib.rs:2585, crates/page-settings/src/lib.rs:1952-1970, crates/unisic-shell/src/store.rs:32, src/main.rs:695 | done | `the_settings_hold_what_the_shell_changes` (crates/unisic-shell/src/store.rs:130) |
| Start at login, minimized to tray | qml/pages/SettingsPage.qml:1407-1411, src/platform/DesktopShell.cpp:321, src/platform/DesktopShell_win.cpp:301 | crates/page-settings/src/lib.rs:2592, crates/unisic-shell/src/autostart.rs:13-110 | partial (XDG autostart file, or the Background portal in a Flatpak; the original also has a Windows path, and the port greys the switch elsewhere) | `set_writes_and_removes_the_file` (crates/unisic-shell/src/autostart.rs:98) |
| Current version, click opens release notes and marks them seen | qml/pages/SettingsPage.qml:1423-1466 | crates/page-settings/src/lib.rs:584-601 ("v0.1.0 · dev", or "· build N" and "· date" when given at build time; Tab, then Space or Enter; read as the button "Open the release notes"), crates/page-settings/src/lib.rs:2163 | done | `tab_then_enter_or_space_on_the_version_marks_the_notes_seen` (crates/page-settings/src/lib.rs:4139) |
| Automatic updates (autoCheckUpdates, default on) | src/Settings.h:844, qml/pages/SettingsPage.qml:1469-1480 | crates/unisic-settings/src/defs.rs:186, crates/page-settings/src/lib.rs:2610 | partial (saved and shown, no updater reads it) | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Update channel (updateChannel, stable or beta) | src/Settings.h:847, qml/pages/SettingsPage.qml:1483-1494 | crates/unisic-settings/src/defs.rs:187, crates/page-settings/src/lib.rs:2617 | partial (saved and shown, no updater reads it) | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Check now button | qml/pages/SettingsPage.qml:1502-1512 | crates/page-settings/src/lib.rs:2624-2629 | partial (drawn disabled, no updater) | none |
| Update status text, "Version N is available", Install now, Restart now, manual install hint | qml/pages/SettingsPage.qml:1517-1580 | missing | missing | none |
| Statistics: Screenshots taken (today, month, year, total), show file, open unisic.app/stats | qml/pages/SettingsPage.qml:1586-1626 | missing (crates/page-settings/src/lib.rs:2633 says nothing counts screenshots yet) | missing | none |
| System check button | qml/pages/SettingsPage.qml:1634-1644 | crates/page-settings/src/lib.rs:2637, crates/page-settings/src/lib.rs:2068 | done | `report_names_what_is_missing` (crates/unisic-shell/src/dialogs.rs:350) |
| Welcome screen button | qml/pages/SettingsPage.qml:1646-1655 | crates/page-settings/src/lib.rs:2644, crates/page-settings/src/lib.rs:2069 | done | none |
| Copy diagnostics, with toast | qml/pages/SettingsPage.qml:1658-1668 | crates/page-settings/src/lib.rs:2651, crates/page-settings/src/lib.rs:2062-2066 | done | `report_names_what_is_missing` (crates/unisic-shell/src/dialogs.rs:350) |
| Activity log: view, copy with log, show log file | qml/pages/SettingsPage.qml:1671-1700 | crates/page-settings/src/lib.rs:2658, crates/page-settings/src/lib.rs:2072-2090 | done | `the_filter_keeps_matching_lines_and_problems` (crates/unisic-shell/src/logview.rs:247) |

### Capture: behavior

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Capture delay (captureDelayMs, 200 ms, 0 to 10000 ms choices) | src/Settings.h:458, qml/pages/SettingsPage.qml:1741-1751, src/AppContext.cpp:1193-1201 | crates/unisic-settings/src/defs.rs:22, crates/page-settings/src/lib.rs:2400, crates/page-capture/src/lib.rs:51, crates/page-capture/src/lib.rs:376-387 | done | `the_delay_is_milliseconds_and_a_countdown_rounds_up` (crates/page-capture/src/lib.rs:1103) |
| Hide Unisic while capturing (hideWindowOnCapture, on) | src/Settings.h:465, qml/pages/SettingsPage.qml:1755-1759 | crates/unisic-settings/src/defs.rs:23, crates/page-settings/src/lib.rs:2401, crates/page-capture/src/lib.rs:56, crates/page-capture/src/lib.rs:309 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Include mouse cursor (includeCursor, off) | src/Settings.h:438, qml/pages/SettingsPage.qml:1762-1766 | crates/unisic-settings/src/defs.rs:15, crates/page-settings/src/lib.rs:2433 (`live("?cursor|?dev")`), crates/page-settings/src/lib.rs:257, crates/page-settings/src/lib.rs:1319 (the portal wording), crates/page-capture/src/lib.rs:50, crates/page-capture/src/lib.rs:426-428, crates/page-record/src/lib.rs:133 | done | `a_switch_a_slider_and_a_dependent_row_change_the_file` (crates/page-settings/src/lib.rs:3837), `the_status_line_names_the_first_backend_and_whether_it_draws_the_pointer` (crates/unisic-capture/src/linux/mod.rs:288) |
| Do not disturb while capturing (doNotDisturbWhileCapturing, off) | src/Settings.h:562, qml/pages/SettingsPage.qml:1769-1779 | crates/unisic-settings/src/defs.rs:77, crates/page-settings/src/lib.rs:2497 (greyed with the original's help off KDE), crates/page-settings/src/lib.rs:267, crates/unisic-shell/src/notify.rs:189-226 | done | `a_greyed_row_names_a_missing_capability_not_a_switched_off_setting` (crates/page-settings/src/lib.rs:4080), manual: fake notification server on a private bus took Inhibit at the capture's start and UnInhibit at its end |
| Capture on release (captureOnRelease, off) | src/Settings.h:634, qml/pages/SettingsPage.qml:1782-1786 | crates/unisic-settings/src/defs.rs:108, crates/page-settings/src/lib.rs:2416, crates/page-capture/src/region.rs:573 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Keep region between captures (rememberRegion, off) | src/Settings.h:493, qml/pages/SettingsPage.qml:1789-1793, src/overlay/OverlayController.cpp:166 | crates/unisic-settings/src/defs.rs:40, crates/page-settings/src/lib.rs:2423, crates/page-capture/src/region.rs:165 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Full screen captures (fullscreenScope, workspace or screen) | src/Settings.h:498, qml/pages/SettingsPage.qml:1796-1805 | crates/unisic-settings/src/defs.rs:41, crates/page-settings/src/lib.rs:2430, crates/page-capture/src/lib.rs:57, crates/page-capture/src/lib.rs:378 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Measurement copy format (measureCopyFormat, readable, plain or css) | src/Settings.h:457, qml/pages/SettingsPage.qml:1809-1818 | crates/unisic-settings/src/defs.rs:21, crates/page-settings/src/lib.rs:2437, crates/unisic-annotate/src/lib.rs:821, crates/page-capture/src/region/keys.rs:94 | done | `measures_are_listed_in_three_formats` (crates/unisic-annotate/src/lib.rs:1345) |

### Capture: overlay

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Overlay preview, a mock screen drawn from the card's settings | qml/pages/SettingsPage.qml:1840-1848 | crates/page-settings/src/lib.rs:2449, crates/page-settings/src/lib.rs:1132-1146 | done | `the_mock_toolbar_sits_where_the_setting_says` (crates/page-settings/src/previews.rs:388) |
| Preview mode combo (Screenshot, Measure, Read text, Record GIF, Record video) | qml/pages/SettingsPage.qml:1849-1866 | crates/page-settings/src/lib.rs:2450, crates/page-settings/src/lib.rs:1257-1265, crates/page-settings/src/lib.rs:3626 | done | none |
| Note: "A mock screen, not a capture" | qml/pages/SettingsPage.qml:1867-1870 | crates/page-settings/src/lib.rs:2451-2453 | done | none |
| Toolbar position (overlayToolbarPosition, follow and nine fixed places) | src/Settings.h:618, qml/pages/SettingsPage.qml:1875-1883 | crates/unisic-settings/src/defs.rs:104, crates/page-settings/src/lib.rs:2454, crates/page-capture/src/region/toolbar.rs:58-82 | done | `the_mock_toolbar_sits_where_the_setting_says` (crates/page-settings/src/previews.rs:388) |
| Toolbar icon size (overlayIconSize, 24 px, 16 to 26) | src/Settings.h:651, qml/pages/SettingsPage.qml:1887-1899 | crates/unisic-settings/src/defs.rs:111, crates/page-settings/src/lib.rs:2461, crates/unisic-tools/src/props.rs:74-78, crates/page-capture/src/region/drawing.rs:136 | done | `icon_size_snaps_to_even_steps_within_16_to_26` (crates/unisic-tools/src/props.rs:962) |
| Show which capture mode is running (overlayModeBadge, on) | src/Settings.h:641, qml/pages/SettingsPage.qml:1903-1907 | crates/unisic-settings/src/defs.rs:109, crates/page-settings/src/lib.rs:2468, crates/page-capture/src/region.rs:605 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Mode indicator style (overlayModeStyle, badge or icon), greyed while the badge is off | src/Settings.h:648, qml/pages/SettingsPage.qml:1910-1920 | crates/unisic-settings/src/defs.rs:110, crates/page-settings/src/lib.rs:2475-2481, crates/page-capture/src/region.rs:606 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Show alignment guides while selecting (selectionGuides, off) | src/Settings.h:621, qml/pages/SettingsPage.qml:1924-1928 | crates/unisic-settings/src/defs.rs:105, crates/page-settings/src/lib.rs:2482, crates/page-capture/src/region.rs:673-674 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Show a pixel loupe while selecting (pixelLoupe, on) | src/Settings.h:626, qml/pages/SettingsPage.qml:1931-1935 | crates/unisic-settings/src/defs.rs:106, crates/page-settings/src/lib.rs:2489, crates/page-capture/src/region.rs:514-516 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |

### Capture: watermark

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Note: what the stamp applies to | qml/pages/SettingsPage.qml:1946-1950 | crates/page-settings/src/lib.rs:2501-2503 | done | none |
| Stamp screenshots (watermarkEnabled, off) | src/Settings.h:532, qml/pages/SettingsPage.qml:1954-1958 | crates/unisic-settings/src/defs.rs:56, crates/page-settings/src/lib.rs:2504-2510, crates/page-capture/src/after.rs:151-157, crates/page-capture/src/after.rs:222-238 | done | `a_capture_is_stamped_only_with_the_watermark_on` (crates/page-capture/src/after.rs:271) |
| Watermark preview on a light and dark sample, shown while on | qml/pages/SettingsPage.qml:1965-1970, src/AppContext.cpp:4327 | crates/page-settings/src/lib.rs:2511, crates/page-settings/src/lib.rs:817-867, crates/page-settings/src/watermark.rs | done | `the_mock_capture_has_a_light_and_a_dark_half` (crates/page-settings/src/watermark.rs:461) |
| Stamp: text or logo (watermarkType) | src/Settings.h:536, qml/pages/SettingsPage.qml:1971-1980 | crates/unisic-settings/src/defs.rs:60, crates/page-settings/src/lib.rs:2512, crates/page-capture/src/after.rs:229 | done | `a_capture_is_stamped_only_with_the_watermark_on` (crates/page-capture/src/after.rs:271) |
| Text (watermarkText, "Unisic"), shown for a text stamp | src/Settings.h:533, qml/pages/SettingsPage.qml:1984-2000 | crates/unisic-settings/src/defs.rs:57, crates/page-settings/src/lib.rs:2513, crates/page-capture/src/after.rs:230-231 | done | `a_text_is_stamped_white_with_a_shadow_and_cut_to_fit` (crates/page-settings/src/watermark.rs:449) |
| Logo image picker (watermarkImagePath), refuses an image that does not load | src/Settings.h:537, qml/pages/SettingsPage.qml:2001-2009 | crates/unisic-settings/src/defs.rs:61, crates/page-settings/src/lib.rs:2514, crates/page-settings/src/lib.rs:795-813, crates/page-capture/src/after.rs:234 | done | `a_logo_is_stamped_where_the_pattern_says` (crates/page-settings/src/watermark.rs:404) |
| Pattern (watermarkPattern, single, tile, diagonal, corners, band) | src/Settings.h:540, qml/pages/SettingsPage.qml:2012-2027 | crates/unisic-settings/src/defs.rs:62, crates/page-settings/src/lib.rs:2515-2521, crates/page-capture/src/after.rs:230-231 | done | `tiles_are_staggered_and_capped` (crates/page-settings/src/watermark.rs:396) |
| Position (watermarkPosition, bottom-right), only for one stamp | src/Settings.h:535, qml/pages/SettingsPage.qml:2028-2042 | crates/unisic-settings/src/defs.rs:59, crates/page-settings/src/lib.rs:2522-2527, crates/page-capture/src/after.rs:230-231 | done | `a_capture_is_stamped_and_what_the_stamp_misses_is_left_exact` (crates/page-settings/src/watermark.rs:429) |
| Size (watermarkScale, 100%, 25 to 400%) | src/Settings.h:545, qml/pages/SettingsPage.qml:2044-2058 | crates/unisic-settings/src/defs.rs:63, crates/page-settings/src/lib.rs:2528-2534, crates/page-capture/src/after.rs:230-231 | done | `sizes_follow_the_pattern_and_the_scale` (crates/page-settings/src/watermark.rs:384) |
| Opacity slider (watermarkOpacity, 75%, 10 to 100) | src/Settings.h:534, qml/pages/SettingsPage.qml:2061-2071 | crates/unisic-settings/src/defs.rs:58, crates/page-settings/src/lib.rs:2535-2540, crates/page-capture/src/after.rs:230-231 | done | `a_capture_is_stamped_and_what_the_stamp_misses_is_left_exact` (crates/page-settings/src/watermark.rs:429) |

### Capture: OCR

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| OCR engine (ocrEngine), shown only with two engines, shows the engine that runs and why | src/Settings.h:809, src/ocr/OcrEngines.h:24-29, qml/pages/SettingsPage.qml:2088-2114 | crates/unisic-settings/src/defs.rs:177, crates/page-settings/src/lib.rs (`ocr_engine`, `PADDLE_MISSING`, OCR group), crates/unisic-ocr/src/lib.rs (`effective_engine`) | done | `the_ocr_rows_follow_the_engine_that_runs` (crates/page-settings/src/lib.rs), `missing_runtime_means_tesseract` (crates/unisic-ocr/tests/e2e.rs) |
| Detect languages automatically (ocrAutoLanguage, on), Tesseract only | src/Settings.h:804, qml/pages/SettingsPage.qml:2116-2124 | crates/unisic-settings/src/defs.rs:175, crates/page-settings/src/lib.rs (OCR group), crates/unisic-ocr/src/tesseract.rs (`detected_languages`, `languages_for_script`) | done | `the_ocr_rows_follow_the_engine_that_runs`, `a_distinct_script_narrows_to_its_packs_with_english_first` (crates/unisic-ocr/src/tesseract.rs), `tesseract_reads_rendered_text` (crates/unisic-ocr/tests/e2e.rs) |
| OCR languages (ocrLanguages, "eng"), Tesseract without auto-detect only | src/Settings.h:805, qml/pages/SettingsPage.qml:2125-2136 | crates/unisic-settings/src/defs.rs:176, crates/page-settings/src/lib.rs (OCR group), crates/page-edit/src/editor/session.rs (`ocr_options`) | done | `the_ocr_rows_follow_the_engine_that_runs`, `tesseract_reads_rendered_text` (crates/unisic-ocr/tests/e2e.rs) |
| Warning: no Tesseract language pack installed | qml/pages/SettingsPage.qml:2140-2148 | crates/page-settings/src/lib.rs (OCR group, probe `tesseract-packs`), crates/unisic-ocr/src/tesseract.rs (`detected_languages`) | done (plus a "Tesseract is not installed" warning, since the port loads libtesseract at run time) | `installed_packs_are_listed_english_first_without_osd` (crates/unisic-ocr/src/tesseract.rs) |

### Recording: countdown, video and GIF

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Countdown before recording (recordCountdownSec, 0 s, 0 to 10) | src/Settings.h:850, qml/pages/SettingsPage.qml:2187-2198 | crates/unisic-settings/src/defs.rs:188, crates/page-settings/src/lib.rs:2672-2678, crates/page-record/src/lib.rs:139 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Video frame rate (videoFps, 30, nearest of 15/30/45/60) | src/Settings.h:655, qml/pages/SettingsPage.qml:2212-2216 | crates/unisic-settings/src/defs.rs:113, crates/page-settings/src/lib.rs:2683, crates/page-record/src/lib.rs:129 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Video quality (videoQualityPercent, 50%) | src/Settings.h:660, qml/pages/SettingsPage.qml:2219-2229 | crates/unisic-settings/src/defs.rs:115, crates/page-settings/src/lib.rs:2684-2690, crates/page-record/src/lib.rs:131 | done | `crf_scale_matches_the_original` (crates/unisic-record/src/ffmpeg.rs:350) |
| MP4 encoder (videoEncoder, auto, software, vaapi, nvenc) | src/Settings.h:681, qml/pages/SettingsPage.qml:2233-2249 | crates/unisic-settings/src/defs.rs:122, crates/page-settings/src/lib.rs:687-704, crates/page-settings/src/lib.rs:2005, crates/page-settings/src/lib.rs:2021, crates/page-settings/src/lib.rs:2915-2921, crates/page-settings/src/lib.rs:3917-3936, crates/unisic-record/src/ffmpeg.rs:226-230, crates/page-record/src/lib.rs:148 | done (VAAPI and NVENC are probed once off the main thread, as listed by ffmpeg with VAAPI's render node; one that is missing reads "(unavailable)" and its pick is ignored) | `encoder_choice_and_fallback` (crates/unisic-record/src/ffmpeg.rs:334), `an_encoder_the_probe_did_not_find_is_named_so_and_cannot_be_picked` (crates/page-settings/src/lib.rs:4364) |
| "WebM is slow to save", shown while videoFormat is webm | qml/pages/SettingsPage.qml:2252-2257 | crates/page-settings/src/lib.rs:2698-2704, crates/unisic-settings/src/defs.rs:114 | done | none |
| GIF frame rate (gifFps, 15) | src/Settings.h:475, qml/pages/SettingsPage.qml:2268-2272 | crates/unisic-settings/src/defs.rs:27, crates/page-settings/src/lib.rs:2710, crates/page-record/src/lib.rs:126 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| GIF max duration (gifMaxDurationSec, 30 s, 0 is unlimited) | src/Settings.h:476, qml/pages/SettingsPage.qml:2275-2286 | crates/unisic-settings/src/defs.rs:28, crates/page-settings/src/lib.rs:2711-2717, crates/page-record/src/lib.rs:128, crates/page-capture/src/lib.rs:567 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| GIF quality (gifQuality, Best) | src/Settings.h:477, qml/pages/SettingsPage.qml:2290-2298 | crates/unisic-settings/src/defs.rs:29, crates/page-settings/src/lib.rs:2718, crates/page-record/src/lib.rs:127 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |

### Recording: audio

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Record system audio (recordSystemAudio, off) | src/Settings.h:663, qml/pages/SettingsPage.qml:2314-2320 | crates/unisic-settings/src/defs.rs:117, crates/page-settings/src/lib.rs:2724, crates/page-record/src/lib.rs:141 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Record microphone (recordMicrophone, off) | src/Settings.h:664, qml/pages/SettingsPage.qml:2323-2327 | crates/unisic-settings/src/defs.rs:118, crates/page-settings/src/lib.rs:2731, crates/page-record/src/lib.rs:142 | done | `the_question_mark_opens_the_explanation_and_close_shuts_it` (crates/page-settings/src/lib.rs:3969) |
| Microphone input (microphoneSource, default input), listed off the main thread | src/Settings.h:675, qml/pages/SettingsPage.qml:2330-2345 | crates/unisic-settings/src/defs.rs:120, crates/page-settings/src/lib.rs:2738-2744, crates/page-settings/src/lib.rs:603-616, crates/page-record/src/lib.rs:143 | done | `microphones_and_applications_come_out_of_a_dump` (crates/page-settings/src/audio.rs:143) |
| Microphone Refresh button, greyed without the listing helper | qml/pages/SettingsPage.qml:2347 | crates/page-settings/src/lib.rs:2742, crates/page-settings/src/lib.rs:2031, crates/page-settings/src/lib.rs:604 | done | none |
| Application audio only (recordAppAudioApps): chips of playing apps, refreshed every 3 s while the pane is open | src/Settings.h:671, qml/pages/SettingsPage.qml:2351-2359, qml/components/UAppAudioPicker.qml | crates/unisic-settings/src/defs.rs:119, crates/page-settings/src/lib.rs:2745-2751, crates/page-settings/src/lib.rs:680-773, crates/page-record/src/lib.rs:144 | done | `microphones_and_applications_come_out_of_a_dump` (crates/page-settings/src/audio.rs:143) |
| Separate audio tracks (separateAudioTracks, off) | src/Settings.h:680, qml/pages/SettingsPage.qml:2362-2366 | crates/unisic-settings/src/defs.rs:121, crates/page-settings/src/lib.rs:2752, crates/page-record/src/lib.rs:145 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Note: audio applies to video, not GIF | qml/pages/SettingsPage.qml:2368-2372 | crates/page-settings/src/lib.rs:2759 | done | none |

### Recording: overlays in recordings

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Highlight the cursor (cursorHighlight, off), needs Include mouse cursor | src/Settings.h:445, qml/pages/SettingsPage.qml:2388-2398 | crates/unisic-settings/src/defs.rs:16, crates/page-settings/src/lib.rs:3068-3073 (on with includeCursor where the pointer comes as data, or in a dev build), crates/page-settings/src/lib.rs:1460-1462 (the portal help text when it cannot), crates/page-settings/src/lib.rs:280, crates/unisic-record/src/portal.rs:55-78 (an X11 session, or the ScreenCast portal's AvailableCursorModes with Metadata, kept once answered), crates/page-record/src/lib.rs:134 | done | `halo_ripple_and_pointer_land_in_either_byte_order` (crates/unisic-record/src/overlay.rs:536), `cursor_modes_are_kept_once_the_portal_answers` (crates/unisic-record/src/portal.rs:242), `either_of_two_conditions_joined_to_a_third_is_both_or_the_third` (crates/page-settings/src/lib.rs:4526); manual: `busctl --user get-property org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.portal.ScreenCast AvailableCursorModes` gives `u 7` on KDE Plasma |
| Halo (cursorHighlightHalo, on), shown while highlighting | src/Settings.h:446, qml/pages/SettingsPage.qml:2400-2408 | crates/unisic-settings/src/defs.rs:17, crates/page-settings/src/lib.rs:2772-2773, crates/page-record/src/lib.rs:135 | done | `halo_ripple_and_pointer_land_in_either_byte_order` (crates/unisic-record/src/overlay.rs:536) |
| Halo color (cursorHighlightColor, #FFD600): five dots and a More colors picker | src/Settings.h:447, qml/pages/SettingsPage.qml:2410-2437, qml/pages/SettingsPage.qml:81 | crates/unisic-settings/src/defs.rs:18, crates/page-settings/src/lib.rs:2774-2775, crates/page-record/src/lib.rs:136 | done | `more_colors_picks_any_colour_for_the_halo` (crates/page-settings/src/lib.rs:3996) |
| Show a ripple on click (cursorClickRipple, on), greyed without input access | src/Settings.h:451, qml/pages/SettingsPage.qml:2439-2462 | crates/unisic-settings/src/defs.rs:19, crates/page-settings/src/lib.rs:2776-2777, crates/page-record/src/lib.rs:137 | done | `halo_ripple_and_pointer_land_in_either_byte_order` (crates/unisic-record/src/overlay.rs:536) |
| Show pressed keys (recordKeystrokes, off), greyed without input access | src/Settings.h:454, qml/pages/SettingsPage.qml:2463-2482 | crates/unisic-settings/src/defs.rs:20, crates/page-settings/src/lib.rs:2778-2784, crates/page-record/src/lib.rs:138 | done | `chords_repeat_fade_and_fall_back_to_held_modifiers` (crates/unisic-record/src/overlay.rs:580) |
| Input access fix footer, copies the usermod command | qml/pages/SettingsPage.qml:750, qml/pages/SettingsPage.qml:2453 | crates/page-settings/src/lib.rs:1387-1392, crates/page-settings/src/lib.rs:297-298 | done | none |

### Recording: watermark

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Stamp recordings (replayWatermarkEnabled, off), also redraws a running recording | src/Settings.h:690, qml/pages/SettingsPage.qml:2497-2501 | crates/unisic-settings/src/defs.rs:125, crates/page-settings/src/lib.rs:2790-2796, crates/page-record/src/stamp.rs:47 | done | `the_mark_is_cropped_to_its_corner_and_follows_its_version` (crates/page-record/src/stamp.rs:100) |
| Recording watermark preview, %game% filled with the last game | qml/pages/SettingsPage.qml:2503-2508 | crates/page-settings/src/lib.rs:2797, crates/page-settings/src/lib.rs:822-827 | done | none |
| Stamp: text or logo (replayWatermarkType) | src/Settings.h:695, qml/pages/SettingsPage.qml:2509-2518 | crates/unisic-settings/src/defs.rs:128, crates/page-settings/src/lib.rs:2798, crates/page-record/src/stamp.rs:49 | done | `the_mark_is_cropped_to_its_corner_and_follows_its_version` (crates/page-record/src/stamp.rs:100) |
| Text with %game% and %date% (replayWatermarkText, "Unisic") | src/Settings.h:691, qml/pages/SettingsPage.qml:2522-2539 | crates/unisic-settings/src/defs.rs:126, crates/page-settings/src/lib.rs:2799-2804, crates/page-record/src/stamp.rs:48 | done | `the_mark_is_cropped_to_its_corner_and_follows_its_version` (crates/page-record/src/stamp.rs:100) |
| Logo image picker (replayWatermarkImagePath) | src/Settings.h:696, qml/pages/SettingsPage.qml:2540-2548 | crates/unisic-settings/src/defs.rs:129, crates/page-settings/src/lib.rs:2805, crates/page-record/src/stamp.rs:49 | done | `the_mark_is_cropped_to_its_corner_and_follows_its_version` (crates/page-record/src/stamp.rs:100) |
| Position (replayWatermarkPosition, bottom-right) | src/Settings.h:692, qml/pages/SettingsPage.qml:2551-2560 | crates/unisic-settings/src/defs.rs:127, crates/page-settings/src/lib.rs:2806, crates/page-record/src/stamp.rs:51 | done | `the_mark_is_cropped_to_its_corner_and_follows_its_version` (crates/page-record/src/stamp.rs:100) |
| Size (replayWatermarkScale, 100%, 50 to 300% choices) | src/Settings.h:698, qml/pages/SettingsPage.qml:2562-2573 | crates/unisic-settings/src/defs.rs:131, crates/page-settings/src/lib.rs:2807, crates/page-record/src/stamp.rs:52 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Opacity slider (replayWatermarkOpacity, 80%) | src/Settings.h:697, qml/pages/SettingsPage.qml:2575-2584 | crates/unisic-settings/src/defs.rs:130, crates/page-settings/src/lib.rs:2808, crates/page-record/src/stamp.rs:50 | done | `the_mark_is_cropped_to_its_corner_and_follows_its_version` (crates/page-record/src/stamp.rs:100) |

### Clips: instant replay

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Instant replay status with Start/Stop and Save clip buttons, live help text | qml/pages/SettingsPage.qml:2623-2645, src/AppContext.cpp:1988, src/AppContext.cpp:2003, src/AppContext.cpp:2026 | crates/page-settings/src/lib.rs:2843-2849, crates/page-settings/src/lib.rs:2033-2046, crates/page-settings/src/lib.rs:1305, crates/page-settings/src/lib.rs:380-388, crates/page-record/src/lib.rs:48-53 | done | `the_replay_buttons_follow_the_ring` (crates/page-settings/src/lib.rs:3889) |
| Start automatically (instantReplayAuto, off, launch or game) | src/Settings.h:686, qml/pages/SettingsPage.qml:2648-2657 | crates/unisic-settings/src/defs.rs:124, crates/page-settings/src/lib.rs:2827-2833, crates/page-record/src/game.rs:52, crates/page-record/src/game.rs:61 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Replay length (instantReplaySeconds, 30 s, 10 to 3600) | src/Settings.h:682, qml/pages/SettingsPage.qml:2661-2665 | crates/unisic-settings/src/defs.rs:123, crates/page-settings/src/lib.rs:2834, crates/page-record/src/replay.rs:72 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| What to record (clipSource, screen or window) | src/Settings.h:738, qml/pages/SettingsPage.qml:2668-2677 | crates/unisic-settings/src/defs.rs:148, crates/page-settings/src/lib.rs:2835-2841, crates/page-record/src/replay.rs:135 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Save clip hotkey (hotkeyInstantReplay) | src/Settings.h:751-752, qml/pages/SettingsPage.qml:2680-2688 | crates/unisic-settings/src/defs.rs:153 (Meta+Shift+I), crates/unisic-shell/src/hotkeys.rs:77 (bound from the setting), crates/page-settings/src/lib.rs:3060-3065, crates/page-settings/src/lib.rs:2539-2552 (without a shortcut backend or a desktop store only the hotkey rows go, the replay status above them stays) | done | `hotkeys_default_to_the_originals_and_an_unbound_one_stays_unbound` (crates/unisic-settings/src/tests.rs:29), `without_a_hotkey_backend_only_the_hotkey_rows_go` (crates/page-settings/src/lib.rs:4171) |
| Instant replay on/off hotkey (hotkeyReplayToggle, none) | src/Settings.h:750, qml/pages/SettingsPage.qml:2689-2697 | crates/unisic-settings/src/defs.rs:152, crates/page-settings/src/lib.rs:2848, crates/unisic-shell/src/lib.rs:102 | done | manual: needs the portal or a desktop shortcut backend |

### Clips: what clips include

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Note: separate from the recording switches | qml/pages/SettingsPage.qml:2706-2710 | crates/page-settings/src/lib.rs:2854 | done | none |
| Record system audio in clips (clipSystemAudio, on) | src/Settings.h:726, qml/pages/SettingsPage.qml:2714-2717 | crates/unisic-settings/src/defs.rs:141, crates/page-settings/src/lib.rs:2855, crates/page-record/src/replay.rs:151 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Record microphone in clips (clipMicrophone, off) | src/Settings.h:727, qml/pages/SettingsPage.qml:2720-2723 | crates/unisic-settings/src/defs.rs:142, crates/page-settings/src/lib.rs:2856, crates/page-record/src/replay.rs:152 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| System audio volume slider (clipSystemVolume, 100%, 0 to 200), greyed while its switch is off | src/Settings.h:730, qml/pages/SettingsPage.qml:2727-2739, src/record/GifRecorder.cpp:1051 | crates/unisic-settings/src/defs.rs:143, crates/page-settings/src/lib.rs:2857-2862 , crates/page-record/src/replay.rs:153-162, crates/unisic-record/src/audio.rs:180-245 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699), `volumes_become_gains_on_their_source` (crates/unisic-record/src/audio.rs:343) |
| Microphone volume slider (clipMicrophoneVolume, 100%, 0 to 200) | src/Settings.h:731, qml/pages/SettingsPage.qml:2743-2755, src/record/GifRecorder.cpp:1054 | crates/unisic-settings/src/defs.rs:144, crates/page-settings/src/lib.rs:2863-2869, crates/page-settings/src/lib.rs:623, crates/page-record/src/replay.rs:153-162 | done | `the_probes_and_the_monitor_follow_the_original` (crates/page-settings/src/lib.rs:3981) |
| Listen to yourself: plays the microphone at that volume, stops on leaving the pane, says why it failed | qml/pages/SettingsPage.qml:2758-2784 | crates/page-settings/src/lib.rs:2870-2876, crates/page-settings/src/lib.rs:621-676, crates/page-settings/src/lib.rs:2021-2027, crates/page-settings/src/lib.rs:1294 | done | `the_probes_and_the_monitor_follow_the_original` (crates/page-settings/src/lib.rs:3981) |
| Show pressed keys in clips (clipKeystrokes, off) | src/Settings.h:732, qml/pages/SettingsPage.qml:2786-2799, src/record/GifRecorder.cpp:467 | crates/unisic-settings/src/defs.rs:145, crates/page-settings/src/lib.rs:2877-2882 , crates/page-record/src/replay.rs:153-162 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |

### Clips: saving

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Clips folder field (clipSaveDirectory, "Same as recordings" placeholder) and Open | src/Settings.h:708, qml/pages/SettingsPage.qml:2809-2831 | crates/unisic-settings/src/defs.rs:136, crates/page-settings/src/lib.rs:2888-2889, crates/page-settings/src/lib.rs:432-439, crates/page-settings/src/lib.rs:1174-1196, crates/page-record/src/replay.rs:161 | done | none |
| Upload clips right away (clipUpload, off) | src/Settings.h:704, qml/pages/SettingsPage.qml:2834-2838, src/AppContext.cpp:3974 | crates/unisic-settings/src/defs.rs:133, crates/page-settings/src/lib.rs:3108-3113, crates/page-record/src/session.rs:101-104, crates/page-record/src/session.rs:148 (a saved clip is uploaded; a kept session never) | done | `what_follows_a_recording_matches_finish_recording_entry` (crates/page-record/src/session.rs:495) |
| Keep the whole session (clipKeepSession, off) | src/Settings.h:717, qml/pages/SettingsPage.qml:2841-2845 | crates/unisic-settings/src/defs.rs:139, crates/page-settings/src/lib.rs:2897-2903, crates/page-record/src/replay.rs:157 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Session recordings folder, its note and Open, shown while keeping sessions (clipSessionDirectory) | src/Settings.h:720, qml/pages/SettingsPage.qml:2847-2887 | crates/unisic-settings/src/defs.rs:140, crates/page-settings/src/lib.rs:2904-2906, crates/page-record/src/replay.rs:158 | done | none |
| SteamGridDB API key field (steamGridDbKey) and Get a key | src/Settings.h:745, qml/pages/SettingsPage.qml:2889-2921, src/AppContext.cpp:2217 | crates/unisic-settings/src/defs.rs:150, crates/page-settings/src/lib.rs:2935-2939, crates/page-settings/src/lib.rs:1188-1201 (masked like echoMode Password), crates/unisic-kit/src/input.rs:744 (`TextField::masked`), crates/page-record/src/game.rs:180-193 (a new key looks again after 1.5 s) | done | `a_masked_field_draws_bullets_and_keeps_its_text_off_the_clipboard` (crates/unisic-kit/src/input.rs) |
| Game pictures from Wikipedia (gameArtWikipedia, off) | src/Settings.h:748, qml/pages/SettingsPage.qml:2925-2929, src/AppContext.cpp:2196 | crates/unisic-settings/src/defs.rs:151, crates/page-settings/src/lib.rs:2940-2946, crates/page-record/src/game.rs:262-268 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3727), `wikipedia_takes_the_article_or_a_search_hit_of_the_same_name` (crates/unisic-record/src/art.rs:487) |

### Clips: on screen and clip editor

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| On-screen indicator (clipIndicator, on) | src/Settings.h:710, qml/pages/SettingsPage.qml:2940-2944 | crates/unisic-settings/src/defs.rs:137, crates/page-settings/src/lib.rs:2924-2930, crates/page-record/src/osd.rs:113 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Indicator style (clipIndicatorStyle, pill, compact, dot, tinted), shown with the indicator | src/Settings.h:713, qml/pages/SettingsPage.qml:2946-2957 | crates/unisic-settings/src/defs.rs:138, crates/page-settings/src/lib.rs:2931-2936, crates/page-record/src/osd.rs:116 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Recording dot (clipStatusDot, off) | src/Settings.h:733, qml/pages/SettingsPage.qml:2960-2964 | crates/unisic-settings/src/defs.rs:146, crates/page-settings/src/lib.rs:2937-2943, crates/page-record/src/replay.rs:65 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Dot corner (clipStatusCorner, top-right), shown with the dot | src/Settings.h:734, qml/pages/SettingsPage.qml:2966-2976 | crates/unisic-settings/src/defs.rs:147, crates/page-settings/src/lib.rs:2944-2945, crates/page-record/src/replay.rs:66 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Indicator and dot preview, shown while either is on | qml/pages/SettingsPage.qml:2978-2983, qml/components/ClipOsdPreview.qml | crates/page-settings/src/lib.rs:2946, crates/page-settings/src/lib.rs:1148-1153 | done | none |
| Open saved replays in the clip editor (clipOpenReplay, off) | src/Settings.h:702, qml/pages/SettingsPage.qml:2993-2996 | crates/unisic-settings/src/defs.rs:132, crates/page-settings/src/lib.rs:2952-2957, crates/page-record/src/replay.rs:316 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Default frame (clipAspect, original, 16:9, 9:16, 1:1) | src/Settings.h:705, qml/pages/SettingsPage.qml:2999-3007 | crates/unisic-settings/src/defs.rs:134, crates/page-settings/src/lib.rs:2958-2963, crates/page-record/src/trim.rs:176 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Default clip size (clipShortSide, as recorded, 1080, 720, 480) | src/Settings.h:706, qml/pages/SettingsPage.qml:3011-3019 | crates/unisic-settings/src/defs.rs:135, crates/page-settings/src/lib.rs:2964-2969, crates/page-record/src/trim.rs:176 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |

### Across the four panes

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| "?" help popup with the longer explanation and why a row is greyed | qml/pages/SettingsPage.qml:1764-1765 (helpDetail on each row) | crates/page-settings/src/lib.rs:1276-1288, crates/page-settings/src/help.rs | done | `the_question_mark_opens_the_explanation_and_close_shuts_it` (crates/page-settings/src/lib.rs:3969), `the_rows_with_a_question_mark_are_the_ones_the_original_explains` (crates/page-settings/src/lib.rs:3957) |
| Dependent rows greyed or hidden by other settings (needs, shown) | qml/pages/SettingsPage.qml:1912, qml/pages/SettingsPage.qml:2030-2031, qml/pages/SettingsPage.qml:2401 | crates/page-settings/src/lib.rs:220, crates/page-settings/src/lib.rs:1268-1270 | done | `helpers` (crates/page-settings/src/lib.rs:3743), `a_switch_a_slider_and_a_dependent_row_change_the_file` (crates/page-settings/src/lib.rs:3837) |

### Notes

- **Instant replay buttons in Settings (partial, S):** `start`, `stop` and `save` exist in page-record, but page-record depends on page-settings (crates/page-record/Cargo.toml:17), so page-settings cannot call them directly. It needs a hook registered from `src/main.rs`, or a global the pane observes for the live status text.
- **Screenshot watermark (done):** `finish` stamps the capture once before the steps fan out (`crates/page-capture/src/after.rs:151-157`), with `stamp_image` in `crates/page-settings/src/watermark.rs:260`.
- **Capture overlay settings (partial, M):** toolbar position, icon size and guides only drive the preview. Each one needs its feature in the region overlay (crates/page-capture/src/region.rs).
- **Capture behavior switches (partial, S):** captureOnRelease, rememberRegion and measureCopyFormat are read by the overlay, doNotDisturbWhileCapturing by the capture (KDE's Inhibit, nothing elsewhere, as in the original). The includeCursor switch is greyed where the first screenshot backend is the portal (done); the Do not disturb switch still needs a capability check.
- **Capture delay (partial, S):** wait `captureDelayMs` in milliseconds below 1 s and round up above it, as `withDelay` does.
- **clipUpload (partial, S):** call the upload path after a clip is saved (crates/page-record/src/replay.rs:305-318).
- **Updater (partial and missing, L):** automatic checks, channel, Check now and the status, install and restart rows are all one subsystem; the original also has a script and self-update path per platform.
- **Statistics (missing, M):** counting captures into unisic.stats and the row with its two buttons.
- **Interface language (partial, L):** a translation system and catalogues for eight languages.
- **OCR engine rows (done):** Tesseract is loaded at run time through its C API (crates/unisic-ocr/src/tesseract.rs), so it is no link dependency.
- **MP4 encoder labels (partial, S):** probe VAAPI and NVENC as `unisic-record` already can (`hw_available`), and refuse an unavailable pick.
- **Smaller ones (S):** Start at login on Windows; the version row's build number, date and keyboard activation; Highlight the cursor's portal check.
- **Undetermined:** whether hiding hotkey rows instead of greying them matters on desktops with no shortcut backend; the binding test checks kinds and defaults, not clicks, so only includeCursor, watermarkEnabled and watermarkOpacity, the halo colour, help popups and the monitor are tested by interaction.

## Settings: page chrome, Editor, After capture, Notifications, Appearance, Hotkeys panes, hidden settings

Covers `qml/pages/SettingsPage.qml` page chrome (lines 1-1296) and the Editor, After capture, Notifications, Appearance and Hotkeys panes (rows and controls; the hotkey backends and the key recorder are another part), plus every setting no Settings row shows. Original paths are relative to `unisic/`, kit paths to `unisic-kit/`, port paths to the worktree. A property row is `done` only when the default and range match, the row sits where the original has it, and a feature reads the value.

### Page chrome

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Title "Settings" and subtitle | qml/pages/SettingsPage.qml:1029, qml/pages/SettingsPage.qml:1034 | crates/page-settings/src/lib.rs:923 | done | none |
| Category rail, 9 tabs with line icons | qml/pages/SettingsPage.qml:362-374, qml/pages/SettingsPage.qml:928, qml/pages/SettingsPage.qml:1113 | crates/page-settings/src/lib.rs:36-46, crates/page-settings/src/lib.rs:974, crates/page-settings/src/lib.rs:1070 | done | `search_lists_rows_and_a_result_opens_its_pane` (crates/page-settings/src/lib.rs:3895) |
| Developer tab only in a dev build | qml/pages/SettingsPage.qml:363-366 | crates/page-settings/src/lib.rs:52-54 | done | none |
| Section rail: the open pane's group titles, current one marked, click scrolls | qml/pages/SettingsPage.qml:174-235 | crates/page-settings/src/lib.rs:1011, crates/page-settings/src/lib.rs:1048, crates/page-settings/src/lib.rs:1070-1094 | done | none |
| Search field, results list across all panes | qml/pages/SettingsPage.qml:101-149, qml/pages/SettingsPage.qml:260, qml/pages/SettingsPage.qml:1060 | crates/page-settings/src/lib.rs:532-553 (rows and groups not drawn are skipped, as collectRows at qml/pages/SettingsPage.qml:310-316), crates/page-settings/src/lib.rs:2210-2266 | done | `typing_in_the_search_field_filters` (crates/page-settings/src/lib.rs:4120) |
| "No settings match" empty state | qml/pages/SettingsPage.qml:1215 | crates/page-settings/src/lib.rs:2181-2186 | done | none |
| Jump to a result: opens the pane, marks the row 4 s, scrolls to it | qml/pages/SettingsPage.qml:146-149, qml/pages/SettingsPage.qml:236-259, qml/pages/SettingsPage.qml:507-519, qml/pages/SettingsPage.qml:587 | crates/page-settings/src/lib.rs:1024-1043, crates/page-settings/src/lib.rs:1575-1598 | done | `search_lists_rows_and_a_result_opens_its_pane` (crates/page-settings/src/lib.rs:4304), `a_result_below_the_fold_scrolls_its_row_into_view` (crates/page-settings/src/lib.rs:4324) |
| Import settings button | qml/pages/SettingsPage.qml:1068 | crates/page-settings/src/lib.rs:870-898, crates/page-settings/src/lib.rs:964 | done | `import_and_export_round_trip_and_report` (crates/page-settings/src/lib.rs:4070) |
| Export settings button | qml/pages/SettingsPage.qml:1075 | crates/page-settings/src/lib.rs:778-790, crates/page-settings/src/lib.rs:968 | done | `import_and_export_round_trip_and_report` (crates/page-settings/src/lib.rs:4070) |
| "Settings can't be saved" warning with the chown command | qml/pages/SettingsPage.qml:1085-1108 | crates/page-settings/src/lib.rs:2260-2273 | done | `an_unwritable_folder_is_reported_and_nothing_is_lost` (crates/unisic-settings/src/tests.rs:126) |
| "?" badge opens the help dialog (summary, detail, reason) | qml/pages/SettingsPage.qml:286, qml/pages/SettingsPage.qml:593-633 | crates/page-settings/src/lib.rs:1781-1830 (modal: it takes the keyboard, Escape closes it, Tab goes round its buttons) | done | `the_question_mark_opens_the_explanation_and_close_shuts_it` (crates/page-settings/src/lib.rs:4348), `escape_closes_the_explanation_and_tab_stays_in_it` (crates/page-settings/src/lib.rs:4361) |
| "?" only on rows the original explains | qml/pages/SettingsPage.qml:494 | crates/page-settings/src/help.rs, crates/page-settings/src/lib.rs:1277 | done | `the_rows_with_a_question_mark_are_the_ones_the_original_explains` (crates/page-settings/src/lib.rs:3957) |
| Unavailable rows greyed with a one-line reason | qml/pages/SettingsPage.qml:481-494 | crates/page-settings/src/lib.rs:1330, crates/page-settings/src/lib.rs:3556 | done | `the_probes_and_the_monitor_follow_the_original` (crates/page-settings/src/lib.rs:3981) |
| Keyboard focus on rail items and "?" badges (Tab, Space, Enter) | qml/pages/SettingsPage.qml:985-988, qml/pages/SettingsPage.qml:624-631 | crates/page-settings/src/lib.rs:1059, crates/page-settings/src/lib.rs:1099, crates/unisic-kit/src/kit.rs:953 (search results too, crates/page-settings/src/lib.rs:2293) | done | `tab_reaches_buttons_and_switches_but_not_a_disabled_one` (crates/unisic-kit/src/kit.rs:1730, the same `tab_stop`); manual: virtual KWin, the ring on the Editor and Developer nav rows |
| Enter or a press elsewhere leaves a text field | qml/pages/SettingsPage.qml:32-40, qml/pages/SettingsPage.qml:5334-5351 | crates/unisic-kit/src/input.rs:23-28, crates/page-settings/src/lib.rs:2459-2466 | done | `enter_or_a_press_elsewhere_leaves_a_text_field` (crates/page-settings/src/lib.rs:4553) |
| Pane keeps its scroll position across tab switches | qml/pages/SettingsPage.qml:164-172 | crates/page-settings/src/lib.rs:380 (one ScrollHandle per pane) | done | none |
| Drops and Ctrl+V off while a Settings dialog is up | qml/pages/SettingsPage.qml:73 | crates/page-settings/src/lib.rs:564 (`modal_open`: a row's help), src/main.rs:79-90, src/main.rs:409 | done (the background-model delete confirmation does not exist in the port) | manual: a row's help up, a dropped file opens nothing |

### Editor pane: settings

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| `editorLayout` (default `panels`) | src/Settings.h:818, qml/pages/SettingsPage.qml:3058, qml/EditorWindow.qml:59 | crates/unisic-settings/src/defs.rs:179, crates/page-settings/src/lib.rs:2978, crates/page-edit/src/editor/window.rs:38-41 | done | none |
| `editorStrokeColor` (default `#FF4757`), five swatches | src/Settings.h:577, qml/pages/SettingsPage.qml:3071-3083, qml/EditorWindow.qml:2388 | crates/unisic-settings/src/defs.rs:81, crates/page-settings/src/lib.rs:2985, crates/unisic-tools/src/memory.rs:58-84, crates/unisic-tools/src/memory.rs:88-105 | done | `tools_and_colours_change_the_file` (crates/page-settings/src/lib.rs:3866), `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| `editorStrokeWidth` (default `4`, 1-64 px) | src/Settings.h:578, qml/pages/SettingsPage.qml:3089-3099, qml/EditorWindow.qml:2389 | crates/unisic-settings/src/defs.rs:82, crates/page-settings/src/lib.rs:2986, crates/unisic-tools/src/memory.rs:58-84, crates/unisic-tools/src/memory.rs:88-105 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699), `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| `editorFontSize` (default `22`, 8-144 px) | src/Settings.h:586, qml/pages/SettingsPage.qml:3103-3113, qml/EditorWindow.qml:2391 | crates/unisic-settings/src/defs.rs:85, crates/page-settings/src/lib.rs:2987, crates/unisic-tools/src/memory.rs:58-84, crates/unisic-tools/src/memory.rs:88-105 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699), `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| `editorResetColors` (default `false`) | src/Settings.h:603, qml/pages/SettingsPage.qml:3117-3121, qml/EditorWindow.qml:2412 | crates/unisic-settings/src/defs.rs:97, crates/page-settings/src/lib.rs:2994, crates/unisic-tools/src/memory.rs:90-94 | done | `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| `editorResetTools` (default `false`) | src/Settings.h:604, qml/pages/SettingsPage.qml:3124-3128, qml/EditorWindow.qml:2413 | crates/unisic-settings/src/defs.rs:98, crates/page-settings/src/lib.rs:3001, crates/unisic-tools/src/memory.rs:90-94 | done | `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| `hiddenTools` (default empty), one switch per hideable tool | src/Settings.h:617, qml/pages/SettingsPage.qml:3146-3170, qml/EditorWindow.qml:318, qml/OverlayWindow.qml:167 | crates/unisic-settings/src/defs.rs:103, crates/page-settings/src/lib.rs:3005-3028, crates/page-settings/src/lib.rs:3067-3068, crates/unisic-tools/src/tools.rs:307-320, crates/page-edit/src/editor/window.rs:215, crates/page-edit/src/editor/window.rs:393 | done | `tools_and_colours_change_the_file` (crates/page-settings/src/lib.rs:3866), `an_open_editor_follows_the_layout_the_hidden_tools_and_the_format` (crates/page-edit/src/editor/window.rs:1048) |
| `editorIconStyle` (default `custom`) | src/Settings.h:812, qml/pages/SettingsPage.qml:3263-3271, qml/EditorWindow.qml:1036-1037 | crates/unisic-settings/src/defs.rs:178, crates/page-settings/src/lib.rs:3036, crates/page-settings/src/lib.rs:1143, crates/unisic-tools/src/tools.rs:252-261 | done | `a_tool_icon_name_is_kept_in_the_map_and_dropped_when_emptied` (crates/page-settings/src/lib.rs:3938), `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:405) |
| `editorToolIcons` (default empty), per-tool freedesktop name | src/Settings.h:820, qml/pages/SettingsPage.qml:3282, qml/EditorWindow.qml:1036, qml/OverlayWindow.qml:758 | crates/unisic-settings/src/defs.rs:180, crates/page-settings/src/lib.rs:3040-3064, crates/page-settings/src/lib.rs:1198, crates/unisic-tools/src/tools.rs:252-261 | done | `a_tool_icon_name_is_kept_in_the_map_and_dropped_when_emptied` (crates/page-settings/src/lib.rs:3938), `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:405) |

### Editor pane: controls

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| "Editor tools" note | qml/pages/SettingsPage.qml:3142 | crates/page-settings/src/lib.rs:3008 | done | none |
| Icon-name override rows only when the style is System | qml/pages/SettingsPage.qml:3275-3283 | crates/page-settings/src/lib.rs:3037, crates/page-settings/src/lib.rs:3064 | done | `a_tool_icon_name_is_kept_in_the_map_and_dropped_when_emptied` (crates/page-settings/src/lib.rs:3938) |
| Background removal group (download, cancel, delete model, error) | qml/pages/SettingsPage.qml:3179-3250, qml/pages/SettingsPage.qml:296-303 | crates/page-settings/src/lib.rs:3058, crates/page-settings/src/lib.rs:3486, crates/page-settings/src/lib.rs:1640 (the delete confirmation), crates/unisic-ocr/src/background.rs:189 | done | `background_removal_shows_on_linux_and_its_delete_asks_first` (crates/page-settings/src/lib.rs:4062), `the_status_lines_say_what_is_there_and_what_comes_with_the_download` (crates/unisic-ocr/src/background.rs:618), `a_download_is_kept_only_with_the_pinned_size_and_hash` (crates/unisic-ocr/src/background.rs:628) |

### After capture pane: settings

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| `autoSave` (default `true`) | src/Settings.h:434, qml/pages/SettingsPage.qml:3371-3375, src/AppContext.cpp:4086 | crates/unisic-settings/src/defs.rs:11, crates/page-settings/src/lib.rs:3084, crates/page-capture/src/lib.rs:42 | done | `defaults_are_the_originals` (crates/unisic-settings/src/tests.rs:12) |
| `copyToClipboard` (default `true`) | src/Settings.h:435, qml/pages/SettingsPage.qml:3378-3382 | crates/unisic-settings/src/defs.rs:12, crates/page-settings/src/lib.rs:3091, crates/page-capture/src/lib.rs:43 | done | `defaults_are_the_originals` (crates/unisic-settings/src/tests.rs:12) |
| `uploadAfterCapture` (default `false`) | src/Settings.h:437, qml/pages/SettingsPage.qml:3385-3389 | crates/unisic-settings/src/defs.rs:14, crates/page-settings/src/lib.rs:3098, crates/page-capture/src/lib.rs:44, crates/page-capture/src/after.rs:144-146 | done | `defaults_are_the_originals` (crates/unisic-settings/src/tests.rs:12) |
| `openEditor` (default `true`) | src/Settings.h:436, qml/pages/SettingsPage.qml:3392-3396 | crates/unisic-settings/src/defs.rs:13, crates/page-settings/src/lib.rs:3099, crates/page-capture/src/lib.rs:46, crates/page-capture/src/after.rs:147-149 | done | `defaults_are_the_originals` (crates/unisic-settings/src/tests.rs:12) |
| `externalActionCommand` (default empty) | src/Settings.h:566, qml/pages/SettingsPage.qml:3415-3426, src/AppContext.cpp:5056 | crates/unisic-settings/src/defs.rs:79, crates/page-settings/src/lib.rs:3134, crates/page-capture/src/action.rs:25 (read on each capture), crates/unisic-after/src/action.rs:53 (split as QProcess::splitCommand, `$input` and `$output` filled in), crates/unisic-settings/src/lib.rs:387 | done | `the_output_is_a_new_name_beside_the_input` (crates/unisic-after/src/action.rs:193), `a_command_splits_as_qprocess_does` (crates/unisic-after/src/action.rs:185), `import_reads_the_originals_file_and_its_old_keys` (crates/unisic-settings/src/tests.rs:174) |
| `externalActionTimeoutSec` (default `120`, 10-3600 s) | src/Settings.h:573, src/actions/ExternalActionRunner.h:22-23, qml/pages/SettingsPage.qml:3430-3444, src/AppContext.cpp:5061 | crates/unisic-settings/src/defs.rs:80, crates/unisic-settings/src/lib.rs:191-192, crates/page-settings/src/lib.rs:3141, crates/page-capture/src/action.rs:31 (the run's ceiling) | done | `a_hung_program_is_stopped_and_a_scratch_input_always_goes` (crates/unisic-after/src/action.rs:232), `setters_clamp_and_report_change` (crates/unisic-settings/src/tests.rs:35) |
| `externalActionEnabled` (default `false`), enabled only with a command | src/Settings.h:564, qml/pages/SettingsPage.qml:3448-3453, src/AppContext.cpp:5055 | crates/unisic-settings/src/defs.rs:78, crates/page-settings/src/lib.rs:3142, crates/page-capture/src/action.rs:27, crates/unisic-settings/src/lib.rs:387-417 | done | `the_program_runs_four_at_a_time_and_its_file_is_not_trashed_meanwhile` (crates/page-capture/src/action.rs:127), `import_reads_the_originals_file_and_its_old_keys` (crates/unisic-settings/src/tests.rs:174) |
| `afterUploadCopyLink` (default `true`) | src/Settings.h:555, qml/pages/SettingsPage.qml:3468-3472 | crates/unisic-settings/src/defs.rs:71, crates/page-settings/src/lib.rs:3134, crates/page-capture/src/upload.rs:113, crates/unisic-upload/src/lib.rs:234 | done | `failure_chain_and_links` (crates/unisic-upload/src/tests.rs:461) |
| `afterUploadOpenInBrowser` (default `false`) | src/Settings.h:556, qml/pages/SettingsPage.qml:3475-3479, src/AppContext.cpp:4278 | crates/unisic-settings/src/defs.rs:72, crates/page-settings/src/lib.rs:3141, crates/page-capture/src/upload.rs:121, crates/page-servers/src/sources.rs:198 | done | none |
| `afterUploadShortenUrl` (default `false`) | src/Settings.h:557, qml/pages/SettingsPage.qml:3482-3486, src/AppContext.cpp:4291 | crates/unisic-settings/src/defs.rs:73, crates/page-settings/src/lib.rs:3148, crates/unisic-upload/src/lib.rs:235, crates/unisic-upload/src/lib.rs:595 | done | `failure_chain_and_links` (crates/unisic-upload/src/tests.rs:461) |
| `linkShortener` (default `isgd`), enabled only when shortening | src/Settings.h:559, qml/pages/SettingsPage.qml:3489-3505, src/AppContext.cpp:4298 | crates/unisic-settings/src/defs.rs:75, crates/page-settings/src/lib.rs:3155, crates/unisic-upload/src/lib.rs:236 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| `afterUploadTrashFile` (default `false`) | src/Settings.h:558, qml/pages/SettingsPage.qml:3509-3513, src/AppContext.cpp:4230 | crates/unisic-settings/src/defs.rs:74, crates/page-settings/src/lib.rs:3162, crates/page-capture/src/upload.rs:150-160, crates/unisic-history/src/lib.rs:368 | done (the guard for an action still running on the path waits for the action runner, gap 17) | `an_unsaved_capture_and_a_trashed_upload_keep_their_entry_for_the_link` (crates/unisic-history/src/lib.rs:740), `an_uploaded_file_moved_out_leaves_its_entry_with_the_link_alone` (crates/unisic-history/src/lib.rs:585) |
| `saveDirectory` (default Pictures/Unisic) | src/Settings.h:431, qml/pages/SettingsPage.qml:3535-3549 | crates/unisic-settings/src/defs.rs:9, crates/unisic-settings/src/lib.rs:204, crates/page-settings/src/lib.rs:3169, crates/page-capture/src/lib.rs:47 | partial (default is ~/Pictures/Unisic-gpui, on purpose so the two apps do not share a folder) | `defaults_are_the_originals` (crates/unisic-settings/src/tests.rs:12) |
| `videoSaveDirectory` (default Movies/Unisic) | src/Settings.h:432-433, qml/pages/SettingsPage.qml:3556-3570 | crates/unisic-settings/src/defs.rs:10, crates/page-settings/src/lib.rs:3171, crates/page-record/src/session.rs:234 | partial (default from `default_video_save_dir`, a -gpui folder like saveDirectory) | none |
| `imageFormat` (default `png`; png, jpg, webp, gif) | src/Settings.h:508, qml/pages/SettingsPage.qml:3576-3584 | crates/unisic-settings/src/defs.rs:48, crates/page-settings/src/lib.rs:3178, crates/page-capture/src/lib.rs:51, crates/unisic-after/src/save.rs:50 | done | `each_format_decodes_as_itself` (crates/unisic-after/src/save.rs:240) |
| `imageQuality` (default `90`, 10-100) | src/Settings.h:509, qml/pages/SettingsPage.qml:3588-3596, src/AppContext.cpp:5897 | crates/unisic-settings/src/defs.rs:49, crates/page-settings/src/lib.rs:3185, crates/page-capture/src/lib.rs:52 | done | `setters_clamp_and_report_change` (crates/unisic-settings/src/tests.rs:35) |
| `filenameTemplate` (default `Unisic_%date%_%time%`) | src/Settings.h:528, qml/pages/SettingsPage.qml:3605-3624, src/AppContext.cpp:5825 | crates/unisic-settings/src/defs.rs:55, crates/page-settings/src/lib.rs:3192, crates/page-capture/src/lib.rs:49, crates/unisic-settings/src/filename.rs:128 | done | `the_variable_bar_types_a_token_into_the_focused_template` (crates/page-settings/src/lib.rs:4044) |
| `openAfterSave` (default `false`) | src/Settings.h:554, qml/pages/SettingsPage.qml:3665-3669, src/AppContext.cpp:6071 | crates/unisic-settings/src/defs.rs:70, crates/page-settings/src/lib.rs:3202, crates/page-capture/src/after.rs:189-191, crates/page-capture/src/after.rs:224-226 | done | manual: opens the desktop's viewer |
| `askWhereToSave` (default `false`) | src/Settings.h:856, qml/pages/SettingsPage.qml:3672-3676, src/AppContext.cpp:4086 | crates/unisic-settings/src/defs.rs:190, crates/page-settings/src/lib.rs:3209, crates/unisic-shell/src/store.rs:44, crates/page-capture/src/after.rs:160-174, crates/unisic-after/src/save.rs:155 | done | `a_chosen_file_is_replaced_and_a_changed_name_never_replaces_one` (crates/unisic-after/src/save.rs:373), manual: needs the file dialog portal |
| `dateSubfolders` (default `false`) | src/Settings.h:862, qml/pages/SettingsPage.qml:3679-3683, src/AppContext.cpp:4091, src/record/GifRecorder.cpp:951 | crates/unisic-settings/src/defs.rs:192, crates/page-settings/src/lib.rs:3216, crates/page-capture/src/lib.rs:48, crates/page-record/src/session.rs:292-296 | done | `a_gif_goes_where_a_video_goes_in_its_month` (crates/page-record/src/session.rs:448) |
| `stripMetadata` (default `true`) | src/Settings.h:859, qml/pages/SettingsPage.qml:3686-3690, src/AppContext.cpp:6020 | crates/unisic-settings/src/defs.rs:191, crates/page-settings/src/lib.rs:3223, crates/unisic-after/src/save.rs:25 | done (the encoder gets pixels only, so nothing is ever written; with the switch off a picture opened in the editor also loses its text and DPI, which the original kept) | `a_saved_file_carries_no_metadata` (crates/unisic-after/src/save.rs:296) |
| `watchFolder` (default empty) | src/Settings.h:561, qml/pages/SettingsPage.qml:3703-3719, src/upload/UploadSources.cpp:76 | crates/unisic-settings/src/defs.rs:76, crates/page-settings/src/lib.rs:3234, crates/unisic-upload/src/lib.rs:238, crates/page-servers/src/sources.rs:41 | done | `hands_over_new_files_once_they_hold_still` (crates/unisic-upload/src/watch.rs:116) |
| `convertIncoming` (default `false`) | src/Settings.h:515, qml/pages/SettingsPage.qml:3747-3751, src/editor/EditorSession.cpp:108 | crates/unisic-settings/src/defs.rs:50, crates/page-settings/src/lib.rs:3248, crates/page-edit/src/editor/window.rs:1003-1007 | done | `a_save_follows_the_format_the_name_template_and_convert_incoming` (crates/page-edit/src/editor/window.rs:1072) |
| `autoConvertLarge` (default `false`) | src/Settings.h:519, qml/pages/SettingsPage.qml:3754-3758, src/AppContext.cpp:5925 | crates/unisic-settings/src/defs.rs:51, crates/page-settings/src/lib.rs:3255, crates/page-capture/src/lib.rs:65, crates/page-capture/src/after.rs:120-127, crates/unisic-after/src/save.rs:191 | done | `a_large_file_is_converted_only_when_that_makes_it_smaller` (crates/unisic-after/src/save.rs:415) |
| `autoConvertOverMb` (default `5`, 1-50), greyed until autoConvertLarge | src/Settings.h:520, qml/pages/SettingsPage.qml:3761-3769, src/AppContext.cpp:5931 | crates/unisic-settings/src/defs.rs:52, crates/page-settings/src/lib.rs:3256-3261, crates/page-capture/src/lib.rs:65 | done | `a_large_file_is_converted_only_when_that_makes_it_smaller` (crates/unisic-after/src/save.rs:415) |
| `autoConvertFormat` (default `webp`), greyed until autoConvertLarge | src/Settings.h:521, qml/pages/SettingsPage.qml:3773-3782, src/AppContext.cpp:5927 | crates/unisic-settings/src/defs.rs:53, crates/page-settings/src/lib.rs:3262-3263, crates/page-capture/src/lib.rs:65 | done | `a_large_file_is_converted_only_when_that_makes_it_smaller` (crates/unisic-after/src/save.rs:415) |
| `uploadFormat` (default empty = same as saved) | src/Settings.h:527, qml/pages/SettingsPage.qml:3786-3797, src/AppContext.cpp:5915 | crates/unisic-settings/src/defs.rs:54, crates/page-settings/src/lib.rs:3270, crates/unisic-after/src/template.rs:98, crates/page-capture/src/upload.rs:82-100, crates/page-servers/src/sources.rs:107-121, crates/unisic-after/src/save.rs:62-101 | done (an animated GIF, WebP or PNG goes as it is) | `an_upload_ends_in_the_history_entry_in_the_upload_format` (crates/page-capture/src/upload.rs:248), `a_still_goes_up_in_the_upload_format_and_the_rest_as_it_is` (crates/unisic-after/src/save.rs:332) |

### After capture pane: controls

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| "Each capture" note | qml/pages/SettingsPage.qml:3365 | crates/page-settings/src/lib.rs:3075-3077 | done | none |
| "Run a program" note with $input and $output | qml/pages/SettingsPage.qml:3409 | crates/page-settings/src/lib.rs:3105-3107 | done | none |
| "Run after capture" enabled only when the command is not blank | qml/pages/SettingsPage.qml:3452 | crates/page-settings/src/lib.rs:3122 (`.live("externalActionCommand")`) | done | none |
| Save folder and recordings folder "Open" buttons | qml/pages/SettingsPage.qml:3548-3570 | crates/page-settings/src/lib.rs:1174-1186 | done | none |
| Filename preview line (next file name) | qml/pages/SettingsPage.qml:3649-3660 | crates/page-settings/src/lib.rs:3193, crates/page-settings/src/lib.rs:1155-1157 | done | `a_template_becomes_a_safe_file_name` (crates/unisic-settings/src/filename.rs:182) |
| Token bar for the template field | qml/pages/SettingsPage.qml:3611-3648 | crates/page-settings/src/lib.rs:1362-1376, crates/page-settings/src/lib.rs:2077-2123, crates/page-settings/src/lib.rs:2306 | done | `the_variable_bar_types_a_token_into_the_focused_template` (crates/page-settings/src/lib.rs:4498) |
| "This is not a folder" warning under Watched folder | qml/pages/SettingsPage.qml:3722-3727 | crates/page-settings/src/lib.rs:3234 | done | `the_probes_and_the_monitor_follow_the_original` (crates/page-settings/src/lib.rs:3981) |
| "Image conversion" note | qml/pages/SettingsPage.qml:3739-3742 | crates/page-settings/src/lib.rs:3239-3241 | done | none |

### Notifications pane: settings

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| `showNotifications` (default `true`), master switch | src/Settings.h:546, qml/pages/SettingsPage.qml:3863-3872, src/AppContext.cpp:2918 | crates/unisic-settings/src/defs.rs:64, crates/page-settings/src/lib.rs:3365, crates/page-capture/src/after.rs:196, crates/unisic-kit/src/feedback.rs:34 | done | `the_master_switch_silences_both_and_a_fullscreen_app_only_the_card` (crates/page-capture/src/after.rs:213) |
| `showCapturePopup` (default `true`), greyed when notifications are off | src/Settings.h:774, qml/pages/SettingsPage.qml:3875-3887, src/AppContext.cpp:5757 | crates/unisic-settings/src/defs.rs:167, crates/page-settings/src/lib.rs:3366-3372, crates/page-capture/src/lib.rs:58, crates/page-capture/src/after.rs:196 | done | `a_greyed_row_names_a_missing_capability_not_a_switched_off_setting` (crates/page-settings/src/lib.rs:4080) |
| `capturePopupStyle` (default `casual`, 5 styles) | src/Settings.h:777, qml/pages/SettingsPage.qml:3895-3904 | crates/unisic-settings/src/defs.rs:169, crates/page-settings/src/lib.rs:3297, crates/page-capture/src/lib.rs:62, crates/page-capture/src/card.rs:64 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| `capturePopupPosition` (default `bottom-right`, 6 places) | src/Settings.h:775, qml/pages/SettingsPage.qml:3916-3925 | crates/unisic-settings/src/defs.rs:171, crates/page-settings/src/lib.rs:3375, crates/page-capture/src/lib.rs:56, crates/page-capture/src/card.rs:128-129 | done | `the_margin_is_kept_outside_the_gutter_and_centres_are_centred` (crates/page-capture/src/card.rs:636) |
| `capturePopupMargin` (default `8`, 0-400 px) | src/Settings.h:784, qml/pages/SettingsPage.qml:3930-3941 | crates/unisic-settings/src/defs.rs:174, crates/page-capture/src/lib.rs:58, crates/page-capture/src/card.rs:130 | done | `the_margin_is_kept_outside_the_gutter_and_centres_are_centred` (crates/page-capture/src/card.rs:636) |
| `capturePopupDurationSec` (default `8`, 0-600 s, 0 stays) | src/Settings.h:778, qml/pages/SettingsPage.qml:3946-3957, src/notify/DesktopNotifier.cpp:133 | crates/unisic-settings/src/defs.rs:170, crates/page-settings/src/lib.rs:3318, crates/page-capture/src/card.rs:91 | done | none |
| `muteOnFullscreen` (default `false`) | src/Settings.h:799, qml/pages/SettingsPage.qml:3962-3966, src/AppContext.cpp:5763 | crates/unisic-settings/src/defs.rs:174, crates/page-settings/src/lib.rs:3407, crates/page-capture/src/after.rs:196 | done | `the_master_switch_silences_both_and_a_fullscreen_app_only_the_card` (crates/page-capture/src/after.rs:213) |
| `hiddenNotifActions` (default empty) | src/Settings.h:789, qml/components/UNotifPreview.qml | crates/unisic-settings/src/defs.rs:172, crates/page-settings/src/notif.rs:239, crates/page-capture/src/lib.rs:63 | done | `the_card_preview_hides_a_button_on_a_click_and_moves_it_on_a_drag` (crates/page-settings/src/lib.rs:4023) |
| `notificationActionOrder` (default `edit,copy,link,qr,folder,upload,ocr,trim,delete`) | src/Settings.h:793, qml/components/UNotifPreview.qml | crates/unisic-settings/src/defs.rs:173, crates/page-settings/src/notif.rs:239, crates/page-capture/src/lib.rs:64 | done | `the_card_preview_hides_a_button_on_a_click_and_moves_it_on_a_drag` (crates/page-settings/src/lib.rs:4023) |
| `captureSound` (default `shutter`) | src/Settings.h:468, qml/pages/SettingsPage.qml:3978-4004, src/AppContext.cpp:5129 | crates/unisic-settings/src/defs.rs:24, crates/page-settings/src/lib.rs:3337 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3770), manual: needs real audio |
| `recordingSound` (default `ding`) | src/Settings.h:471, qml/pages/SettingsPage.qml:4031-4044, src/AppContext.cpp:5134 | crates/unisic-settings/src/defs.rs:25, crates/page-settings/src/lib.rs:3344 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3770), manual: needs real audio |
| `recordStartSound` (default `beep`) | src/Settings.h:474, qml/pages/SettingsPage.qml:4071-4084, src/AppContext.cpp:2376 | crates/unisic-settings/src/defs.rs:26, crates/page-settings/src/lib.rs:3351 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3770), manual: needs real audio |
| `soundVolume` (default `75`, 0-100 %) | src/Settings.h:853, qml/pages/SettingsPage.qml:4112-4120, src/AppContext.cpp:2377 | crates/unisic-settings/src/defs.rs:189, crates/page-settings/src/lib.rs:3358 | done | `the_player_gets_the_originals_role_and_volume_flags` (crates/unisic-shell/src/sound.rs:219) |

### Notifications pane: controls

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Live card preview, shown with the own card on | qml/pages/SettingsPage.qml:3848-3851 | crates/page-settings/src/lib.rs:3388-3391 (`.shown("showCapturePopup,?custom-card")`), crates/page-settings/src/notif.rs:239 | done | `the_card_preview_hides_a_button_on_a_click_and_moves_it_on_a_drag` (crates/page-settings/src/lib.rs:4023) |
| Click a preview button to hide it, drag to reorder | qml/components/UNotifPreview.qml | crates/page-settings/src/notif.rs:239 | done | `the_card_preview_hides_a_button_on_a_click_and_moves_it_on_a_drag` (crates/page-settings/src/lib.rs:4023) |
| Card rows hidden when showCapturePopup is off | qml/pages/SettingsPage.qml:3891, qml/pages/SettingsPage.qml:3912, qml/pages/SettingsPage.qml:3929, qml/pages/SettingsPage.qml:3945, qml/pages/SettingsPage.qml:3961 | crates/page-settings/src/lib.rs:3297-3325 (`.shown("showCapturePopup")`) | done | none |
| Notification rows greyed without a notification path | qml/pages/SettingsPage.qml:3867, qml/pages/SettingsPage.qml:3879, qml/pages/SettingsPage.qml:3892 | crates/page-settings/src/lib.rs:269-271 (`?notifier`: a notification server or the own card), crates/page-settings/src/lib.rs:3393-3407 (the master switch, the card switch, style and position, each with the original's reason) | done | `a_greyed_row_names_a_missing_capability_not_a_switched_off_setting` (crates/page-settings/src/lib.rs:4134); manual: virtual KWin, every row live where both paths exist; a desktop with neither was not tried |
| Sound preview button | qml/pages/SettingsPage.qml:4008-4012 | crates/page-settings/src/lib.rs:2123-2142, crates/unisic-shell/src/sound.rs:108-111 | done | manual: needs real audio |
| "Add custom sound" button and custom sounds in the list | qml/pages/SettingsPage.qml:4014-4027, src/AppContext.cpp:5277 | crates/page-settings/src/lib.rs:507-514, crates/page-settings/src/lib.rs:807-827, crates/unisic-shell/src/sound.rs:36-61 | done | `a_custom_sound_is_copied_beside_the_others_and_only_wav_or_ogg_are_listed` (crates/unisic-shell/src/sound.rs:237) |

### Appearance pane: settings

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| `themeName` (default `system`) | unisic-kit/src/theme/ThemeController.cpp:24, qml/pages/SettingsPage.qml:4160-4168 | crates/unisic-settings/src/defs.rs:195, crates/page-settings/src/lib.rs:3369, crates/page-settings/src/lib.rs:1841-1870, crates/unisic-kit/src/settings.rs:84 | done | `the_theme_setting_repaints_the_tokens_at_once` (crates/page-settings/src/lib.rs:3881) |
| `useSystemDecoration` (default `false`) | src/Settings.h:828, qml/pages/SettingsPage.qml:4207-4211, qml/Main.qml:24 | crates/unisic-settings/src/defs.rs:182, crates/page-settings/src/lib.rs:3392, src/main.rs:307-311, src/main.rs:633-648 | done (the main window asks for server decorations at open and on a change; the editor and trim windows are their parts' rows) | `the_settings_hold_what_the_shell_changes` (crates/unisic-shell/src/store.rs:130) |
| `trayIconPath` (default empty = app icon) | src/Settings.h:835, qml/pages/SettingsPage.qml:4300-4387, src/AppContext.cpp:7514 | crates/unisic-settings/src/defs.rs:184, crates/page-settings/src/lib.rs:1745-1820, crates/unisic-shell/src/lib.rs:337 | done | `the_tray_picture_follows_the_path_and_the_scheme` (crates/unisic-shell/src/tray.rs:399) |
| `hiddenTrayItems` (default empty) | src/Settings.h:841, qml/pages/SettingsPage.qml:4405-4500, src/AppContext.cpp:7228 | crates/unisic-settings/src/defs.rs:185, crates/page-settings/src/lib.rs:1687-1740, crates/unisic-shell/src/store.rs:35 | done | `menu_layout_hides_disables_and_separates` (crates/unisic-shell/src/tray.rs:520) |

### Appearance pane: controls

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Theme note ("System follows your desktop") | qml/pages/SettingsPage.qml:4174 | crates/page-settings/src/lib.rs:3370 | done | none |
| "Open themes folder" button | qml/pages/SettingsPage.qml:4185 | crates/page-settings/src/lib.rs:3376, crates/page-settings/src/lib.rs:2052 | done | none |
| "Reload" button | qml/pages/SettingsPage.qml:4186 | crates/page-settings/src/lib.rs:3377, crates/page-settings/src/lib.rs:2035 | done | none |
| Theme files reload live while edited | unisic-kit/src/theme/ThemeController.cpp:307-310 | crates/unisic-settings/src/themes.rs:338-457, crates/unisic-shell/src/lib.rs:330-366 (see Themes and window decoration) | done | `the_watch_wakes_for_theme_files_the_folder_and_kdeglobals` (crates/unisic-settings/src/themes.rs:614) |
| Broken theme files listed in red | qml/pages/SettingsPage.qml:4191-4194 | crates/page-settings/src/lib.rs:1240, crates/page-settings/src/lib.rs:3491 | done | `rejected_theme_files_are_listed_and_a_new_read_of_the_folder_reaches_the_page` (crates/page-settings/src/lib.rs:4008) |
| Decoration note | qml/pages/SettingsPage.qml:4216 | crates/page-settings/src/lib.rs:3393 | done | none |
| Tray icon tiles: default, bundled, own files, chosen one framed | qml/pages/SettingsPage.qml:4232-4370 | crates/page-settings/src/lib.rs:1745-1800 | done | `a_tray_icon_is_copied_under_a_free_name_and_listed_by_its_stem` (crates/page-settings/src/lib.rs:3809) |
| "Add an icon (copies it here)" tile | qml/pages/SettingsPage.qml:4376 | crates/page-settings/src/lib.rs:1798, crates/page-settings/src/lib.rs:1813 | done | `a_tray_icon_is_copied_under_a_free_name_and_listed_by_its_stem` (crates/page-settings/src/lib.rs:3809) |
| "Open folder with icons" button | qml/pages/SettingsPage.qml:4384 | crates/page-settings/src/lib.rs:3408, crates/page-settings/src/lib.rs:2039-2041 | done | none |
| "Reset" shown only with a custom icon | qml/pages/SettingsPage.qml:4386-4387 | crates/page-settings/src/lib.rs:2020, crates/page-settings/src/lib.rs:2049-2050 | done | none |
| Tray menu list: lock on fixed rows, struck-through hidden rows, group dividers | qml/pages/SettingsPage.qml:4399-4500 | crates/page-settings/src/lib.rs:3415-3419, crates/page-settings/src/lib.rs:1687-1740 | done | `menu_layout_hides_disables_and_separates` (crates/unisic-shell/src/tray.rs:520) |

### Hotkeys pane: settings

Linux defaults from `src/hotkeys/HotkeyDefaults.h:26-33` (Windows ones at :17-24), the same in `crates/unisic-settings/src/defs.rs`. A key absent from the file is the default; `""` is an action the user left unbound and stays unbound. The hidden `hotkeyEmergencyStop` (default `Ctrl+Escape`) has no row.

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| `hotkeyFullScreen` (default `Meta+Shift+1`) | src/Settings.h:483, qml/pages/SettingsPage.qml:4633-4638 | crates/unisic-settings/src/defs.rs:34, crates/page-settings/src/lib.rs:3501 | done | `hotkeys_default_to_the_originals_and_an_unbound_one_stays_unbound` (crates/unisic-settings/src/tests.rs:29) |
| `hotkeyRegion` (default `Meta+Shift+2`) | src/Settings.h:484, qml/pages/SettingsPage.qml:4642-4647 | crates/unisic-settings/src/defs.rs:35, crates/page-settings/src/lib.rs:3502 | done | `hotkeys_default_to_the_originals_and_an_unbound_one_stays_unbound` (crates/unisic-settings/src/tests.rs:29) |
| `hotkeyScroll` (default empty) | src/Settings.h:485, qml/pages/SettingsPage.qml:4651-4656 | crates/unisic-settings/src/defs.rs:36, crates/page-settings/src/lib.rs:3503-3509 | done | none |
| `hotkeyWindow` (default `Meta+Shift+3`) | src/Settings.h:486, qml/pages/SettingsPage.qml:4660-4665 | crates/unisic-settings/src/defs.rs:37, crates/page-settings/src/lib.rs:3510 | done | `hotkeys_default_to_the_originals_and_an_unbound_one_stays_unbound` (crates/unisic-settings/src/tests.rs:29) |
| `hotkeyOcr` (default `Meta+Shift+T`) | src/Settings.h:754, qml/pages/SettingsPage.qml:4669-4674 | crates/unisic-settings/src/defs.rs:155, crates/page-settings/src/lib.rs:3511-3517 | done | `hotkeys_default_to_the_originals_and_an_unbound_one_stays_unbound` (crates/unisic-settings/src/tests.rs:29) |
| `hotkeyCopyLast` (default `Meta+Shift+C`) | src/Settings.h:654, qml/pages/SettingsPage.qml:4678-4683 | crates/unisic-settings/src/defs.rs:112, crates/page-settings/src/lib.rs:3518-3524 | done | `hotkeys_default_to_the_originals_and_an_unbound_one_stays_unbound` (crates/unisic-settings/src/tests.rs:29) |
| `hotkeyMeasure` (default empty) | src/Settings.h:762, qml/pages/SettingsPage.qml:4687-4691 | crates/unisic-settings/src/defs.rs:160, crates/page-settings/src/lib.rs:3525-3530 | done | none |
| `hotkeyRecord` (default `Meta+Shift+R`) | src/Settings.h:753, qml/pages/SettingsPage.qml:4704-4711 | crates/unisic-settings/src/defs.rs:154, crates/page-settings/src/lib.rs:3536 | done | `hotkeys_default_to_the_originals_and_an_unbound_one_stays_unbound` (crates/unisic-settings/src/tests.rs:29) |
| `hotkeyGif` (default `Meta+Shift+G`) | src/Settings.h:487, qml/pages/SettingsPage.qml:4715-4720 | crates/unisic-settings/src/defs.rs:38, crates/page-settings/src/lib.rs:3537 | done | `hotkeys_default_to_the_originals_and_an_unbound_one_stays_unbound` (crates/unisic-settings/src/tests.rs:29) |
| `hotkeyRecordScreen` (default empty) | src/Settings.h:758, qml/pages/SettingsPage.qml:4724-4728 | crates/unisic-settings/src/defs.rs:156, crates/page-settings/src/lib.rs:3538-3543 | done | none |
| `hotkeyGifScreen` (default empty) | src/Settings.h:759, qml/pages/SettingsPage.qml:4732-4736 | crates/unisic-settings/src/defs.rs:157, crates/page-settings/src/lib.rs:3544-3549 | done | none |
| `hotkeyRecordWindow` (default empty), greyed without a window picker | src/Settings.h:760, qml/pages/SettingsPage.qml:4740-4746 | crates/unisic-settings/src/defs.rs:158, crates/page-settings/src/lib.rs:3550-3556 | done | none |
| `hotkeyPauseRecording` (default empty) | src/Settings.h:761, qml/pages/SettingsPage.qml:4750-4754 | crates/unisic-settings/src/defs.rs:159, crates/page-settings/src/lib.rs:3557-3562 | done | none |
| `hotkeyInstantReplay` (default `Meta+Shift+I`) | src/Settings.h:751-752, qml/pages/SettingsPage.qml:4767-4772 | crates/unisic-settings/src/defs.rs:153, crates/page-settings/src/lib.rs:3568-3574 | done | `hotkeys_default_to_the_originals_and_an_unbound_one_stays_unbound` (crates/unisic-settings/src/tests.rs:29) |
| `hotkeyReplayToggle` (default empty) | src/Settings.h:750, qml/pages/SettingsPage.qml:4776-4780 | crates/unisic-settings/src/defs.rs:152, crates/page-settings/src/lib.rs:3575 | done | none |
| `hotkeyTrimVideo` (default empty) | src/Settings.h:764, qml/pages/SettingsPage.qml:4784-4788 | crates/unisic-settings/src/defs.rs:162, crates/page-settings/src/lib.rs:3576-3581 | done | none |
| `hotkeyEditImage` (default empty) | src/Settings.h:763, qml/pages/SettingsPage.qml:4801-4805 | crates/unisic-settings/src/defs.rs:161, crates/page-settings/src/lib.rs:3587-3592 | done | none |
| `hotkeyUploadFile` (default empty) | src/Settings.h:765, qml/pages/SettingsPage.qml:4809-4813 | crates/unisic-settings/src/defs.rs:163, crates/page-settings/src/lib.rs:3593 | done | none |
| `hotkeyUploadClipboard` (default empty) | src/Settings.h:766, qml/pages/SettingsPage.qml:4817-4821 | crates/unisic-settings/src/defs.rs:164, crates/page-settings/src/lib.rs:3594-3599 | done | none |
| `hotkeyQrClipboard` (default empty) | src/Settings.h:767, qml/pages/SettingsPage.qml:4825-4829 | crates/unisic-settings/src/defs.rs:165, crates/page-settings/src/lib.rs:3600-3605 | done | none |
| `fullScreenTask` (default `default`) and `fullScreenTaskDestination` (default empty) | src/Settings.h:499, src/Settings.h:502, qml/pages/SettingsPage.qml:4858-4880, src/AppContext.cpp:613-614 | crates/unisic-settings/src/defs.rs:42, crates/unisic-settings/src/defs.rs:45, crates/page-settings/src/lib.rs:3613, crates/page-settings/src/lib.rs:2121-2133 | done | `a_hotkey_task_replaces_the_four_switches` (crates/unisic-after/src/options.rs:194) |
| `regionTask` (default `default`) and `regionTaskDestination` (default empty) | src/Settings.h:500, src/Settings.h:504, qml/pages/SettingsPage.qml:4884-4900 | crates/unisic-settings/src/defs.rs:43, crates/unisic-settings/src/defs.rs:46, crates/page-settings/src/lib.rs:3614 | done | `a_task_destination_waits_for_a_preset_that_uploads` (crates/page-settings/src/lib.rs:3919), `a_hotkey_task_replaces_the_four_switches` (crates/unisic-after/src/options.rs:194) |
| `windowTask` (default `default`) and `windowTaskDestination` (default empty) | src/Settings.h:501, src/Settings.h:506, qml/pages/SettingsPage.qml:4903-4925 | crates/unisic-settings/src/defs.rs:44, crates/unisic-settings/src/defs.rs:47, crates/page-settings/src/lib.rs:3615 | done | `a_hotkey_task_replaces_the_four_switches` (crates/unisic-after/src/options.rs:194) |

### Hotkeys pane: controls

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| "Global hotkeys" text, per backend | qml/pages/SettingsPage.qml:4556-4573 | crates/unisic-shell/src/binder.rs:887-918 (the X11 text at crates/unisic-shell/src/binder.rs:903-907) | partial (no Windows wording; that backend is absent, see the backends part) | none |
| "Apply hotkeys" / "Add shortcuts to <desktop>" button and toast | qml/pages/SettingsPage.qml:4596-4604 | crates/unisic-shell/src/binder.rs:887-894 | done | none |
| Text under the button, per backend | qml/pages/SettingsPage.qml:4605-4620 | crates/unisic-shell/src/binder.rs:893-912 (X11 at crates/unisic-shell/src/binder.rs:906) | partial (no Windows wording) | none |
| Emergency stop conflict line | qml/pages/SettingsPage.qml:4577-4594 | crates/unisic-shell/src/binder.rs:894-901 | done | manual: needs KDE Plasma (KWin) with Ctrl+Escape held elsewhere, as the Global hotkeys part |
| Per-row key list: record, add up to 4, remove with x | qml/pages/SettingsPage.qml:684-708 | crates/page-settings/src/lib.rs:1394-1421 | done | `chord_lists_edit` (crates/unisic-shell/src/hotkeys.rs:531) |
| Per-row conflict line naming the holder | qml/pages/SettingsPage.qml:689-701, qml/pages/SettingsPage.qml:731-740, qml/pages/SettingsPage.qml:507-520 | crates/page-settings/src/lib.rs:1433-1436, crates/page-settings/src/lib.rs:1478-1483 (the line, and the danger frame and 8% tint faded in animMed) | done | `the_desktops_answer_replaces_the_binding_and_the_conflict` (crates/unisic-shell/src/hotkeys.rs:708); manual: virtual KWin screenshot of a row marked as held, red frame and tint |
| Hotkey groups hidden when no backend and no desktop store | qml/pages/SettingsPage.qml:4551, qml/pages/SettingsPage.qml:4624, qml/pages/SettingsPage.qml:4697, qml/pages/SettingsPage.qml:4760, qml/pages/SettingsPage.qml:4794 | crates/page-settings/src/lib.rs:2422-2433 | done | manual: virtual KWin with no backend, the groups hidden and only the unavailable card shown; with XDG_CURRENT_DESKTOP=COSMIC the key groups shown with "Add shortcuts to COSMIC" |
| Per-hotkey presets group only with a hotkey backend, destination combo only when the preset uploads | qml/pages/SettingsPage.qml:4837, qml/pages/SettingsPage.qml:4849-4925 | crates/page-settings/src/lib.rs:3708-3716, crates/page-settings/src/lib.rs:2426-2427 | done | `a_task_destination_waits_for_a_preset_that_uploads` (crates/page-settings/src/lib.rs:4016); manual: the group absent on a virtual KWin with no backend and in the COSMIC store mode |
| "Global hotkeys unavailable on this desktop" card | qml/pages/SettingsPage.qml:4930-5000 | crates/page-settings/src/lib.rs:2332-2336, crates/page-settings/src/lib.rs:3618, crates/unisic-shell/src/binder.rs:769-776 | done | `desktops_are_detected_and_manual_text_lists_every_command` (crates/unisic-shell/src/binder.rs:1283) |

### Settings shown nowhere in Settings

Properties of `src/Settings.h` that no row of `qml/pages/SettingsPage.qml` (or a component it hosts) shows, with where the original uses them.

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| `activeDestination` (default `catbox.moe`), Capture page server pick | src/Settings.h:478, qml/pages/CapturePage.qml:48, qml/pages/CapturePage.qml:371 | crates/unisic-settings/src/defs.rs:30, crates/page-capture/src/lib.rs:255-325 | done | `the_setting_names_the_top_server` (crates/page-servers/src/lib.rs:1218) |
| `uploadFailureChain` (default `true`), Servers page switch | src/Settings.h:482, qml/pages/DestinationsPage.qml:317 | crates/unisic-settings/src/defs.rs:31, crates/page-servers/src/lib.rs:184, crates/unisic-upload/src/lib.rs:233 | done | `failure_chain_and_links` (crates/unisic-upload/src/tests.rs:461) |
| `lastCaptureRegion` (default empty), "repeat last region" | src/Settings.h:490, qml/pages/CapturePage.qml:528, src/overlay/OverlayController.cpp | crates/unisic-settings/src/defs.rs:39, crates/page-capture/src/lib.rs:68, crates/page-capture/src/lib.rs:121, crates/page-capture/src/lib.rs:710 | done | `options_from_text` (crates/unisic-after/src/options.rs:151) |
| `showWelcome` (default `true`), first-run welcome | src/Settings.h:552, qml/Main.qml:790 | crates/unisic-settings/src/defs.rs:68, crates/unisic-shell/src/store.rs:49, crates/unisic-shell/src/dialogs.rs:124 | done | `the_settings_hold_what_the_shell_changes` (crates/unisic-shell/src/store.rs:130) |
| `systemCheckSeen` (default `false`), first-run system check | src/Settings.h:547, qml/Main.qml:772 | crates/unisic-settings/src/defs.rs:65, crates/unisic-shell/src/store.rs:50, crates/unisic-shell/src/dialogs.rs:126 | done | `the_settings_hold_what_the_shell_changes` (crates/unisic-shell/src/store.rs:130) |
| `desktopShortcutsInstalled` (default `false`) | src/Settings.h:772, src/AppContext.cpp:6735 | crates/unisic-settings/src/defs.rs:166, crates/unisic-shell/src/store.rs:51 | done | `the_settings_hold_what_the_shell_changes` (crates/unisic-shell/src/store.rs:130) |
| `recordPageMode` (default `0` = video), Record page toggle | src/Settings.h:832, qml/pages/RecordPage.qml:18 | crates/unisic-settings/src/defs.rs:183, crates/page-record/src/lib.rs:190, crates/page-record/src/lib.rs:249 | done | none |
| `videoMaxDurationSec` (default `0`), Record page combo | src/Settings.h:661, qml/pages/RecordPage.qml:366 | crates/unisic-settings/src/defs.rs:116, crates/page-record/src/lib.rs:132, crates/page-record/src/lib.rs:467 | done | none |
| `recentGames` (default empty), Clips game names | src/Settings.h:742, qml/pages/ClipsPage.qml:38, src/AppContext.cpp:384 | crates/unisic-settings/src/defs.rs:149, crates/page-record/src/game.rs:135, crates/unisic-settings/src/filename.rs:136 | done | `a_recent_game_is_split_into_name_and_time` (crates/unisic-settings/src/filename.rs:175) |
| `lastSeenVersion` (default empty), "what's new" after an update | src/Settings.h:585, src/AppContext.cpp:958 | crates/unisic-settings/src/defs.rs:84, crates/unisic-shell/src/notes.rs:23-32 (read for the "See patch notes" nudge beside the version chip, written when the notes open), src/main.rs:273 | done (as the original, an update only nudges: nothing opens by itself) | `the_notes_stay_unseen_until_this_version_is_marked` (crates/unisic-shell/src/notes.rs:398) |
| `crashNoticeSeen` (default empty), crash notice once per crash | src/Settings.h:550, src/AppContext.cpp:2678 | crates/unisic-settings/src/defs.rs:66, crates/unisic-shell/src/dialogs.rs:138-144, crates/unisic-log/src/lib.rs:301 | done | `the_previous_run_is_told_by_its_crash_report_or_its_last_line` (crates/unisic-log/src/lib.rs:450), manual: a virtual KWin run killed with SIGSEGV left `last-crash.log`, the next start showed the toast and stored the key, the third start stayed quiet |
| `portalAutostartGranted` (default `false`), Background portal autostart | src/Settings.h:551, src/platform/DesktopShell.cpp:195 | crates/unisic-settings/src/defs.rs:67, crates/unisic-shell/src/autostart.rs:43-71 (in a Flatpak the switch shows it; RequestBackground asks the portal), crates/unisic-shell/src/lib.rs:544-574 (the answer, not the request, sets it) | done | `only_a_granted_autostart_in_the_portals_answer_counts` (crates/unisic-shell/src/autostart.rs:138); manual: needs a Flatpak build |
| `pixelLoupeZoom` (default `8`), wheel zoom of the overlay loupe | src/Settings.h:627, qml/OverlayWindow.qml:422-424 | crates/unisic-settings/src/defs.rs:107, crates/page-capture/src/region.rs:533-543, crates/page-capture/src/region/loupe.rs:15-28 | done | `the_wheel_zooms_5_to_16_and_hides_past_the_floor` (crates/page-capture/src/region/loupe.rs:142) |
| `editorHighlightMode` (default `2`) | src/Settings.h:581, qml/EditorWindow.qml:2390, qml/EditorWindow.qml:2416 | crates/unisic-settings/src/defs.rs:83, crates/unisic-tools/src/tools.rs:94, crates/unisic-tools/src/memory.rs:58-84, crates/unisic-tools/src/memory.rs:88-105 | done | `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| `editorStepSize` (default `22`) | src/Settings.h:587, qml/EditorWindow.qml:2392, qml/EditorWindow.qml:2418 | crates/unisic-settings/src/defs.rs:86, crates/unisic-tools/src/memory.rs:58-84, crates/unisic-tools/src/memory.rs:88-105 | done | `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| `editorFillColor` (default `#66C8ACD6`) and `editorFillEnabled` (default `false`) | src/Settings.h:588-589, qml/EditorWindow.qml:2393-2394, qml/EditorWindow.qml:2419-2420 | crates/unisic-settings/src/defs.rs:87-88, crates/unisic-tools/src/memory.rs:58-84, crates/unisic-tools/src/memory.rs:88-105 | done | `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| `editorFontFamily` (default empty), `editorFontBold` (`true`), `editorFontItalic` (`false`), `editorFontUnderline` (`false`) | src/Settings.h:591-594, qml/EditorWindow.qml:2395-2398, qml/OverlayWindow.qml:433-455 | crates/unisic-settings/src/defs.rs:89-92, crates/unisic-tools/src/memory.rs:58-84, crates/unisic-tools/src/memory.rs:88-105 | done | `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| `editorTextOutline` (`false`), `editorTextOutlineColor` (`#000000`), `editorTextBackground` (`false`), `editorTextBgColor` (`#B3000000`) | src/Settings.h:595-598, qml/EditorWindow.qml:2399-2402, qml/EditorWindow.qml:2425-2428 | crates/unisic-settings/src/defs.rs:93-96, crates/unisic-tools/src/memory.rs:58-84, crates/unisic-tools/src/memory.rs:88-105 | done | `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| `recentColors` (default empty) | src/Settings.h:605, qml/EditorWindow.qml:295, qml/EditorWindow.qml:439 | crates/unisic-settings/src/defs.rs:99, crates/unisic-tools/src/color.rs:8, crates/unisic-tools/src/memory.rs:79-80, crates/unisic-tools/src/memory.rs:100-104 | done | `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| `recentStickers` (default empty) | src/Settings.h:608, qml/EditorWindow.qml:301, qml/EditorWindow.qml:311 | crates/unisic-settings/src/defs.rs:100, crates/unisic-tools/src/presets.rs:23-25, crates/unisic-tools/src/memory.rs:81, crates/unisic-tools/src/memory.rs:100-104 | done | `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| `stickerTone` (default `0`) | src/Settings.h:611, qml/components/StickerPopup.qml:56, qml/components/StickerPopup.qml:262 | crates/unisic-settings/src/defs.rs:101, crates/page-edit/src/editor/stickers.rs:252, crates/page-edit/src/editor/window.rs:311, crates/page-edit/src/editor/window.rs:630 | done | `the_library_picks_in_the_saved_tone` (crates/page-edit/src/editor/stickers.rs:540) |
| `filenameCounter` (default `1`), the %i% counter, raised after each capture saved under a template that holds %i% | src/Settings.h:225, src/Settings.h:865, src/AppContext.cpp:4202-4204, qml/pages/SettingsPage.qml:3656 | crates/unisic-settings/src/defs.rs:193, crates/page-capture/src/lib.rs:50, crates/page-capture/src/after.rs:138-140, crates/unisic-after/src/template.rs:34 | done | `tokens_expand` (crates/unisic-after/src/template.rs:167) |
| `externalActionTimeoutMinSec` (constant `10`), lower bound of the external action timeout row | src/Settings.h:112, src/Settings.h:575, src/actions/ExternalActionRunner.h:22, qml/pages/SettingsPage.qml:3440 | crates/unisic-settings/src/defs.rs:80 (range `10..=3600` on the setting itself) | done | `setters_clamp_and_report_change` (crates/unisic-settings/src/tests.rs:35) |
| `externalActionTimeoutMaxSec` (constant `3600`), upper bound of the external action timeout row | src/Settings.h:113, src/Settings.h:576, src/actions/ExternalActionRunner.h:23, qml/pages/SettingsPage.qml:3441 | crates/unisic-settings/src/defs.rs:80 (range `10..=3600` on the setting itself) | done | `setters_clamp_and_report_change` (crates/unisic-settings/src/tests.rs:35) |
| `persistent` (read only), banner over Settings when the config folder cannot be written | src/Settings.h:226, src/Settings.h:407, qml/pages/SettingsPage.qml:1085 | crates/unisic-settings/src/lib.rs:315, crates/page-settings/src/lib.rs:2237, crates/page-settings/src/lib.rs:2261 | done | `an_unwritable_folder_is_reported_and_nothing_is_lost` (crates/unisic-settings/src/tests.rs:126) |
| `editorStylePresets` (default empty) | src/Settings.h:616, qml/components/ToolPropsBar.qml:524, qml/components/ToolPropsBar.qml:537 | crates/unisic-settings/src/defs.rs:102, crates/unisic-tools/src/presets.rs:23-24, crates/unisic-tools/src/memory.rs:58-84, crates/unisic-tools/src/memory.rs:88-105 | done | `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |

### Notes

- Unread settings in this part, drawn and stored but no feature reads them: `convertIncoming` (the editor's open path), `hiddenTools`, `editorIconStyle`, `editorToolIcons` in the editor and overlay toolbars (M), per-hotkey task presets (done since).
- Sounds (done): the three cues and the volume play through `crates/unisic-shell/src/sound.rs` (pw-play, paplay, aplay, with the original's cue files); Preview and "Add custom sound" work, and the custom files of `~/.config/unisic-gpui/sounds` are in the combos.
- Hotkey defaults (done): the original's defaults are back (`crates/unisic-settings/src/defs.rs`); `""` in `settings.json` leaves a hotkey unbound, `hotkeyEmergencyStop` included.
- Missing chrome: Enter or a click outside leaving a field (S; a press on a control already leaves it).
- Search lists rows hidden by their show-condition and scrolls only to the group (S).
- Saved folder defaults are `Unisic-gpui` folders on purpose (no change expected).
- `every_bound_row_names_a_setting_its_control_can_hold` checks only that a row binds a setting its control can hold; rows citing it have no behaviour test.
- Undetermined: whether GPUI moves focus out of a text field on a press elsewhere (no handler found in crates/unisic-kit/src/input.rs); whether the original's own `askWhereToSave` path covers recordings; the `capturePopupStyle` card sizes were not compared one by one with the original; the Windows hotkey defaults were not checked against a Windows port build.

## Editor and annotation tools

Covers the image editor window (`qml/EditorWindow.qml`, `src/editor/*`), the tool catalogue and its options (`qml/ToolCatalog.qml`, `qml/components/ToolPropsBar.qml`), the sticker library, the auto-redact review and the text recognition the editor uses. Original paths are relative to `unisic/`, kit paths to `unisic-kit/qml/`, port paths to the worktree. Tool and tool-option rows live here; the region overlay draws with the same `crates/unisic-tools` code (`crates/page-capture/src/region/drawing.rs:42`), so a tool row's status holds for the overlay too unless noted. Overlay-only behaviour is in the overlay part.

### Window and chrome

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Window sized to the picture, 820 px minimum width, at most 90% of the screen | qml/EditorWindow.qml:15-23 | crates/page-edit/src/editor/layout.rs:256-270, crates/page-edit/src/editor/mod.rs:40-50, crates/unisic-capture/src/linux/screencopy.rs:53 | done (the screen's logical size and scale come from xdg-output, since gpui rounds a fractional scale up; X11 sizes for the primary display at scale 1) | `the_window_follows_the_picture_between_its_minimum_and_the_screen` (crates/page-edit/src/editor/layout.rs:361), `a_scale_is_the_mode_over_the_logical_width` (crates/unisic-capture/src/linux/screencopy.rs:387), manual: a 1500 px picture on a virtual KWin at 1.5 opened at 100% in a 1065 px stage |
| Opens centred on the screen under the pointer | src/AppContext.cpp:5521-5530 | crates/page-edit/src/editor/mod.rs:31-55, crates/unisic-capture/src/linux/mod.rs:384, crates/unisic-capture/src/linux/kwin.rs:40, crates/unisic-capture/src/linux/x11.rs:33 | done (Wayland places the window itself, as for the original; it is sized for KWin's active output, which follows the pointer, or the first output elsewhere. X11 sizes it for the monitor under the pointer at gpui's scale and asks for its middle; gpui sets no USPosition hint, so a window manager with a placement policy of its own places it) | `a_nested_x_server_reports_the_monitor_under_its_pointer` (crates/unisic-capture/src/linux/x11.rs:110); manual: the window on X11 needs a window manager and two monitors |
| Frameless window, system title bar when useSystemDecoration is on | qml/EditorWindow.qml:36-38 | crates/page-edit/src/editor/mod.rs:59-61, crates/page-edit/src/editor/mod.rs:79-81, crates/page-edit/src/editor/parts.rs:797-804 | done | manual: needs the compositor |
| Window title, "(editing saved image)" for an opened file | qml/EditorWindow.qml:31-32 | crates/page-edit/src/editor/window.rs:235 | done | none |
| Header: Editor / file name, Edited dot | qml/EditorWindow.qml:1120, qml/EditorWindow.qml:1158 | crates/page-edit/src/editor/parts.rs:564-590 | done | none |
| Focus card: active tool, selected shapes, text recognition, "Pick a tool" | qml/EditorWindow.qml:104-119 | crates/page-edit/src/editor/parts.rs:221-233 | done | none |
| "Unsaved changes" line | qml/EditorWindow.qml:1228 | crates/page-edit/src/editor/parts.rs:238-242 | done | none |
| Drag the chrome to move, double-click to maximize | qml/EditorWindow.qml:909-924 | crates/page-edit/src/editor/parts.rs:193-201 | done | manual: needs the compositor |
| Minimize, Maximize, Close buttons | qml/EditorWindow.qml:1666-1677 | crates/page-edit/src/editor/parts.rs:434-436, crates/page-edit/src/editor/window.rs:496-497, crates/page-edit/src/editor/window.rs:507-510 | done | manual: needs the compositor |
| Back to Unisic (floating layout) | qml/EditorWindow.qml:1193-1197 | crates/page-edit/src/editor/parts.rs:756, crates/page-edit/src/editor/window.rs:524-529 | done | none |
| "Discard annotations?" when closing with unsaved marks | qml/EditorWindow.qml:236, qml/EditorWindow.qml:499-501 | crates/page-edit/src/editor/window.rs:691-693, crates/page-edit/src/editor/menus.rs:305-306 | done | `every_status_and_whether_it_counts_as_exported` (crates/page-edit/src/editor/session.rs:506) |
| Status line: size, shape count, save format, or the last message | qml/EditorWindow.qml:2648-2661 | crates/page-edit/src/editor/window.rs:323-329 | done | `an_open_editor_follows_the_layout_the_hidden_tools_and_the_format` (crates/page-edit/src/editor/window.rs:1048) |

### Layouts

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Panels: tool rail, inspector column, status bar | qml/EditorWindow.qml:51-62 | crates/page-edit/src/editor/layout.rs:8-24, crates/page-edit/src/editor/parts.rs:614-616, crates/page-edit/src/editor/parts.rs:634-726 | done | `panels_top_and_bottom_put_the_bars_where_the_original_has_them` (crates/page-edit/src/editor/layout.rs:294) |
| Top: options bar across the top, rows that wrap grow over the picture | qml/EditorWindow.qml:53, qml/EditorWindow.qml:61 | crates/page-edit/src/editor/parts.rs:595-611 | done | `panels_top_and_bottom_put_the_bars_where_the_original_has_them` (crates/page-edit/src/editor/layout.rs:294) |
| Bottom: tools in a pill over the bottom of the picture | qml/EditorWindow.qml:54, qml/EditorWindow.qml:62 | crates/page-edit/src/editor/parts.rs:619-621, crates/page-edit/src/editor/layout.rs:21 | done | `panels_top_and_bottom_put_the_bars_where_the_original_has_them` (crates/page-edit/src/editor/layout.rs:294) |
| Floating: picture fills the window, pills 20 px from the edges, vignette backdrop | qml/EditorWindow.qml:55, qml/EditorWindow.qml:60 | crates/page-edit/src/editor/parts.rs:738-777, crates/page-edit/src/editor/window.rs:897-907 | done | `floating_hangs_the_pills_20_px_from_the_edges` (crates/page-edit/src/editor/layout.rs:330), `the_vignette_runs_from_primary_to_the_deep_background` (crates/page-edit/src/editor/window.rs:894) |
| A short rail shrinks its chips, then takes a second column | qml/EditorWindow.qml:982 | crates/page-edit/src/editor/layout.rs:151 | done | `a_short_rail_shrinks_its_chips_then_takes_a_second_column` (crates/page-edit/src/editor/layout.rs:316) |
| Changing the layout setting re-lays an open editor | qml/EditorWindow.qml:59 | crates/page-edit/src/editor/window.rs:204, crates/page-edit/src/editor/window.rs:386-395 | done | `an_open_editor_follows_the_layout_the_hidden_tools_and_the_format` (crates/page-edit/src/editor/window.rs:1048) |

### Tool catalogue

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Edit shapes (V) | qml/ToolCatalog.qml:24 | crates/unisic-tools/src/tools.rs:84, crates/unisic-tools/src/draw.rs:1001-1026 | done | `a_drag_becomes_a_mark_and_the_edit_tool_moves_it` (crates/unisic-tools/src/draw.rs:1403) |
| Pen (P) | qml/ToolCatalog.qml:25 | crates/unisic-tools/src/tools.rs:85, crates/unisic-annotate/src/raster.rs:43 | done | `pen_tap_is_a_dot` (crates/unisic-annotate/src/raster.rs:390), `strokes_sample_and_keep_the_release_point` (crates/unisic-annotate/src/lib.rs:1138) |
| Line (L) | qml/ToolCatalog.qml:26 | crates/unisic-tools/src/tools.rs:86, crates/unisic-annotate/src/raster.rs:49 | done | `shift_constrains_and_alt_draws_from_the_centre` (crates/unisic-annotate/src/lib.rs:1148) |
| Arrow (A) | qml/ToolCatalog.qml:27 | crates/unisic-tools/src/tools.rs:87, crates/unisic-annotate/src/raster.rs:50 | done | `arrow_geometry` (crates/unisic-annotate/src/lib.rs:1189), `arrow_head_is_filled_at_the_tip` (crates/unisic-annotate/src/raster.rs:357) |
| Measure (M), measures copied as text by the overlay | qml/ToolCatalog.qml:28, src/editor/AnnotationCanvas.cpp:288 | crates/unisic-tools/src/tools.rs:88, crates/unisic-annotate/src/raster.rs:85, crates/unisic-annotate/src/lib.rs:821 | done | `measure_has_ticks_and_a_label` (crates/unisic-annotate/src/raster.rs:566), `measures_are_listed_in_three_formats` (crates/unisic-annotate/src/lib.rs:1345) |
| Rectangle (R) | qml/ToolCatalog.qml:29 | crates/unisic-tools/src/tools.rs:89, crates/unisic-annotate/src/raster.rs:71 | done | `rectangle_strokes_its_edge_only` (crates/unisic-annotate/src/raster.rs:313) |
| Ellipse (O) | qml/ToolCatalog.qml:30 | crates/unisic-tools/src/tools.rs:90, crates/unisic-annotate/src/raster.rs:71 | done | `ellipse_misses_its_corners` (crates/unisic-annotate/src/raster.rs:398) |
| Callout (D): bubble with tail, typed words, a click places one | qml/ToolCatalog.qml:35, src/editor/AnnotationCanvas.cpp:2826 | crates/unisic-tools/src/tools.rs:92, crates/unisic-tools/src/draw.rs:1186-1194, crates/unisic-annotate/src/text.rs:251 | done | `callout_is_a_bubble_with_a_tail_and_centred_words` (crates/unisic-annotate/src/raster.rs:524), `callout_grows_around_its_words_and_a_click_places_one` (crates/unisic-annotate/src/raster.rs:551) |
| Text (T) | qml/ToolCatalog.qml:36, src/editor/AnnotationCanvas.cpp:489 | crates/unisic-tools/src/tools.rs:93, crates/unisic-tools/src/draw.rs:988-994, crates/unisic-annotate/src/raster.rs:109 | done | `text_sits_below_its_origin_with_a_shadow` (crates/unisic-annotate/src/raster.rs:506) |
| Highlight (H) | qml/ToolCatalog.qml:37 | crates/unisic-tools/src/tools.rs:94, crates/unisic-annotate/src/raster.rs:44, crates/unisic-annotate/src/raster.rs:123 | done | `highlight_multiplies` (crates/unisic-annotate/src/raster.rs:344) |
| Blur (B) | qml/ToolCatalog.qml:38 | crates/unisic-tools/src/tools.rs:95, crates/unisic-annotate/src/raster/effects.rs:40 | done | `blur_smooths_the_picture_and_not_the_marks` (crates/unisic-annotate/src/raster.rs:441) |
| Pixelate (X) | qml/ToolCatalog.qml:39 | crates/unisic-tools/src/tools.rs:96, crates/unisic-annotate/src/raster/effects.rs:49 | done | `pixelate_cells_follow_the_width` (crates/unisic-annotate/src/raster.rs:458) |
| Smart eraser (E) | qml/ToolCatalog.qml:40, src/editor/AnnotationCanvas.cpp:2460 | crates/unisic-tools/src/tools.rs:97, crates/unisic-annotate/src/raster/effects.rs:56, crates/unisic-annotate/src/raster/effects.rs:135 | done | `eraser_fills_with_the_background_around_it` (crates/unisic-annotate/src/raster.rs:581) |
| Magnifier (Z) | qml/ToolCatalog.qml:41 | crates/unisic-tools/src/tools.rs:98, crates/unisic-annotate/src/raster/effects.rs:62-68 | done | `magnifier_blows_its_source_up` (crates/unisic-annotate/src/raster.rs:485), `magnifier_drag_becomes_a_loupe_twice_its_source` (crates/unisic-annotate/src/lib.rs:1174) |
| Spotlight (S) | qml/ToolCatalog.qml:42, src/editor/AnnotationCanvas.cpp:2900 | crates/unisic-tools/src/tools.rs:99, crates/unisic-annotate/src/raster/effects.rs:17-19 | done | `spotlights_share_one_dim` (crates/unisic-annotate/src/raster.rs:470) |
| Eyedropper (I): the pixel becomes the drawing colour | qml/ToolCatalog.qml:43, src/editor/AnnotationCanvas.cpp:3348 | crates/unisic-tools/src/tools.rs:100, crates/unisic-tools/src/draw.rs:981-986 | done | `a_drag_becomes_a_mark_and_the_edit_tool_moves_it` (crates/unisic-tools/src/draw.rs:1403) |
| Step marker (N), dragged one keeps a leader to its source | qml/ToolCatalog.qml:44 | crates/unisic-tools/src/tools.rs:101, crates/unisic-tools/src/draw.rs:995-1000, crates/unisic-annotate/src/raster.rs:110 | done | `step_marker_has_a_ring_and_a_number` (crates/unisic-annotate/src/raster.rs:406), `dragged_step_marker_has_a_leader_to_its_source` (crates/unisic-annotate/src/raster.rs:423), `undo_redo_keep_step_numbers` (crates/unisic-annotate/src/lib.rs:1083) |
| Crop (C), editor only | qml/ToolCatalog.qml:45 | crates/unisic-tools/src/tools.rs:102, crates/page-edit/src/editor/stage.rs:70-73 | done | `crop_keeps_the_marks_on_their_pixels_and_undoes` (crates/page-edit/src/editor/ops.rs:184) |
| Cut out (K), editor only | qml/ToolCatalog.qml:46, src/editor/AnnotationCanvas.cpp:2227 | crates/unisic-tools/src/tools.rs:103, crates/unisic-tools/src/draw.rs:1209-1213, crates/page-edit/src/editor/window.rs:681 | done | `cut_out_closes_the_gap_and_burns_the_marks_in` (crates/page-edit/src/editor/ops.rs:197), `cut_out_stickers_and_the_text_highlighter` (crates/unisic-tools/src/draw.rs:1555) |
| Sticker (G), editor only: stamped at a click or dragged to a size | qml/ToolCatalog.qml:47, src/editor/AnnotationCanvas.cpp:704 | crates/unisic-tools/src/tools.rs:104, crates/unisic-tools/src/draw.rs:1214-1222, crates/unisic-tools/src/draw.rs:1255 | done | `cut_out_stickers_and_the_text_highlighter` (crates/unisic-tools/src/draw.rs:1555) |
| Select tool is overlay only, not in the editor | qml/ToolCatalog.qml:23 | crates/unisic-tools/src/tools.rs:83 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Rail order, floating bar with Shapes, Hide and More tools groups | qml/ToolCatalog.qml:66-106 | crates/unisic-tools/src/tools.rs:117-154 | done | `editor_sequences_fold_groups_and_never_double_a_divider` (crates/unisic-tools/src/tools.rs:391), `shapes_collapse_into_one_chip` (crates/unisic-tools/src/tools.rs:337) |
| Group chip shows its last tool, members in the options bar, group tooltip | qml/EditorWindow.qml:1060-1070 | crates/page-edit/src/editor/parts.rs:258-277, crates/page-edit/src/editor/parts.rs:334, crates/page-edit/src/editor/window.rs:436 | done | `shapes_chip_remembers_the_last_shape` (crates/unisic-tools/src/tools.rs:346) |
| One-letter tool shortcuts | qml/ToolCatalog.qml:177, qml/EditorWindow.qml:341 | crates/unisic-tools/src/tools.rs:194, crates/page-edit/src/editor/keys.rs:42 | done | `shortcuts_are_unique_letters` (crates/unisic-tools/src/tools.rs:325), `the_chain_in_its_order` (crates/page-edit/src/editor/keys.rs:85) |
| Hidden tools setting | qml/ToolCatalog.qml:90, qml/EditorWindow.qml:318 | crates/page-edit/src/editor/mod.rs:41, crates/page-edit/src/editor/window.rs:215, crates/page-edit/src/editor/window.rs:382, crates/page-edit/src/editor/window.rs:393 | done | `an_open_editor_follows_the_layout_the_hidden_tools_and_the_format` (crates/page-edit/src/editor/window.rs:1048), `editor_sequences_fold_groups_and_never_double_a_divider` (crates/unisic-tools/src/tools.rs:432) |
| Tool icon style and per-tool icon overrides | qml/ToolCatalog.qml:136, qml/EditorWindow.qml:1036-1037 | crates/unisic-tools/src/tools.rs:225, crates/unisic-tools/src/tools.rs:252-261, crates/page-edit/src/editor/parts.rs:262, crates/page-edit/src/editor/parts.rs:336 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:405) |

### Tool options

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Options per tool follow the catalogue (rail, options bar, inspector, pill) | qml/components/ToolPropsBar.qml:600-1267 | crates/unisic-tools/src/props.rs:203, crates/page-edit/src/editor/parts.rs:171 | done | `props_follow_the_catalog` (crates/unisic-tools/src/tools.rs:359), `each_tool_shows_its_cells_in_every_variant` (crates/unisic-tools/src/props.rs:882) |
| Stroke colour swatches | qml/components/ToolPropsBar.qml:760-805 | crates/unisic-tools/src/props.rs:496-546 | done | none |
| Recent stroke colours | qml/components/ToolPropsBar.qml:837, qml/EditorWindow.qml:295, qml/EditorWindow.qml:439 | crates/unisic-tools/src/color.rs:7-23, crates/unisic-tools/src/props.rs:490, crates/unisic-tools/src/memory.rs:79-80, crates/unisic-tools/src/memory.rs:100-104 | done | `recent_colours_are_six_newest_first_without_repeats` (crates/unisic-tools/src/color.rs:108), `a_recent_colour_that_is_a_swatch_is_not_shown` (crates/unisic-tools/src/color.rs:103), `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| More colors popup: hue, saturation and value, opacity, hex field, Done | unisic-kit/qml/components/UColorPopup.qml:46, unisic-kit/qml/components/UColorPopup.qml:267, unisic-kit/qml/components/UColorPopup.qml:373 | crates/unisic-tools/src/draw.rs:146-155, crates/unisic-tools/src/draw.rs:384-397, crates/unisic-tools/src/props.rs:694-707 | done | `the_popup_types_a_hex_and_its_colour_becomes_recent` (crates/unisic-tools/src/draw.rs:1635), `the_popup_picks_by_position` (crates/unisic-tools/src/props.rs:976) |
| Popup eyedropper: picks a pixel and reopens the popup | qml/EditorWindow.qml:449-470, qml/EditorWindow.qml:2431-2434 | crates/unisic-tools/src/draw.rs:397, crates/unisic-tools/src/draw.rs:967-971 | done | `the_popups_eyedropper_takes_a_pixel_and_reopens_the_popup` (crates/unisic-tools/src/draw.rs:1679) |
| Stroke width combo (1 to 64 px) | qml/components/ToolPropsBar.qml:905-928 | crates/unisic-tools/src/props.rs:297-305, crates/unisic-tools/src/props.rs:577 | done | `a_width_between_presets_steps_to_the_presets_around_it` (crates/unisic-tools/src/props.rs:940), `value_combo_takes_a_preset_and_a_typed_number` (crates/unisic-kit/src/combo.rs:723) |
| Thin, Medium, Thick segments | qml/components/ToolPropsBar.qml:959-961 | crates/unisic-tools/src/props.rs:93 (WIDTH_SEGMENTS) | done | none |
| Digits type a width | none (port-only, overlay has no width field) | crates/unisic-tools/src/draw.rs:785-795 | not applicable (port-only addition) | `digits_type_a_width` (crates/unisic-tools/src/draw.rs:1396) |
| Arrowhead: Open, Filled, Both | qml/components/ToolPropsBar.qml:934-950, qml/components/ToolPropsBar.qml:1017 | crates/unisic-tools/src/props.rs:534, crates/unisic-tools/src/props.rs:560 | done | `arrow_heads_open_and_at_both_ends` (crates/unisic-annotate/src/raster.rs:369) |
| Measure mode: Distance, Size | qml/components/ToolPropsBar.qml:600-607 | crates/unisic-tools/src/props.rs:439-440 | done | `measure_has_ticks_and_a_label` (crates/unisic-annotate/src/raster.rs:566) |
| Fill shapes and fill colour | qml/components/ToolPropsBar.qml:1067-1074 | crates/unisic-tools/src/props.rs:570 | done | `fill_has_its_own_colour_and_a_band_multiplies` (crates/unisic-annotate/src/raster.rs:618), `a_fill_popup_switches_the_fill_on_keeps_its_opacity_and_is_not_recent` (crates/unisic-tools/src/draw.rs:1650) |
| Font family, size, Bold, Italic, Underline | qml/components/ToolPropsBar.qml:1092-1141 | crates/unisic-tools/src/props.rs:154-162, crates/unisic-tools/src/props.rs:595-602, crates/unisic-kit/src/combo.rs:239-250 | done | `a_text_has_a_face_a_plate_and_an_outline` (crates/unisic-annotate/src/raster.rs:629), `a_searchable_list_filters_and_its_field_takes_the_keys` (crates/unisic-kit/src/combo.rs:769) |
| Text outline and its colour, text background and its colour | qml/components/ToolPropsBar.qml:1156-1181 | crates/unisic-tools/src/props.rs:590-593 | done | `a_text_has_a_face_a_plate_and_an_outline` (crates/unisic-annotate/src/raster.rs:629) |
| Highlight mode: Freehand, Rectangle, Text | qml/components/ToolPropsBar.qml:729-743 | crates/unisic-tools/src/props.rs:465-467 | done | `a_highlighter_stroke_snaps_to_the_text_it_crossed` (crates/unisic-annotate/src/ocr.rs:505) |
| Spotlight shape: Rectangle, Ellipse | qml/components/ToolPropsBar.qml:627-634 | crates/unisic-tools/src/props.rs:442-444 | done | `spotlights_share_one_dim` (crates/unisic-annotate/src/raster.rs:470) |
| Step marker size | qml/components/ToolPropsBar.qml:1048 | crates/unisic-tools/src/props.rs:567 | done | none |
| Sticker row: mouse pointer and twelve quick stickers | qml/components/ToolPropsBar.qml:657-677, qml/components/StickerPopup.qml:93-94 | crates/unisic-tools/src/props.rs:446-460, crates/unisic-tools/src/presets.rs:81-93, crates/unisic-tools/src/memory.rs:81, crates/unisic-tools/src/memory.rs:100-104 | done | `a_library_sticker_joins_the_front_of_the_twelve` (crates/unisic-tools/src/presets.rs:252) |
| All stickers… and Picture from a file… | qml/components/ToolPropsBar.qml:704-710, qml/EditorWindow.qml:1354-1357 | crates/unisic-tools/src/props.rs:463, crates/page-edit/src/editor/window.rs:818-834 | done | `copy_text_insert_and_print_say_what_the_original_says` (crates/page-edit/src/editor/session.rs:740) |
| Style presets: save current, apply, middle-click delete, six at most | qml/components/ToolPropsBar.qml:524-537, qml/components/ToolPropsBar.qml:1196-1267 | crates/unisic-tools/src/props.rs:604-621, crates/unisic-tools/src/presets.rs:16-72, crates/unisic-tools/src/memory.rs:46, crates/unisic-tools/src/memory.rs:82 | done | `a_preset_applies_what_it_has_and_matches_only_then` (crates/unisic-tools/src/presets.rs:206), `the_list_keeps_six_and_drops_what_it_cannot_read` (crates/unisic-tools/src/presets.rs:230), `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| Left and Right walk swatches, stickers and presets, Space picks | qml/components/ToolPropsBar.qml:658, qml/components/ToolPropsBar.qml:774, qml/components/ToolPropsBar.qml:1211 | crates/unisic-tools/src/props.rs:316-334 | partial (each swatch, sticker and preset is still its own Tab stop; the original makes the group one) | `left_and_right_walk_a_group_and_stop_at_its_ends` (crates/unisic-tools/src/props.rs:915) |
| A style change goes to the selected marks, one undo step per quick run | src/editor/AnnotationCanvas.cpp:732-804 | crates/unisic-tools/src/draw.rs:468 | done | `quick_changes_of_one_property_are_one_undo_step` (crates/unisic-annotate/src/lib.rs:1305), `a_click_selects_and_lends_its_style_and_a_drag_draws` (crates/unisic-tools/src/draw.rs:1465) |

### Drawing and selecting

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Click selects a mark and lends its style; a drag draws | src/editor/AnnotationCanvas.cpp:952, src/editor/AnnotationCanvas.cpp:1000 | crates/unisic-tools/src/draw.rs:614, crates/unisic-tools/src/draw.rs:1171-1184 | done | `a_click_selects_and_lends_its_style_and_a_drag_draws` (crates/unisic-tools/src/draw.rs:1465) |
| Shift-click adds or removes, several move together | src/editor/AnnotationCanvas.cpp:3385, src/editor/AnnotationCanvas.cpp:4163 | crates/unisic-tools/src/draw.rs:1007-1024, crates/unisic-tools/src/draw.rs:1149-1160 | done | `shift_selects_several_and_they_move_and_go_together` (crates/unisic-tools/src/draw.rs:1432) |
| Marquee selects what it touches, Shift adds | src/editor/AnnotationCanvas.cpp:3128-3135, src/editor/AnnotationCanvas.cpp:4170-4191 | crates/unisic-tools/src/draw.rs:1162-1182, crates/unisic-tools/src/draw.rs:1397-1410 | done | `a_marquee_takes_what_it_touches_and_the_block_is_arranged` (crates/unisic-tools/src/draw.rs:1505) |
| Handles resize; Shift keeps the ratio, Alt from the centre | src/editor/AnnotationCanvas.cpp:2014-2069, src/editor/AnnotationCanvas.cpp:4032-4033 | crates/unisic-tools/src/draw.rs:941-953, crates/unisic-tools/src/draw.rs:1084 | done | `resizing_honours_shift_alt_and_ctrl` (crates/unisic-annotate/src/lib.rs:1233), `handles_resize_and_marks_move` (crates/unisic-annotate/src/lib.rs:999) |
| Rotation grip on boxes, Shift snaps | src/editor/AnnotationCanvas.cpp:2003-2033, src/editor/AnnotationCanvas.cpp:1687 | crates/unisic-tools/src/draw.rs:925, crates/unisic-tools/src/draw.rs:1106 | done | `the_grip_turns_a_box` (crates/unisic-tools/src/draw.rs:1598), `the_grip_turns_by_what_the_pointer_turned` (crates/unisic-annotate/src/lib.rs:1269) |
| Shift snaps angle or square while drawing, Alt draws from the centre | src/editor/AnnotationCanvas.cpp:3874-3918 | crates/unisic-annotate/src/lib.rs:119-129 | done | `shift_constrains_and_alt_draws_from_the_centre` (crates/unisic-annotate/src/lib.rs:1148) |
| Shift or Ctrl click joins a freehand stroke on from the last one | src/editor/AnnotationCanvas.cpp:3459, src/editor/AnnotationCanvas.cpp:4206 | crates/unisic-tools/src/draw.rs:1198-1207 | done | none |
| Tiny drags are dropped | src/editor/AnnotationCanvas.cpp:4120 | crates/unisic-annotate/src/lib.rs:324 | done | `tiny_drags_are_dropped` (crates/unisic-annotate/src/lib.rs:1130) |
| Double-click reopens a text or callout with its words selected; Escape puts it back | src/editor/AnnotationCanvas.cpp:4328, src/editor/AnnotationCanvas.cpp:2789, qml/EditorWindow.qml:2463 | crates/unisic-tools/src/draw.rs:1029, crates/unisic-tools/src/draw.rs:864-871 | done | `words_reopen_on_a_double_click_and_escape_puts_them_back` (crates/unisic-tools/src/draw.rs:1676) |
| Typing a text: Ctrl+Enter finishes, Enter breaks the line, Escape discards, Tab ignored; the mouse, Shift with the caret keys and Ctrl+A select, the clipboard keys copy, cut and paste | qml/EditorWindow.qml:2525-2613 | crates/page-edit/src/editor/keys.rs:55-87, crates/page-edit/src/editor/window.rs:877-893, crates/unisic-tools/src/draw.rs:853-985, crates/unisic-annotate/src/text.rs:212, crates/page-edit/src/editor/stage.rs:76, crates/page-edit/src/editor/stage.rs:353 | done (keys type on the canvas; an input handler takes the input method's preedit and commits and a dead key's preedit; a press puts the caret between letters, a drag or Shift selects, a double click takes a word, Up and Down go between lines; the selection is drawn over the words, the original draws it under them) | `a_text_being_typed_finishes_on_ctrl_enter` (crates/page-edit/src/editor/keys.rs:140), `the_words_being_typed_take_the_clipboard_keys` (crates/page-edit/src/editor/keys.rs:149), `the_caret_steps_over_whole_graphemes` (crates/unisic-tools/src/draw.rs:1760), `typed_words_select_with_shift_ctrl_a_and_the_mouse` (crates/unisic-tools/src/draw.rs:1781), `a_preedit_shows_until_what_is_committed_takes_its_place` (crates/unisic-tools/src/draw.rs:1830), `a_callouts_words_lay_out_line_by_line_in_the_middle_of_the_bubble` (crates/unisic-annotate/src/lib.rs:976), `utf16_offsets_land_on_whole_characters` (crates/page-edit/src/editor/stage.rs:420), manual: needs an input method (fcitx5 or IBus) |
| Undo and Redo buttons | qml/EditorWindow.qml:1531, qml/EditorWindow.qml:1543 | crates/page-edit/src/editor/parts.rs:424-425, crates/page-edit/src/editor/window.rs:432-433 | done | `a_drag_and_a_delete_are_one_undo_step_each` (crates/unisic-annotate/src/lib.rs:1059) |
| Selection bar: Duplicate, Arrange (four), Delete | qml/EditorWindow.qml:1459-1491 | crates/page-edit/src/editor/parts.rs:280-300, crates/page-edit/src/editor/menus.rs:46-49, crates/page-edit/src/editor/menus.rs:100-102 | done | `marks_are_arranged_and_duplicated_as_a_block` (crates/unisic-annotate/src/lib.rs:1279), `the_menus_row_by_row` (crates/page-edit/src/editor/menus.rs:404) |
| Right-click on a mark opens the shape menu | src/editor/AnnotationCanvas.cpp:3315-3318, qml/EditorWindow.qml:2372-2380, qml/EditorWindow.qml:2487 | crates/page-edit/src/editor/stage.rs:46-55, crates/page-edit/src/editor/menus.rs:175-183 | done | `the_menus_row_by_row` (crates/page-edit/src/editor/menus.rs:404) |
| Right-click off a mark (or with Crop) copies the picture | src/editor/AnnotationCanvas.cpp:3319-3320, qml/EditorWindow.qml:2363-2366 | crates/page-edit/src/editor/stage.rs:48-58 | done | `a_right_click_off_a_mark_or_with_crop_copies_the_picture` (crates/page-edit/src/editor/stage.rs:455) |
| Shapes list: rows by name, click selects, Ctrl or Shift toggles, trash per row, count | qml/EditorWindow.qml:1968-2053 | crates/page-edit/src/editor/parts.rs:678-721, crates/page-edit/src/editor/window.rs:452-462 | done | `shape_rows_are_named_after_what_they_are` (crates/page-edit/src/editor/parts.rs:907) |
| Paste (Ctrl+V): a picture or text at the centre | qml/EditorWindow.qml:662-664, src/editor/AnnotationCanvas.cpp:511-526 | crates/page-edit/src/editor/window.rs:797-816 | done | none |
| Insert a picture from a file, scaled into the picture | src/editor/EditorSession.cpp:383, src/editor/AnnotationCanvas.cpp:528-538 | crates/page-edit/src/editor/window.rs:818-834, crates/page-edit/src/editor/session.rs:430 | done | `a_large_insert_is_scaled_to_the_picture` (crates/page-edit/src/editor/ops.rs:239), `copy_text_insert_and_print_say_what_the_original_says` (crates/page-edit/src/editor/session.rs:740) |

### Image operations

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Crop frame and Apply crop | qml/EditorWindow.qml:1376-1381, src/editor/AnnotationCanvas.cpp:2144 | crates/page-edit/src/editor/parts.rs:351, crates/page-edit/src/editor/window.rs:671 | done | `crop_keeps_the_marks_on_their_pixels_and_undoes` (crates/page-edit/src/editor/ops.rs:184) |
| Rotate left and right, flip horizontally and vertically | qml/EditorWindow.qml:1634-1640, src/editor/AnnotationCanvas.cpp:2193-2201 | crates/page-edit/src/editor/menus.rs:89-92, crates/page-edit/src/editor/window.rs:422 | done | `turns_move_the_pixels_and_burn_the_marks_in` (crates/page-edit/src/editor/ops.rs:211) |
| Resize… dialog: width, height, keep aspect, 16384 px and 64 MP limit | qml/EditorWindow.qml:559-633, src/editor/AnnotationCanvas.cpp:2208 | crates/page-edit/src/editor/menus.rs:307, crates/page-edit/src/editor/menus.rs:351-363, crates/page-edit/src/editor/window.rs:427 | done | `resize_has_limits` (crates/page-edit/src/editor/ops.rs:231), `the_resize_form_keeps_the_aspect_and_takes_digits_only` (crates/page-edit/src/editor/menus.rs:436) |
| Remove background | qml/EditorWindow.qml:1733-1741, qml/EditorWindow.qml:1943-1947, src/editor/EditorSession.cpp:49-66, src/editor/BackgroundRemover.cpp | crates/page-edit/src/editor/window.rs:534, crates/page-edit/src/editor/session.rs:439, crates/page-edit/src/editor/parts.rs:551, crates/unisic-ocr/src/background.rs:412 | done | `a_cut_out_goes_in_only_onto_the_picture_it_was_made_from` (crates/page-edit/src/editor/session.rs:533), `the_foreground_under_a_soft_edge_loses_the_old_background` (crates/unisic-ocr/src/background.rs:604); manual: `the_real_model_cuts_out_a_subject` (crates/unisic-ocr/src/background.rs:645, `--ignored`, downloads 184 MB) and `UNISIC_GPUI_EDITOR_DRAW="removebg;settle"` |

### Save, copy, upload, print

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Save (Ctrl+S) a capture as a new file where captures go | src/editor/EditorSession.cpp:125-150, src/AppContext.cpp:5825 | crates/page-edit/src/editor/window.rs:432, crates/page-edit/src/editor/window.rs:741-822, crates/page-edit/src/editor/window.rs:986-999 | done | `a_save_follows_the_format_the_name_template_and_convert_incoming` (crates/page-edit/src/editor/window.rs:1072) |
| Overwrite an opened file, "Overwrite file?" confirm, Overwrite label | qml/EditorWindow.qml:288-289, qml/EditorWindow.qml:1591, src/editor/EditorSession.cpp:116-121 | crates/page-edit/src/editor/window.rs:406-409, crates/page-edit/src/editor/menus.rs:305, crates/page-edit/src/editor/parts.rs:249-250 | done | none |
| Convert an opened file to the chosen format on save (convertIncoming) | src/editor/EditorSession.cpp:102-115 | crates/page-edit/src/editor/window.rs:741-785, crates/page-edit/src/editor/window.rs:1003-1007 | done | `a_save_follows_the_format_the_name_template_and_convert_incoming` (crates/page-edit/src/editor/window.rs:1072) |
| Save as… dialog (Ctrl+Shift+S) | src/editor/EditorSession.cpp:182, qml/EditorWindow.qml:125 | crates/page-edit/src/editor/window.rs:758-772 | partial (gpui's dialog takes no file-type filter) | none |
| Save as PNG, JPEG, WebP | qml/EditorWindow.qml:130-143, src/editor/EditorSession.cpp:156 | crates/page-edit/src/editor/menus.rs:58-61, crates/page-edit/src/editor/window.rs:730-736, crates/page-edit/src/editor/ops.rs:150 | done | `files_round_trip_by_extension_and_open_by_content` (crates/page-edit/src/editor/ops.rs:249) |
| Save as GIF, greyed out without ffmpeg | qml/EditorWindow.qml:149-151 | crates/page-edit/src/editor/menus.rs:61 | done | `gif_is_greyed_out_without_ffmpeg` (crates/page-edit/src/editor/menus.rs:397) |
| A GIF is ffmpeg's: without it, overwriting a GIF fails with "GIF needs ffmpeg. Use Save as to write another format" and Save as writes a PNG beside it with "GIF needs ffmpeg. Saved as PNG" | src/AppContext.cpp:5973-5995, src/AppContext.cpp:6026-6044, src/ImageEncode.cpp:37-47 | crates/page-edit/src/editor/ops.rs:159-164, crates/page-edit/src/editor/window.rs:739-742, crates/page-edit/src/editor/window.rs:770-779, crates/page-edit/src/editor/session.rs:436 | done | `a_gif_is_ffmpegs_and_refused_without_it` (crates/page-edit/tests/gif.rs:7), `copy_text_insert_and_print_say_what_the_original_says` (crates/page-edit/src/editor/session.rs:680) |
| Saved file joins the history | src/editor/EditorSession.cpp:135-145 | crates/page-edit/src/editor/window.rs:1011-1013, crates/page-history/src/lib.rs:35 | done | `a_watch_wakes_when_the_list_is_written_and_not_before` (crates/unisic-history/src/lib.rs:514) |
| Copy (button, Ctrl+C), counts as exported | src/editor/EditorSession.cpp:229, qml/EditorWindow.qml:1568, qml/EditorWindow.qml:658-661 | crates/page-edit/src/editor/window.rs:780-789, crates/page-edit/src/editor/parts.rs:391-393 | done | `every_status_and_whether_it_counts_as_exported` (crates/page-edit/src/editor/session.rs:496) |
| Ctrl+Enter copies and closes | qml/EditorWindow.qml:700-704 | crates/page-edit/src/editor/keys.rs:43, crates/page-edit/src/editor/window.rs:416-418 | done | `the_chain_in_its_order` (crates/page-edit/src/editor/keys.rs:85) |
| Upload (button, Ctrl+U), Uploading… label, toasts and link copy | src/editor/EditorSession.cpp:241, qml/EditorWindow.qml:1615, qml/EditorWindow.qml:683 | crates/page-edit/src/editor/window.rs:524, crates/page-edit/src/editor/session.rs:159-195, crates/page-edit/src/editor/parts.rs:253-254 | done | `upload_toasts_follow_the_options` (crates/page-edit/src/editor/session.rs:572), `an_upload_counts_as_exported_only_without_an_edit_meanwhile` (crates/page-edit/src/editor/session.rs:551) |
| Print… (Ctrl+P) | src/editor/EditorSession.cpp:235, qml/EditorWindow.qml:654-656, qml/EditorWindow.qml:1644 | crates/page-edit/src/print.rs:100-110, crates/page-edit/src/print.rs:126-176, crates/page-edit/src/editor/window.rs:521-524 | partial (the print portal's dialog and a PDF of the chosen paper on Linux, as the original; Windows says it is not part of this build) | `the_picture_keeps_its_size_or_shrinks_to_the_margins` (crates/page-edit/src/print.rs:227), `the_page_follows_the_paper_and_its_orientation` (crates/page-edit/src/print.rs:239), `the_cross_reference_points_at_each_object` (crates/page-edit/src/print.rs:256), manual: needs the print portal's dialog and a printer on a desktop |

### Keys and view

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Ctrl+Z, Ctrl+Shift+Z, Ctrl+Y | qml/EditorWindow.qml:647-649 | crates/page-edit/src/editor/keys.rs:16-23 | done | `the_chain_in_its_order` (crates/page-edit/src/editor/keys.rs:85) |
| Ctrl+S, Ctrl+Shift+S, Ctrl+W, Ctrl+P, Ctrl+U | qml/EditorWindow.qml:650-656, qml/EditorWindow.qml:683 | crates/page-edit/src/editor/keys.rs:24-27, crates/page-edit/src/editor/keys.rs:36 | done | `the_chain_in_its_order` (crates/page-edit/src/editor/keys.rs:85) |
| Ctrl+A, Ctrl+D, Ctrl+] and Ctrl+[ with Shift | qml/EditorWindow.qml:666-680 | crates/page-edit/src/editor/keys.rs:32-35 | done | `the_chain_in_its_order` (crates/page-edit/src/editor/keys.rs:85) |
| Delete or Backspace removes, arrows nudge 1 px (Shift 10) | qml/EditorWindow.qml:689, qml/EditorWindow.qml:707-712 | crates/page-edit/src/editor/keys.rs:41, crates/page-edit/src/editor/keys.rs:44-47 | done | `the_selection_takes_delete_and_the_arrows` (crates/page-edit/src/editor/keys.rs:100) |
| Escape: eyedropper, review, text mode, selection, crop frame, then close | qml/EditorWindow.qml:719-730 | crates/page-edit/src/editor/window.rs:463-481 | done | `the_chain_in_its_order` (crates/page-edit/src/editor/keys.rs:85) |
| Zoom: Ctrl+plus, Ctrl+minus, Ctrl+0 fit, Ctrl+1 actual size | qml/EditorWindow.qml:684-687 | crates/page-edit/src/editor/keys.rs:37-40, crates/page-edit/src/editor/window.rs:482-485 | done | `the_chain_in_its_order` (crates/page-edit/src/editor/keys.rs:85) |
| Zoom row: out, percentage (toggles fit and 100%), in, Fit, 1:1 | qml/EditorWindow.qml:2671-2756 | crates/page-edit/src/editor/parts.rs:456-520, crates/page-edit/src/editor/window.rs:486 | done | `fit_never_upscales_and_the_cap_follows_the_picture` (crates/page-edit/src/editor/view.rs:150), `zoom_holds_the_pixel_under_the_anchor_and_stops_at_the_caps` (crates/page-edit/src/editor/view.rs:171) |
| Wheel zooms under the pointer, Ctrl zooms on a touchpad, Shift pans sideways | qml/EditorWindow.qml:2252-2280 | crates/page-edit/src/editor/stage.rs:140-152 | done | manual: needs real pointer |
| Space or the middle button pans; double-click on the hand toggles zoom | qml/EditorWindow.qml:731-738, qml/EditorWindow.qml:2300-2313 | crates/page-edit/src/editor/window.rs:862-863, crates/page-edit/src/editor/stage.rs:45, crates/page-edit/src/editor/stage.rs:61-67 | done | `pan_stops_at_the_edges` (crates/page-edit/src/editor/view.rs:190) |
| Scrollbars where the picture runs past the stage | qml/EditorWindow.qml:2245 | crates/page-edit/src/editor/stage.rs:101, crates/page-edit/src/editor/stage.rs:144, crates/page-edit/src/editor/view.rs:118-140 | done | `a_scrollbar_drag_scrolls_and_a_press_off_the_thumb_holds_its_middle` (crates/page-edit/src/editor/view.rs:222) |

### Text recognition

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Select text… enters text mode, words reused for the same picture | src/editor/EditorSession.cpp:262-310, qml/EditorWindow.qml:1631 | crates/page-edit/src/editor/menus.rs:88, crates/page-edit/src/editor/session.rs:206-256 | done | `words_and_glyph_boxes_are_kept_for_their_picture_only` (crates/page-edit/src/editor/session.rs:693) |
| Pointer picks carets, a double-click a word, hovered line lit | src/editor/AnnotationCanvas.cpp:1150-1252 | crates/page-edit/src/editor/stage.rs:57-59, crates/page-edit/src/editor/stage.rs:97-109 | done | `the_pointer_picks_carets_lines_and_words` (crates/unisic-annotate/src/ocr.rs:436) |
| Text bar: Copy selection, Highlight selection, Redact selection, Select all, Done | qml/EditorWindow.qml:1392-1425 | crates/page-edit/src/editor/parts.rs:355-359, crates/page-edit/src/editor/session.rs:257-290 | done | `a_selection_becomes_bands_or_grown_black_bars` (crates/unisic-annotate/src/ocr.rs:464) |
| Ctrl+C, Ctrl+A and right-click act on the text selection in text mode | qml/EditorWindow.qml:658-667, src/editor/AnnotationCanvas.cpp:3319-3320 | crates/page-edit/src/editor/keys.rs:28, crates/page-edit/src/editor/keys.rs:31, crates/page-edit/src/editor/stage.rs:48-58 | done | `text_selection_mode_takes_copy_and_select_all_and_drops_the_editing_keys` (crates/page-edit/src/editor/keys.rs:108) |
| Copy text (whole picture) with its toasts | src/editor/EditorSession.cpp:257, qml/EditorWindow.qml:1718 | crates/page-edit/src/editor/parts.rs:554, crates/page-edit/src/editor/window.rs:558-566, crates/page-edit/src/editor/session.rs:412-428 | done | `copy_text_insert_and_print_say_what_the_original_says` (crates/page-edit/src/editor/session.rs:740) |
| Highlight in Text mode snaps to the glyph boxes | src/editor/EditorSession.cpp:35-44, src/editor/AnnotationCanvas.cpp:1593 | crates/page-edit/src/editor/session.rs:330, crates/unisic-tools/src/draw.rs:1215-1221 | done | `a_highlighter_stroke_snaps_to_the_text_it_crossed` (crates/unisic-annotate/src/ocr.rs:505) |
| Recognition engine: PaddleOCR, Tesseract with languages and auto language | src/ocr/OcrEngines.h, src/ocr/PaddleOcr.cpp, src/ocr/OcrEngine.cpp | crates/unisic-ocr/src/lib.rs (`run`, `effective_engine`), crates/unisic-ocr/src/tesseract.rs | done | `reads_rendered_text`, `tesseract_reads_rendered_text`, `missing_runtime_means_tesseract` (crates/unisic-ocr/tests/e2e.rs), `a_dark_panel_turns_light_and_the_rest_stays` (crates/unisic-ocr/src/tesseract.rs) |
| Text mode scrim over the picture | src/editor/AnnotationCanvas.cpp:3024 | crates/page-edit/src/editor/stage.rs:183-193, crates/page-edit/src/editor/ops.rs:41 | done | `the_scrim_dims_the_picture_and_leaves_the_marks` (crates/page-edit/src/editor/ops.rs:204) |

### Auto-redact

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Auto-redact button: recognise, find, report the count | src/editor/EditorSession.cpp:345, qml/EditorWindow.qml:1741-1747 | crates/page-edit/src/editor/parts.rs:553, crates/page-edit/src/editor/window.rs:567, crates/page-edit/src/editor/session.rs:292-329 | done | `the_scan_reports_in_english_plurals_and_leaves_the_mode_it_entered` (crates/page-edit/src/editor/session.rs:650), `auto_redact_covers_an_address_end_to_end` (crates/page-edit/src/editor/session.rs:771) |
| Finds IP, e-mail, long numbers, secrets, cards, IBAN, MAC | src/editor/AnnotationCanvas.cpp:1450-1530 | crates/unisic-ocr/src/sensitive.rs:214 | done | `finds_what_the_original_covers` (crates/unisic-ocr/src/sensitive.rs:310), `checksums` (crates/unisic-ocr/src/sensitive.rs:380), `negatives` (crates/unisic-ocr/src/sensitive.rs:370) |
| Review list: switch per kind, switch per finding, counts, hint, close | qml/components/RedactReview.qml:74-290 | crates/page-edit/src/editor/review.rs:22-260 | done | `kinds_keep_their_order_and_findings_follow_their_kind` (crates/page-edit/src/editor/review.rs:275), `counts_titles_and_the_switch_rule` (crates/page-edit/src/editor/review.rs:291) |
| A finding switched off stays visible in the export | src/editor/AnnotationCanvas.cpp:1547 | crates/unisic-annotate/src/ocr.rs:476 | done | `auto_redact_covers_an_address_end_to_end` (crates/page-edit/src/editor/session.rs:771), `findings_are_redacted_in_groups_once` (crates/unisic-annotate/src/ocr.rs:476) |
| Select text to cover… | qml/components/RedactReview.qml:288-290 | crates/page-edit/src/editor/review.rs:225 | done | none |
| Review hangs off its button inside the window | qml/components/RedactReview.qml:28 | crates/page-edit/src/editor/review.rs:107-147 | done | `the_list_hangs_off_its_button_inside_the_window` (crates/page-edit/src/editor/review.rs:302), `an_open_list_holds_its_side_while_that_is_usable` (crates/page-edit/src/editor/review.rs:323) |

### Sticker library

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Library popup with categories and Twemoji art cropped to its ink | qml/components/StickerPopup.qml:81-89, src/editor/AnnotationCanvas.cpp:618-700 | crates/page-edit/src/editor/stickers.rs:53-56, crates/page-edit/src/editor/stickers.rs:103, crates/page-edit/src/editor/stickers.rs:123, crates/page-edit/src/editor/stickers.rs:392 | done | `the_catalogue_holds_every_emoji_with_its_group_tones_and_name` (crates/page-edit/src/editor/stickers.rs:496), `stickers_are_cropped_to_their_ink_and_kept` (crates/page-edit/src/editor/stickers.rs:552), `every_sticker_of_the_catalogue_has_its_art` (crates/page-edit/src/editor/stickers.rs:573) |
| Search; "No sticker matches" | qml/components/StickerPopup.qml:151, qml/components/StickerPopup.qml:232 | crates/page-edit/src/editor/stickers.rs:402, crates/page-edit/src/editor/stickers.rs:427 | done | `a_search_word_must_start_a_word_of_the_name_or_keywords` (crates/page-edit/src/editor/stickers.rs:512) |
| Sticker names in the UI language | qml/components/StickerPopup.qml:35-50 | crates/page-edit/src/editor/stickers.rs:54 | partial (English names only) | none |
| Arrow keys walk the grid, Return picks | qml/components/StickerPopup.qml:197 | crates/page-edit/src/editor/stickers.rs:434-475 | done | `the_library_opens_on_the_stickers_group_and_walks_it` (crates/page-edit/src/editor/stickers.rs:540) |
| Skin tone, six choices, remembered | qml/components/StickerPopup.qml:56, qml/components/StickerPopup.qml:92-94, qml/components/StickerPopup.qml:244 | crates/page-edit/src/editor/stickers.rs:20, crates/page-edit/src/editor/stickers.rs:252, crates/page-edit/src/editor/stickers.rs:384, crates/page-edit/src/editor/window.rs:311, crates/page-edit/src/editor/window.rs:630 | done | `the_library_picks_in_the_saved_tone` (crates/page-edit/src/editor/stickers.rs:540) |

### Editor settings

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Start colour, width and text size from Settings | qml/EditorWindow.qml:2388-2391 | crates/unisic-tools/src/memory.rs:58-84, crates/page-edit/src/editor/window.rs:164 | done | `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| Last used colours and tool options remembered unless "Always start with the defaults" | qml/EditorWindow.qml:2404-2421 | crates/unisic-tools/src/memory.rs:88-105, crates/page-edit/src/editor/window.rs:235 | done | `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123), `a_selected_marks_style_is_not_saved` (crates/unisic-tools/src/memory.rs:159) |
| Start highlight mode, step size, fill, font family and style, text outline and background | qml/EditorWindow.qml:2392-2402 | crates/unisic-tools/src/memory.rs:58-84 | done | `options_come_from_the_settings_and_go_back_unless_pinned` (crates/unisic-tools/src/memory.rs:123) |
| Edit page: layout, stroke colour, stroke width, text size, reset switches | qml/pages/EditPage.qml:246-331 | crates/page-edit/src/lib.rs:96-137 | done | none |

### Notes

- **Remove background (done):** BiRefNet lite (`birefnet-lite-dcn.onnx` from the `birefnet-lite-dcn-1` release of unisic/unisic-models) on ONNX Runtime 1.25 or newer, shared with OCR in `crates/unisic-ocr`. Both files are pinned by size and SHA-256 and fetched with `curl` on request; on x86_64 outside the Flatpak a 1.31.1 runtime comes with the model when none new enough is installed. ort holds one runtime per process, so a runtime downloaded after another one loaded is used from the next start (the original reloads at once; the status line says so). Linux only, as in the original.
- **Save naming and format (partial, S):** Save writes PNG under a fixed name; read imageFormat and filenameTemplate, and convertIncoming for opened files. `unisic-capture::save_new` is PNG only (`crates/unisic-capture/src/lib.rs:143`).
- **Right-click copy (missing, S):** right-click off a mark (or with Crop) should copy the picture as the original does.
- **Screen under the pointer and HiDPI size (partial, S, depends on gpui):** the window opens on the primary display at scale 1; needs the pointer's display and its scale before `open_window`.
- **Print on Windows (partial, M):** the print portal path is Linux only, as the original's; Windows needs its own (ShellExecute or a print dialog), out of scope for now.
- **Hidden tools, icon style and icon overrides (partial, S):** pass hiddenTools to `editor_sequence` and call `icon_for` from the rail and pill.
- **Keyboard walk of option rows and sticker grid (missing, S):** Left and Right over swatches, stickers and presets, and over the library grid, need focusable rows.
- **Text typing (done):** the words are laid out by `unisic_annotate::Layout` to put a click between letters and to draw the selection. The overlay's text box could take the same `Drawing::edit_press`, `edit_boxes` and the canvas's input handler.
- **OCR engines (done):** Tesseract with language packs and script detection runs when picked and when PaddleOCR cannot; libtesseract is dlopen()ed, so without it Settings and the OCR error say "Tesseract is not installed".
- **Smaller gaps (partial, S each):** useSystemDecoration not read; layout change applies to the next editor only; status line always says PNG; scrollbars take no drag; font combo has no search; custom stroke width only by digits; sticker names English only; history list refreshes on next load; "Back to Unisic" cannot reopen a main window closed to the tray.
- **Undetermined:** whether the original's Windows OCR path (`src/ocr/WindowsOcr.cpp`) is user-facing in builds this port targets; the original's frameless edge-resize behaviour was not traced (the port has resize zones at `crates/page-edit/src/editor/parts.rs:110`); `Inspector.qml` and `InspectorRow.qml` are the pages' settings column and are left to the page parts; the Developer pane's editor checks (`crates/page-settings/src/dev.rs:102-113`) are all `Run::Off`, left to the Developer part.

## Region overlay

What the user meets on the frozen-screen overlays: opening them per monitor, the selection, the keys, the mode chrome, the floating toolbar and which tools it offers, the text box and colour popups hosted there, the capture modes that open it, and the scrolling-capture overlay. Tool behaviour is in the editor part; capture backends and the after-capture pipeline are in their own parts. Original paths are relative to the original repo root, port paths to the worktree.

### Opening and screens

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Every monitor frozen, one overlay per monitor showing its frozen image | src/overlay/OverlayController.cpp:61-108, src/overlay/OverlayController.cpp:110-259 | crates/page-capture/src/region.rs:131-213, crates/page-capture/src/region/dev.rs:35 | done | manual: needs the compositor |
| Layer-shell overlay above fullscreen apps with exclusive keyboard, a fullscreen window where there is no layer shell | src/overlay/OverlayController.cpp:202-244 | crates/page-capture/src/region.rs:268-291 | done | manual: needs the compositor |
| Each overlay on its own monitor | src/overlay/OverlayController.cpp:154-155 | crates/page-capture/src/region.rs:215-225, crates/page-capture/src/region.rs:238-244 | done | `display_names_hash_like_gpui` (crates/page-capture/src/region.rs:710) |
| Keyboard focus taken when the pointer enters an overlay (Mutter, sway) | qml/OverlayWindow.qml:80-88 | crates/page-capture/src/region.rs:578-584, crates/unisic-tools/src/draw.rs:354 | done | manual: needs Mutter or sway |
| Monitor unplugged during the selection cancels | src/overlay/OverlayController.cpp:24-27 | crates/page-capture/src/region.rs:335-353 | done | `a_monitor_unplugged_cancels` (crates/page-capture/src/region/keys.rs:250) |
| Selection scale from the frozen image, not the display scale (scaled portal shots) | src/overlay/OverlayController.cpp:333-348, src/overlay/OverlayController.cpp:404-413 | crates/page-capture/src/selection.rs:171, crates/page-capture/src/region.rs:538 | done | `logical_points_map_to_image_pixels_at_any_scale` (crates/page-capture/src/selection.rs:295) |
| Several monitors: the screen holding the selection is the one confirmed | src/overlay/OverlayController.cpp:394-399 | crates/page-capture/src/region.rs:465-471, crates/page-capture/src/region.rs:327-329 (one selection across all overlays, Enter on any confirms it) | done | none |
| Confirm crops the frozen image with the marks burned in | src/overlay/OverlayController.cpp:394-424 | crates/page-capture/src/region.rs:327-342, crates/page-capture/src/region.rs:359-366 | done | none |
| Cancel (Esc, Cancel button, closed overlay) answers the caller with nothing | src/overlay/OverlayController.cpp:426-445 | crates/page-capture/src/region.rs:154-163, crates/page-capture/src/region.rs:312-325 | done | none |

### Selection

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Drag a rectangle in any direction | src/editor/AnnotationCanvas.cpp:3439-3443 | crates/page-capture/src/selection.rs:104-117, crates/page-capture/src/selection.rs:119-122 | done | `drag_in_any_direction_gives_the_same_rectangle` (crates/page-capture/src/selection.rs:192) |
| Whole-pixel selection, cut to the screen | src/editor/AnnotationCanvas.cpp:2136-2145 | crates/page-capture/src/selection.rs:75-80 | done | `rounds_to_whole_pixels_and_stays_in_the_image` (crates/page-capture/src/selection.rs:202) |
| 2 px or thinner is no selection | src/editor/AnnotationCanvas.h:244 | crates/page-capture/src/selection.rs:61-63 | done | `two_pixels_is_no_selection` (crates/page-capture/src/selection.rs:211) |
| Eight handles resize, the nearest within reach wins | src/editor/AnnotationCanvas.cpp:3290, src/editor/AnnotationCanvas.cpp:3430-3435 | crates/page-capture/src/selection.rs:82-101, crates/page-capture/src/selection.rs:126-140 | done | `handles_resize_and_cross_over` (crates/page-capture/src/selection.rs:244), `nearest_handle_wins_and_ctrl_moves_instead` (crates/page-capture/src/selection.rs:259) |
| Drag inside, or Ctrl+drag inside (handles included), moves it, stopping at the screen edge | src/editor/AnnotationCanvas.cpp:3423-3438 | crates/page-capture/src/selection.rs:104-110, crates/page-capture/src/selection.rs:123-127, crates/page-capture/src/region.rs:471 | done | `nearest_handle_wins_and_ctrl_moves_instead` (crates/page-capture/src/selection.rs:259), `move_stops_at_the_edges_without_shrinking` (crates/page-capture/src/selection.rs:272) |
| A new drag replaces the old selection | src/editor/AnnotationCanvas.cpp:3439-3443 | crates/page-capture/src/selection.rs:111-115 | done | `second_drag_replaces_the_first` (crates/page-capture/src/selection.rs:236) |
| Bare click on an empty overlay selects the whole screen | src/editor/AnnotationCanvas.cpp:4293-4308, qml/OverlayWindow.qml:412 | crates/page-capture/src/selection.rs:152-161, crates/page-capture/src/region.rs:161 | done | `click_without_drag_selects_all_only_from_nothing` (crates/page-capture/src/selection.rs:232) |
| The window under the pointer lit and picked with a click (window snapping) | none: the original has no hover pick, only W for the active window (src/overlay/OverlayController.cpp:281-311) | none | not applicable (not in the original) | none |
| Dim outside, frame, eight round handles, hovered handle lit | src/editor/AnnotationCanvas.cpp:3040-3072 | crates/page-capture/src/region.rs:657-680 | done | manual: needs the compositor |
| Size readout above the selection (W × H) | qml/OverlayWindow.qml:529-551 | crates/page-capture/src/region.rs:546, crates/page-capture/src/region.rs:682-692 | done | manual: needs the compositor |
| Cursor: resize arrows on handles, move inside, crosshair outside | src/editor/AnnotationCanvas.cpp:4549-4564 | crates/page-capture/src/region.rs:549-557 (open hand for move: gpui has no four-way cursor) | done | manual: needs a real pointer |
| Capture on release (captureOnRelease) | qml/OverlayWindow.qml:409, src/editor/AnnotationCanvas.cpp:4309-4320 | crates/page-capture/src/region.rs:571-575, crates/page-capture/src/selection.rs:151-162 | done | `click_without_drag_selects_all_only_from_nothing` (crates/page-capture/src/selection.rs:232); manual: captureOnRelease on, then a drag or a bare click captures on release |
| Double-click inside the selection captures | src/editor/AnnotationCanvas.cpp:4371-4372 | crates/page-capture/src/region.rs:516-519, crates/page-capture/src/region/keys.rs:62-75 | done | `a_double_click_captures_the_selection` (crates/page-capture/src/region/keys.rs:236) |
| Keep region between captures (rememberRegion): opens with the last region selected | src/overlay/OverlayController.cpp:166-185 | crates/page-capture/src/region.rs:163-167, crates/page-capture/src/region.rs:463-478 | done | `the_kept_region_opens_on_its_screen_at_its_scale` (crates/page-capture/src/region.rs:785) |
| Last confirmed region saved for Repeat last region (lastCaptureRegion) | src/overlay/OverlayController.cpp:404-413, src/AppContext.cpp:1619-1626 | crates/page-capture/src/region.rs:368-370, crates/page-capture/src/region/mode.rs:72-74 (shots and measures only) | done | `each_purpose_names_its_badge_button_and_colour` (crates/page-capture/src/region/mode.rs:105) |
| Alignment guides through the pointer (selectionGuides) | qml/OverlayWindow.qml:24-26, qml/OverlayWindow.qml:496-527 | crates/page-capture/src/region.rs:673-674, crates/page-capture/src/region.rs:706-717, crates/page-capture/src/region.rs:533 | done | manual: needs the pointer |
| Pixel loupe while selecting (pixelLoupe, on by default) | src/editor/AnnotationCanvas.cpp:3201-3257, src/editor/AnnotationCanvas.cpp:4401-4407, qml/OverlayWindow.qml:421 | crates/page-capture/src/region/loupe.rs:30-127, crates/page-capture/src/region.rs:512-531, crates/page-capture/src/region.rs:655-661, crates/page-capture/src/region.rs:697-699, crates/page-capture/src/region.rs:713-722 | done | `the_grid_is_odd_and_about_132_pixels_at_every_zoom` (crates/page-capture/src/region/loupe.rs:133), `the_panel_sits_below_right_and_flips_at_the_edges` (crates/page-capture/src/region/loupe.rs:153), `the_centre_cell_is_the_pixel_under_the_pointer` (crates/page-capture/src/region/loupe.rs:162); manual: needs a real pointer |
| Wheel zooms the loupe 5 to 16, past the minimum hides it (pixelLoupeZoom) | src/editor/AnnotationCanvas.cpp:4387-4398, src/editor/AnnotationCanvas.cpp:4466-4494, qml/OverlayWindow.qml:422-424 | crates/page-capture/src/region.rs:532-543, crates/page-capture/src/region.rs:723-728, crates/page-capture/src/region/loupe.rs:15-28 | done | `the_wheel_zooms_5_to_16_and_hides_past_the_floor` (crates/page-capture/src/region/loupe.rs:142); manual: needs a real wheel |

### Keys

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Esc cancels | qml/OverlayWindow.qml:298-299 | crates/page-capture/src/region.rs:521 | done | manual: needs a real keyboard |
| Enter or Space confirms | qml/OverlayWindow.qml:300-304 | crates/page-capture/src/region.rs:522 | done | manual: needs a real keyboard |
| Arrows nudge the selection 1 px, Shift 10 px | qml/OverlayWindow.qml:349-352, src/editor/AnnotationCanvas.cpp:2096-2107 | crates/page-capture/src/region.rs:519-526, crates/page-capture/src/region.rs:350-356, crates/page-capture/src/selection.rs:158-168 | done | `nudge_moves_and_clamps` (crates/page-capture/src/selection.rs:280) |
| Ctrl+C captures and copies, even with auto-copy off | qml/OverlayWindow.qml:305-317, src/overlay/OverlayController.cpp:317-326 | crates/page-capture/src/region/keys.rs:43, crates/page-capture/src/region/keys.rs:83-90, crates/page-capture/src/after.rs:101-106 | done | `tab_switches_the_ruler_and_ctrl_c_captures_and_copies` (crates/page-capture/src/region/keys.rs:215) |
| Ctrl+A selects the whole screen | qml/OverlayWindow.qml:321-322, src/editor/AnnotationCanvas.cpp:2109-2114 | crates/page-capture/src/region/keys.rs:45, crates/page-capture/src/region/keys.rs:104-109 | done | `ctrl_a_takes_the_whole_screen_and_w_the_active_window` (crates/page-capture/src/region/keys.rs:179) |
| W selects the window that was active (KWin, Win32) | qml/OverlayWindow.qml:328-334, src/overlay/OverlayController.cpp:79-93, src/overlay/OverlayController.cpp:281-310 | crates/page-capture/src/region/keys.rs:46, crates/page-capture/src/region/keys.rs:111-127, crates/page-capture/src/region.rs:63-75, crates/page-capture/src/region.rs:192-202, crates/unisic-capture/src/linux/kwin.rs:67-87 | partial (KWin only; the Win32 foreground window is not asked) | `ctrl_a_takes_the_whole_screen_and_w_the_active_window` (crates/page-capture/src/region/keys.rs:179), `the_active_window_answer_is_a_rectangle_or_nothing` (crates/unisic-capture/src/linux/kwin.rs:254); manual: needs KWin |
| C copies the colour under the loupe | qml/OverlayWindow.qml:335-342, src/editor/AnnotationCanvas.cpp:4427 | crates/page-capture/src/region/keys.rs:47-51, crates/page-capture/src/region.rs:518-523, crates/page-capture/src/region/loupe.rs:52-55 | done | `c_copies_the_pixel_as_hex_and_off_the_image_is_nothing` (crates/page-capture/src/region/loupe.rs:169) |
| Ctrl+Z, Ctrl+Shift+Z, Ctrl+Y undo and redo the marks | qml/OverlayWindow.qml:323-327 | crates/unisic-tools/src/draw.rs:797-800, crates/page-capture/src/region/drawing.rs:39-47 | done | none |
| Tool letters, only once a selection exists | qml/OverlayWindow.qml:343-348, qml/ToolCatalog.qml:177 | crates/page-capture/src/region/drawing.rs:37-47, crates/unisic-tools/src/tools.rs:194, crates/unisic-tools/src/tools.rs:261 | done | `shortcuts_are_unique_letters` (crates/unisic-tools/src/tools.rs:325) |
| Tab switches the ruler between distance and size | qml/OverlayWindow.qml:318-320 | crates/page-capture/src/region/keys.rs:44 | done | `tab_switches_the_ruler_and_ctrl_c_captures_and_copies` (crates/page-capture/src/region/keys.rs:215) |
| With a mark selected: Delete removes it, arrows nudge it | qml/OverlayWindow.qml:285-297 | crates/unisic-tools/src/draw.rs:763, crates/unisic-tools/src/draw.rs:766-779 | done | `shift_selects_several_and_they_move_and_go_together` (crates/unisic-tools/src/draw.rs:1432) |
| Digits type the stroke width (port only) | none | crates/unisic-tools/src/draw.rs:785-795 | not applicable (port-only addition) | none |
| With a mark selected: Esc deselects it instead of cancelling | qml/OverlayWindow.qml:289-291 | crates/page-capture/src/region/keys.rs:39, crates/page-capture/src/region/keys.rs:76-81 | done | `escape_lets_a_mark_go_before_it_cancels` (crates/page-capture/src/region/keys.rs:196) |

### Mode chrome and hints

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Mode badge at the top naming the capture | qml/OverlayWindow.qml:34-53, qml/OverlayWindow.qml:633-675 | crates/page-capture/src/region/mode.rs:18-28, crates/page-capture/src/region.rs:675-695 | done | `each_purpose_names_its_badge_button_and_colour` (crates/page-capture/src/region/mode.rs:105); manual: needs the compositor |
| Mode frame and selection chrome in the mode colour | qml/OverlayWindow.qml:603-631, qml/OverlayWindow.qml:416, unisic-kit/qml/Theme.qml:255-263 | crates/page-capture/src/region/mode.rs:41-50, crates/page-capture/src/region.rs:608-609, crates/page-capture/src/region.rs:668-674, crates/page-capture/src/region.rs:741 | done | `each_purpose_names_its_badge_button_and_colour` (crates/page-capture/src/region/mode.rs:105); manual: needs the compositor |
| Mode badge switch hides badge and frame (overlayModeBadge) | qml/OverlayWindow.qml:70 | crates/page-capture/src/region.rs:605, crates/page-capture/src/region.rs:668-695 | done | manual: overlayModeBadge off, then neither the badge nor the coloured frame shows and the selection is in the accent colour |
| Mode style "icon": one big glyph with the selection cut out (overlayModeStyle) | qml/OverlayWindow.qml:74, qml/OverlayWindow.qml:677-685 | crates/page-capture/src/region.rs:606, crates/page-capture/src/region.rs:714-738 | done | manual: overlayModeStyle icon, then a 35 % glyph sits in the middle of each screen with the selection cut out of it |
| Hint bar before the first selection | qml/OverlayWindow.qml:553-600 | crates/page-capture/src/region/mode.rs:77-99, crates/page-capture/src/region.rs:659-664, crates/page-capture/src/region.rs:773-792 | done | `the_hint_names_what_confirm_does` (crates/page-capture/src/region/mode.rs:125) |
| Accessible names: canvas "Capture region, mode", toolbar "Capture tools", Cancel | qml/OverlayWindow.qml:393-396, qml/OverlayWindow.qml:709-710, qml/OverlayWindow.qml:824-827 | crates/page-capture/src/region.rs:624-625, crates/page-capture/src/region/toolbar.rs:171 | done | manual: needs a screen reader |

### Floating toolbar

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Pill shown once a selection exists, following it: below, above, over its bottom edge | qml/OverlayWindow.qml:692-697, qml/OverlayWindow.qml:112-145 | crates/page-capture/src/region.rs:559, crates/page-capture/src/region/toolbar.rs:52-63 | done | `below_the_selection_and_centred` (crates/page-capture/src/region/toolbar.rs:239), `flips_above_when_the_bottom_is_short` (crates/page-capture/src/region/toolbar.rs:244), `overlaps_the_bottom_edge_of_a_full_height_selection` (crates/page-capture/src/region/toolbar.rs:249), `stays_on_the_screen_sideways` (crates/page-capture/src/region/toolbar.rs:254) |
| Fixed toolbar positions (overlayToolbarPosition) | qml/OverlayWindow.qml:112-145 | crates/page-capture/src/region/toolbar.rs:58-82, crates/page-capture/src/region/drawing.rs:126 | done | `fixed_positions_keep_their_place_whatever_the_selection` (crates/page-capture/src/region/toolbar.rs:290) |
| Rows wrap on a narrow screen | qml/OverlayWindow.qml:103, qml/OverlayWindow.qml:729-741, qml/OverlayWindow.qml:831-840 | crates/page-capture/src/region/toolbar.rs:65-87, crates/page-capture/src/region/toolbar.rs:128-160 | done | `flow_wraps_like_qt` (crates/page-capture/src/region/toolbar.rs:260) |
| Tool chips with the Shapes group folded into one chip | qml/OverlayWindow.qml:197-214, qml/OverlayWindow.qml:743-781 | crates/unisic-tools/src/tools.rs:306-312, crates/page-capture/src/region/toolbar.rs:111-116 | done | `shapes_collapse_into_one_chip` (crates/unisic-tools/src/tools.rs:337) |
| Shapes sub-row, remembering the last shape | qml/OverlayWindow.qml:166-177, qml/OverlayWindow.qml:849-869 | crates/unisic-tools/src/tools.rs:290-297, crates/unisic-tools/src/tools.rs:314-316, crates/page-capture/src/region/toolbar.rs:138-141 | done | `shapes_chip_remembers_the_last_shape` (crates/unisic-tools/src/tools.rs:346) |
| Hidden tools left off the overlay bar (hiddenTools) | qml/OverlayWindow.qml:167, qml/OverlayWindow.qml:199 | crates/unisic-tools/src/tools.rs:307-320, crates/page-capture/src/region/toolbar.rs:129-130, crates/page-capture/src/region/toolbar.rs:158, crates/page-capture/src/region/drawing.rs:27-31 | done | `hidden_tools_leave_the_overlay_bar_but_select_stays` (crates/unisic-tools/src/tools.rs:348), `the_delete_chip_takes_the_marks_and_shapes_skip_a_hidden_one` (crates/page-capture/src/region/keys.rs:263) |
| Chip icon size (overlayIconSize, 16 to 26) | qml/ToolCatalog.qml:17-21, qml/OverlayWindow.qml:755 | crates/unisic-tools/src/props.rs:74-78, crates/unisic-tools/src/props.rs:112, crates/page-capture/src/region/toolbar.rs:123, crates/page-capture/src/region/drawing.rs:136 | done | `icon_size_snaps_to_even_steps_within_16_to_26` (crates/unisic-tools/src/props.rs:962) |
| Chip icons follow the icon style (editorIconStyle, editorToolIcons) | qml/OverlayWindow.qml:756-759 | crates/unisic-tools/src/tools.rs:252-261, crates/page-capture/src/region/drawing.rs:137, crates/page-capture/src/region/toolbar.rs:132, crates/page-capture/src/region/toolbar.rs:160 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:405) |
| Undo and Redo chips | qml/OverlayWindow.qml:783-784 | crates/page-capture/src/region/toolbar.rs:117-118 | done | none |
| Scrolling capture switch | qml/OverlayWindow.qml:795-806, src/overlay/OverlayController.cpp:350-392 | crates/page-capture/src/region/toolbar.rs:213-220, crates/page-capture/src/region.rs:190, crates/page-capture/src/scroll.rs:66-80 | done (enabled on X11, with KWin's area grabber, or with the ScreenCast portal and a layer shell; drawn inert elsewhere) | manual: needs the compositor |
| Confirm button named after what it does | qml/OverlayWindow.qml:58-66, qml/OverlayWindow.qml:807-818 | crates/page-capture/src/region/mode.rs:52-61, crates/page-capture/src/region/drawing.rs:118, crates/page-capture/src/region/toolbar.rs:224, crates/page-record/src/session.rs:216 | done | `each_purpose_names_its_badge_button_and_colour` (crates/page-capture/src/region/mode.rs:105) |
| Cancel button | qml/OverlayWindow.qml:819-830 | crates/page-capture/src/region/toolbar.rs:223 | done | none |
| Options row for the active tool or the selected mark, no recent colours | qml/OverlayWindow.qml:834-906 | crates/page-capture/src/region/toolbar.rs:166-176, crates/page-capture/src/region/drawing.rs:122-140, crates/page-capture/src/region.rs:337-338 (the popup adds no recent colour), crates/unisic-tools/src/draw.rs:1328 | done | `tool_options_go_to_the_editor_defaults_unless_a_mark_is_selected` (crates/page-capture/src/region/keys.rs:287) |
| Delete shape chip while a mark is selected | qml/OverlayWindow.qml:870-879 | crates/page-capture/src/region/toolbar.rs:153-165, crates/page-capture/src/region/drawing.rs:40 | done | `the_delete_chip_takes_the_marks_and_shapes_skip_a_hidden_one` (crates/page-capture/src/region/keys.rs:263) |

### Tools on the overlay

Each row: the tool is on the overlay bar with its letter. What it does is in the editor part.

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Select (the region itself, not hideable) | qml/ToolCatalog.qml:23 | crates/unisic-tools/src/tools.rs:83 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Edit shapes (V) | qml/ToolCatalog.qml:24 | crates/unisic-tools/src/tools.rs:84 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Several marks with the Edit tool: a rubber band drawn while it is pulled, Shift+click adds or removes, a click narrows, together they move, nudge, delete and restyle | src/editor/AnnotationCanvas.cpp:3377-3412, src/editor/AnnotationCanvas.cpp:3127-3135, src/editor/AnnotationCanvas.cpp:4166-4192, qml/OverlayWindow.qml:285-296 | crates/page-capture/src/region/drawing.rs:74-104, crates/page-capture/src/region.rs:732, crates/unisic-tools/src/draw.rs:1397-1410 | done | `the_edit_tool_takes_several_marks_and_turns_a_box` (crates/page-capture/src/region/keys.rs:323) |
| Rotation grip on rectangles, ellipses and callouts, Shift snaps to 15 degrees | src/editor/AnnotationCanvas.cpp:2003-2008, src/editor/AnnotationCanvas.cpp:4005-4018 | crates/page-capture/src/region/drawing.rs:74-76, crates/page-capture/src/region.rs:732, crates/unisic-tools/src/draw.rs:925 | done | `the_edit_tool_takes_several_marks_and_turns_a_box` (crates/page-capture/src/region/keys.rs:323) |
| Pen (P) | qml/ToolCatalog.qml:25 | crates/unisic-tools/src/tools.rs:85 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Line (L, Shapes) | qml/ToolCatalog.qml:26 | crates/unisic-tools/src/tools.rs:86 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Arrow (A, Shapes) | qml/ToolCatalog.qml:27 | crates/unisic-tools/src/tools.rs:87 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Measure (M, Shapes) | qml/ToolCatalog.qml:28 | crates/unisic-tools/src/tools.rs:88 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Rectangle (R, Shapes) | qml/ToolCatalog.qml:29 | crates/unisic-tools/src/tools.rs:89 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Ellipse (O, Shapes) | qml/ToolCatalog.qml:30 | crates/unisic-tools/src/tools.rs:90 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Callout (D, Shapes) | qml/ToolCatalog.qml:35 | crates/unisic-tools/src/tools.rs:92 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Text (T) | qml/ToolCatalog.qml:36 | crates/unisic-tools/src/tools.rs:93 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Highlight (H) | qml/ToolCatalog.qml:37 | crates/unisic-tools/src/tools.rs:94 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Blur (B) | qml/ToolCatalog.qml:38 | crates/unisic-tools/src/tools.rs:95 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Pixelate (X) | qml/ToolCatalog.qml:39 | crates/unisic-tools/src/tools.rs:96 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Smart eraser (E) | qml/ToolCatalog.qml:40 | crates/unisic-tools/src/tools.rs:97 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Magnifier (Z) | qml/ToolCatalog.qml:41 | crates/unisic-tools/src/tools.rs:98 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Spotlight (S) | qml/ToolCatalog.qml:42 | crates/unisic-tools/src/tools.rs:99 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Eyedropper (I) | qml/ToolCatalog.qml:43 | crates/unisic-tools/src/tools.rs:100 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Step marker (N) | qml/ToolCatalog.qml:44 | crates/unisic-tools/src/tools.rs:101 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |
| Crop, Cut out and Sticker stay off the overlay | qml/ToolCatalog.qml:45-47 | crates/unisic-tools/src/tools.rs:102-104 | done | `the_catalog_knows_each_context_and_its_options` (crates/unisic-tools/src/tools.rs:367) |

### Text, colours and tool options on the overlay

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Tool options seeded from and saved to the editor defaults (editorStrokeColor and the rest, editorResetColors, editorResetTools) | qml/OverlayWindow.qml:423-459 | crates/page-capture/src/region.rs:334-344, crates/page-capture/src/region.rs:364, crates/unisic-tools/src/memory.rs:58-106 | done | `tool_options_go_to_the_editor_defaults_unless_a_mark_is_selected` (crates/page-capture/src/region/keys.rs:287) |
| Text box: Ctrl+Enter commits, Enter breaks the line, Esc discards | qml/OverlayWindow.qml:252-268, qml/OverlayWindow.qml:908-1009 | crates/unisic-tools/src/draw.rs:813-840 | done | `the_caret_steps_over_whole_graphemes` (crates/unisic-tools/src/draw.rs:1622) |
| Confirm with a text still open keeps the text | qml/OverlayWindow.qml:234-242 | crates/page-capture/src/region.rs:328 | done | none |
| Double-click a text or callout (Edit tool) reopens it | src/editor/AnnotationCanvas.cpp:4350-4368 | crates/page-capture/src/region.rs:516-519, crates/page-capture/src/region/keys.rs:64-69, crates/unisic-tools/src/draw.rs:898 | done | `words_reopen_on_a_double_click_and_escape_puts_them_back` (crates/unisic-tools/src/draw.rs:1540) |
| Colour popups in the overlay: stroke, fill, outline, text background | qml/OverlayWindow.qml:364-385 | crates/unisic-tools/src/props.rs:758, crates/page-capture/src/region/toolbar.rs:165-169, crates/unisic-tools/src/draw.rs:1290-1306 | done | `the_popup_types_a_hex_and_its_colour_becomes_recent` (crates/unisic-tools/src/draw.rs:1635), `a_fill_popup_switches_the_fill_on_keeps_its_opacity_and_is_not_recent` (crates/unisic-tools/src/draw.rs:1650) |
| Popup eyedropper samples the frozen screen, Esc backs out to the popup | qml/OverlayWindow.qml:270-283 | crates/page-capture/src/region/keys.rs:24-30, crates/unisic-tools/src/draw.rs:1278-1284, crates/page-capture/src/region/drawing.rs:72-84 | done | `the_popups_eyedropper_takes_a_pixel_and_reopens_the_popup` (crates/unisic-tools/src/draw.rs:1690) |
| Ctrl+C with the ruler copies the sizes (measureCopyFormat), overlay stays up | qml/OverlayWindow.qml:306-312, qml/OverlayWindow.qml:398-405, src/editor/AnnotationCanvas.cpp:288 | crates/page-capture/src/region/keys.rs:42, crates/page-capture/src/region/keys.rs:92-102, crates/unisic-annotate/src/lib.rs:821 | done | `measures_are_listed_in_three_formats` (crates/unisic-annotate/src/lib.rs:1345); manual: the clipboard |

### Capture modes that open the overlay

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Region screenshot | src/AppContext.cpp:1492-1495, src/AppContext.cpp:1597-1638 | crates/page-capture/src/lib.rs:345, crates/page-capture/src/lib.rs:426 | done | manual: needs the compositor |
| Measure: whole screen pre-selected, ruler active | src/AppContext.cpp:1497-1500, src/overlay/OverlayController.cpp:160-165 | crates/page-capture/src/lib.rs:396, crates/page-capture/src/region.rs:160, crates/page-capture/src/region.rs:183 | done | none |
| Read text (OCR region) | src/AppContext.cpp:1785-1803 | crates/page-capture/src/lib.rs:397, crates/page-capture/src/lib.rs:449, crates/page-capture/src/after.rs:41 | done | `read_text_takes_its_crop_and_the_others_go_on` (crates/page-capture/src/lib.rs:1153), `copy_text_insert_and_print_say_what_the_original_says` (crates/page-edit/src/editor/session.rs:740) |
| GIF and video region pick | src/AppContext.cpp:1841-1852, src/AppContext.cpp:1880-1891 | crates/page-record/src/session.rs:216, crates/page-capture/src/region.rs:98-122, crates/page-capture/src/region/mode.rs | done | `each_purpose_names_its_badge_button_and_colour` (crates/page-capture/src/region/mode.rs:105) |
| Scrolling screenshot pick (no tools) | src/AppContext.cpp:1502-1539 | crates/page-capture/src/scroll.rs:48-50, crates/page-capture/src/region.rs:107-129, crates/page-capture/src/region/drawing.rs:40 | done | none |
| Selection below the stitcher's minimum refused | src/AppContext.cpp:1545-1550 | crates/page-capture/src/scroll.rs:59-62 | done | none |

### Scrolling capture overlay

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Frame drawn just outside the region | qml/ScrollCaptureOverlay.qml:41-84 | crates/page-capture/src/scroll.rs:536-542 | done | manual: needs the compositor |
| Status badge: scroll down, size and frames, lost track, size limit | qml/ScrollCaptureOverlay.qml:113-146 | crates/page-capture/src/scroll.rs:545-553 | done | `too_fast_is_lost_track_and_coming_back_resumes` (crates/page-capture/src/scroll.rs:869) |
| Badge above the region, or over its bottom rows (left out of the stitch) on a full-height region | qml/ScrollCaptureOverlay.qml:88-97, src/capture/ScrollCaptureController.cpp:76-95 | crates/page-capture/src/scroll.rs:87-96, crates/page-capture/src/scroll.rs:585-593 | done | `region_rounds_outwards_and_covers_the_full_height` (crates/page-capture/src/scroll.rs:798), `rows_under_the_badge_come_from_a_still_without_it` (crates/page-capture/src/scroll.rs:830) |
| Finish and Cancel buttons | qml/ScrollCaptureOverlay.qml:147-160 | crates/page-capture/src/scroll.rs:576-582, crates/page-capture/src/scroll.rs:381-386 | done | `nothing_stitched_is_cancelled` (crates/page-capture/src/scroll.rs:884) |
| Live preview card beside the region | qml/ScrollCaptureOverlay.qml:165-215 | crates/page-capture/src/scroll.rs:597-634, crates/page-capture/src/scroll.rs:355-358 | done | manual: needs the compositor |
| Enter or Space finishes, Esc cancels (after a click on the badge) | qml/ScrollCaptureOverlay.qml:221-230 | crates/page-capture/src/scroll.rs:638-646 | done | manual: needs a real keyboard |
| Input only on the badge and the card, the region scrolls underneath | qml/ScrollCaptureOverlay.qml:15-30 | crates/page-capture/src/scroll.rs:426-440, crates/page-capture/src/scroll.rs:650-660, X11: crates/page-capture/src/scroll/shape.rs:44-55 (XShape bounding and input) | done | `a_nested_x_server_keeps_both_shapes` (crates/page-capture/src/scroll/shape.rs:85) for X11, otherwise manual: needs the compositor |
| Works on X11, KWin and the ScreenCast portal (GNOME draws the badge through a helper) | src/capture/ScrollCaptureController.cpp:226-299 | crates/page-capture/src/scroll.rs:66-80, crates/page-capture/src/scroll.rs:338-367, crates/page-capture/src/scroll.rs:567-606 | partial (X11 and KWin; the portal only with a layer shell, so not GNOME, and not run: its dialog needs a user) | `received_frames_become_opaque_rgba_stills` (crates/page-capture/src/scroll.rs:1063) |

### Notes

- **W selects the active window (partial, S):** asked from KWin before the overlay maps; the Win32 foreground window is not asked yet, and other Linux desktops have no such query in the original either.
- **Icon style on chips (partial, S):** the system (freedesktop) icon set needs icon theme lookup the kit does not have.
- **Scrolling capture platforms (partial, M):** X11 works; the ScreenCast portal path needs a layer shell (no GNOME helper) and was not run, since its dialog needs a user.
- **Undetermined:** whether the original's per-screen selections (one per overlay, each confirmable) are ever used on purpose, which the port's single selection across monitors would change; whether a click on a port toolbar chip takes the keyboard focus from the overlay (the original's chips are never tab stops, so Space always finishes the shot) was not checked; whether the original's editor ever lists colours picked on the overlay, while the port's overlay popup adds its stroke colour to the shared in-memory recent list (crates/unisic-tools/src/draw.rs:1310-1314).

## Capture backends, modes and after-capture pipeline

Covers how a screenshot is taken (backends, per-desktop routing, capture modes, delay and window hiding, scrolling capture) and what happens to it afterwards (save, clipboard, hooks, filename variables, image formats). Original paths are relative to the original repo root (kit files as `unisic-kit/...`); port paths are relative to the worktree. The region overlay, the capture card and the upload details are audited in their own parts and get one row each here.

### Backends

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| KWin ScreenShot2 (workspace, screen, active screen, active window) | src/capture/KWinScreenShot2.cpp:15, src/capture/KWinScreenShot2.cpp:145-162 | crates/unisic-capture/src/linux/kwin.rs:23-35 | done | `qimage_formats_map_to_channel_order` (crates/unisic-capture/src/linux/kwin.rs:204) |
| KWin authorization through the installed desktop file (`X-KDE-DBUS-Restricted-Interfaces`) | resources/app.unisic.Unisic.desktop.in:12 | crates/unisic-capture/src/linux/kwin.rs:168, crates/unisic-capture/src/linux/kwin.rs:188, src/main.rs:486 | done | `desktop_file_quotes_exec` (crates/unisic-capture/src/linux/kwin.rs:219) |
| xdg-desktop-portal Screenshot, silent first, dialog as the fallback | src/capture/PortalScreenshot.cpp:79-92 | crates/unisic-capture/src/linux/portal.rs:25-42 | done | manual: needs the portal |
| Portal host app id registration | src/capture/CaptureManager.cpp:23-35 | crates/unisic-capture/src/linux/portal.rs:35 | done | manual: needs the portal |
| Portal silent permission pre-granted in the PermissionStore | src/capture/PortalScreenshot.cpp:49-77, src/capture/CaptureManager.cpp:148 | crates/unisic-capture/src/linux/portal.rs:44-82 (`app_ids` and `scope_app_id` as candidateAppIds and scopeAppId, `grant_silent` as ensureSilentPermission), crates/unisic-capture/src/linux/portal.rs:84-88 (again before each silent request), src/main.rs:726-730 (the startup grant, skipped by a dev run that stays off the desktop) | done | `the_permission_goes_to_the_ids_the_portal_may_ask_about` (crates/unisic-capture/src/linux/portal.rs:133); manual: the store write needs a real session bus |
| GNOME Shell Screenshot D-Bus (workspace, window) | src/capture/GnomeScreenshot.cpp:26-30, src/capture/GnomeScreenshot.cpp:110, src/capture/GnomeScreenshot.cpp:116 | crates/unisic-capture/src/linux/gnome.rs:14-23 | done | `shot_goes_to_the_runtime_dir_and_is_unique` (crates/unisic-capture/src/linux/gnome.rs:57) |
| wlr-screencopy (original runs `grim`; port speaks the protocol itself, no grim needed) | src/capture/GrimScreenshot.cpp:8-30 | crates/unisic-capture/src/linux/screencopy.rs:37, crates/unisic-capture/src/linux/screencopy.rs:53 | done | `outputs_side_by_side_at_the_highest_scale` (crates/unisic-capture/src/linux/screencopy.rs:375), `transforms_are_undone` (crates/unisic-capture/src/linux/screencopy.rs:391) |
| Windows GDI capture (virtual screen, monitor, pointer monitor, active window frame, cloaked windows skipped) | src/capture/KWinScreenShot2_win.cpp:50, src/capture/KWinScreenShot2_win.cpp:119-156, src/capture/KWinScreenShot2_win.cpp:233-283 | crates/unisic-capture/src/windows.rs:60-69, crates/unisic-capture/src/windows.rs:101, crates/unisic-capture/src/windows.rs:124, crates/unisic-capture/src/windows.rs:152, crates/unisic-capture/src/windows.rs:236 | done | manual: needs Windows |
| Error lists every backend tried, with desktop-specific advice | src/AppContext.cpp:1229-1254, src/capture/CaptureManager.cpp:115-120, src/capture/CaptureManager.cpp:219-228 | crates/unisic-capture/src/lib.rs:53-74, crates/page-capture/src/lib.rs:608-627 (`guidance`: KDE and GNOME advice as the original's; the KDE text drops the CMake install, since the port writes its desktop entry itself, and the third branch names a portal backend instead of grim, which the port does not use), crates/page-capture/src/lib.rs:630-647 (an important toast, as showToast(captureErrorGuidance(err), true)) | done | `a_closed_portal_dialog_is_a_cancel_and_a_failure_says_what_to_do` (crates/page-capture/src/lib.rs:1327) |

### Desktop routing

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| KDE: KWin first, then the portal chain | src/capture/CaptureManager.cpp:299-321 | crates/unisic-capture/src/linux/mod.rs:88-93 | done | `chain_per_desktop` (crates/unisic-capture/src/linux/mod.rs:242) |
| GNOME: portal, then GNOME Shell, then wlr-screencopy as a rescue | src/capture/CaptureManager.cpp:239-262, src/capture/CaptureManager.cpp:290 | crates/unisic-capture/src/linux/mod.rs:91-93 | done | `chain_per_desktop` (crates/unisic-capture/src/linux/mod.rs:242) |
| niri: wlr-screencopy, then GNOME Shell API, then portal | src/capture/CaptureManager.cpp:183-188, src/capture/CaptureManager.cpp:264-287 | crates/unisic-capture/src/linux/mod.rs:89-91 | done | `chain_per_desktop` (crates/unisic-capture/src/linux/mod.rs:242) |
| Other Wayland (wlroots family): wlr-screencopy first, then portal | src/capture/CaptureManager.cpp:164-167, src/capture/CaptureManager.cpp:276-285 | crates/unisic-capture/src/linux/mod.rs:89 | done | `chain_per_desktop` (crates/unisic-capture/src/linux/mod.rs:242) |
| X11 session never routed to a Wayland compositor | src/capture/CaptureManager.cpp:155-159, src/capture/CaptureManager.cpp:217 | crates/unisic-capture/src/linux/mod.rs:58, crates/unisic-capture/src/linux/mod.rs:81 | done | `x11_never_gets_screencopy` (crates/unisic-capture/src/linux/mod.rs:256) |
| Flatpak skips KWin | src/capture/KWinScreenShot2.cpp:22-23 | crates/unisic-capture/src/linux/mod.rs:62 | done | none |
| Window capture chain (niri GNOME first, KDE KWin, else the interactive portal) | src/capture/CaptureManager.cpp:568-616 | crates/unisic-capture/src/linux/mod.rs:81, crates/unisic-capture/src/linux/portal.rs:26 | done | `chain_per_desktop` (crates/unisic-capture/src/linux/mod.rs:242) |
| Cancelled portal dialog stops the chain and stays silent | src/capture/CaptureManager.cpp:246, src/capture/CaptureManager.cpp:311, src/AppContext.cpp:1483 | crates/unisic-capture/src/linux/mod.rs:239-245, crates/unisic-capture/src/lib.rs:71 (`cancelled`), crates/page-capture/src/lib.rs:600-606 (`taken`: a cancel frees the page and shows nothing) | done | `a_closed_portal_dialog_is_a_cancel_and_a_failure_says_what_to_do` (crates/page-capture/src/lib.rs:1327) |

### Modes

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Full screen (whole workspace) | src/AppContext.cpp:1446-1490 | crates/page-capture/src/lib.rs:379 | done | manual: needs the compositor |
| Full screen scope "screen" (only the screen under the pointer) | src/AppContext.cpp:1451-1453, src/Settings.h:498 | crates/page-capture/src/lib.rs:57, crates/page-capture/src/lib.rs:378 | done | none |
| Region (frozen screens, overlay pick; overlay audited elsewhere) | src/AppContext.cpp:1492, src/AppContext.cpp:1597 | crates/page-capture/src/lib.rs:336-352, crates/page-capture/src/lib.rs:387 | done | `drag_in_any_direction_gives_the_same_rectangle` (crates/page-capture/src/selection.rs:192) |
| Active window (the topmost other window when ours has focus) | src/AppContext.cpp:1806-1835 | crates/page-capture/src/lib.rs:380, crates/unisic-capture/src/linux/kwin.rs:26, crates/unisic-capture/src/linux/kwin.rs:42, crates/unisic-capture/src/windows.rs:152 | done | manual: needs the compositor (`live_window_script_answers`, crates/unisic-capture/src/linux/kwin.rs:213, is `#[ignore]`) |
| Screen under the pointer | src/AppContext.cpp:1640-1643, src/AppContext.cpp:1684-1687, src/capture/CaptureManager.cpp:357-381 | crates/page-capture/src/lib.rs:456, crates/unisic-capture/src/linux/mod.rs:124-160 (KWin asks for its active screen; X11 lists the monitor under the pointer first, XQueryPointer and RandR, and cuts it from the whole desktop), crates/unisic-capture/src/linux/x11.rs:12-45, crates/unisic-capture/src/windows.rs:124 | done (KWin, X11 and Windows; another Wayland desktop takes its first output, where Qt knows the pointer only over its own windows) | `the_pointer_monitor_comes_first_then_the_primary` (crates/unisic-capture/src/linux/x11.rs:83), `a_nested_x_server_reports_the_monitor_under_its_pointer` (crates/unisic-capture/src/linux/x11.rs:110) |
| Monitor by name (tray submenu, `--screen`), wrong name lists the connected ones | src/AppContext.cpp:1645-1648, src/AppContext.cpp:1692-1702 | crates/page-capture/src/lib.rs:383-386, crates/unisic-capture/src/linux/mod.rs:105-120 | done | `one_screen_is_cut_from_the_workspace` (crates/unisic-capture/src/linux/mod.rs:304) |
| Repeat last region (stored as `screen|x,y,w,h`) | src/AppContext.cpp:1706-1783, src/Settings.h:490 | crates/page-capture/src/lib.rs:117-124, crates/page-capture/src/lib.rs:139-143, crates/page-capture/src/lib.rs:279-286 | done | `a_region_is_cropped_in_the_screens_logical_pixels` (crates/page-capture/src/lib.rs:1133) |
| OCR region (pick, recognize QR then text, copy) | src/AppContext.cpp:630, src/AppContext.cpp:1785-1804, src/AppContext.cpp:982 | crates/page-capture/src/lib.rs:379, crates/page-capture/src/lib.rs:397, crates/page-capture/src/lib.rs:449, crates/page-capture/src/after.rs:41 | done | `read_text_takes_its_crop_and_the_others_go_on` (crates/page-capture/src/lib.rs:1153) |
| Measure (region overlay with the Measure tool) | src/AppContext.cpp:655-658, src/AppContext.cpp:1497-1500 | crates/page-capture/src/lib.rs:378, crates/page-capture/src/lib.rs:396, crates/page-capture/src/region.rs:183 | done | none |
| Copy last capture (hotkey, tray), "No capture to copy yet" | src/AppContext.cpp:606, src/AppContext.cpp:4195-4198, src/AppContext.cpp:4216-4225 | crates/page-capture/src/after.rs:179-195 (the capture as PNG bytes, kept by `finish` at crates/page-capture/src/after.rs:209), src/main.rs:747 | done | `copy_last_before_any_capture_says_so` (crates/page-capture/src/after.rs:358); manual: take a capture, then the Copy last capture hotkey or tray item pastes it and says "Copied to clipboard" |
| One capture at a time ("Another capture is already active") | src/AppContext.cpp:612, src/AppContext.cpp:1459-1462 | crates/page-capture/src/lib.rs:218-228 (`InFlight`, set from the press until the shot or the picked region arrives), crates/page-capture/src/lib.rs:296, crates/page-capture/src/lib.rs:343, crates/page-capture/src/lib.rs:485 (the page, the tray, the hotkeys and a window on another page all check it) | done (dropped without a word, as the original; the busy answer to a forwarded `--output` is that row's) | `a_capture_asked_for_while_one_is_in_flight_is_dropped` (crates/page-capture/src/lib.rs:1251) |

### Delay and window hiding

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Capture delay (`captureDelayMs`, default 200 ms), countdown for a second or more | src/AppContext.cpp:1193-1222, src/Settings.h:458 | crates/page-capture/src/lib.rs:51, crates/page-capture/src/lib.rs:286, crates/page-capture/src/lib.rs:376-387, crates/page-capture/src/lib.rs:398 | done | `the_delay_is_milliseconds_and_a_countdown_rounds_up` (crates/page-capture/src/lib.rs:1103) |
| Hide the own window while capturing, with a 180 ms settle | src/AppContext.cpp:1384-1420, src/AppContext.cpp:1422-1430, src/Settings.h:465 | crates/page-capture/src/lib.rs:332-380 (the Capture page), crates/page-capture/src/lib.rs:538-545 and 564-615 (the window open on another page, src/main.rs:634; a scrolling capture keeps it down, clicks passing through, until the capture ends) | partial (the window counts as on screen when it has focus: gpui has no exposed or minimized state, which the original checks before hiding) | manual: needs the compositor |
| Include the pointer in the shot | src/Settings.h:438, src/capture/KWinScreenShot2_win.cpp:30-48, src/capture/GrimScreenshot.cpp:20 | crates/page-capture/src/lib.rs:55, crates/unisic-capture/src/lib.rs:75 | partial (KWin, GNOME Shell and wlr-screencopy draw it; Windows ignores it, crates/unisic-capture/src/windows.rs:60) | none |
| Do not disturb while capturing | src/AppContext.cpp:1350-1351, src/AppContext.cpp:1261-1263, src/Settings.h:562 | crates/page-capture/src/lib.rs:309, crates/page-capture/src/lib.rs:365, crates/page-capture/src/lib.rs:512, crates/page-capture/src/lib.rs:655, crates/unisic-shell/src/notify.rs:207-236 | done (KDE only, as the original) | manual: fake notification server on a private bus took Inhibit at the capture's start and UnInhibit at its end |

### Scrolling capture

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Scrolling capture on KWin Wayland | src/AppContext.cpp:1502-1585, src/capture/ScrollCaptureController.cpp:233-258 | crates/page-capture/src/scroll.rs:48-70, crates/unisic-capture/src/linux/mod.rs:165-171 | done | `scrolled_stills_give_the_page` (crates/page-capture/src/scroll.rs:816) |
| Scrolling capture on X11 (shared-memory grabber) | src/capture/ScrollCaptureController.cpp:227-228, src/capture/ScrollCaptureController.cpp:290-300, unisic-kit/src/record/X11ShmGrabber.cpp:76 | crates/page-capture/src/scroll.rs:338-345, crates/page-capture/src/scroll.rs:369-390, crates/page-capture/src/scroll/shape.rs, crates/unisic-record/src/x11.rs | done (end to end on a rootful Xwayland: a 300x2850 stitch equal to the page, row for row) | `a_stream_without_a_new_frame_repeats_only_when_asked` (crates/page-capture/src/scroll.rs:1079), `a_nested_x_server_keeps_both_shapes` (crates/page-capture/src/scroll/shape.rs:85) |
| Scrolling capture through the ScreenCast portal (GNOME, wlroots) | src/capture/ScrollCaptureController.cpp:263-289 | crates/page-capture/src/scroll.rs:346-360 (unisic_record's portal source) | partial (only with a layer shell for the overlay, so not GNOME; not run: the portal's dialog needs a user) | none |
| Scrolling capture on Windows (DXGI duplication) | unisic-kit/src/record/X11ShmGrabber_win.cpp:3-13, unisic-kit/src/record/X11ShmGrabber_win.cpp:487-490 | missing: crates/unisic-capture/src/windows.rs:47-57 | missing | none |
| Stitcher (sticky headers, overlays, sidebars, scroll up and back) | src/capture/ScrollStitcher.cpp:111, src/capture/ScrollStitcher.cpp:533 | crates/unisic-capture/src/stitch.rs | done | `random_walk_is_byte_exact` (crates/unisic-capture/src/stitch.rs:1346), `sticky_header_and_footer_appear_once` (crates/unisic-capture/src/stitch.rs:991) |
| Too small a selection refused | src/AppContext.cpp:1545-1550, src/capture/ScrollStitcher.h:24-25 | crates/page-capture/src/scroll.rs:58-62 | done | none |
| Lost track and size cap states | src/capture/ScrollCaptureController.cpp:404-421, src/capture/ScrollStitcher.h:47 | crates/page-capture/src/scroll.rs:169, crates/page-capture/src/scroll.rs:220-231 | done | `too_fast_is_lost_track_and_coming_back_resumes` (crates/page-capture/src/scroll.rs:869), `size_cap_stops_growth` (crates/unisic-capture/src/stitch.rs:1314) |
| Badge outside the region; rows under it taken from a clean still on Finish | src/capture/ScrollCaptureController.cpp:84-85, src/capture/ScrollCaptureController.cpp:428 | crates/page-capture/src/scroll.rs:31, crates/page-capture/src/scroll.rs:250 | done | `rows_under_the_badge_come_from_a_still_without_it` (crates/page-capture/src/scroll.rs:830) |
| Finish and Cancel (Escape); nothing stitched ends as cancelled | src/capture/ScrollCaptureController.cpp:139, src/capture/ScrollCaptureController.cpp:183 | crates/page-capture/src/scroll.rs:237, crates/page-capture/src/scroll.rs:577, crates/page-capture/src/scroll.rs:643 | done | `nothing_stitched_is_cancelled` (crates/page-capture/src/scroll.rs:884) |
| Force-blur warning (Better Blur blurs the frame) | src/AppContext.cpp:3999-4018, src/capture/KWinForceBlur.cpp:81 | missing | missing | none |

### After-capture pipeline

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Per-hotkey task presets and their upload server (`fullScreenTask`, `regionTask`, `windowTask`) | src/AppContext.cpp:613-627, src/AppContext.cpp:669-692 | crates/unisic-shell/src/lib.rs:425, crates/page-capture/src/lib.rs:79-89, crates/unisic-after/src/options.rs:117 | done | `a_hotkey_task_replaces_the_four_switches` (crates/unisic-after/src/options.rs:194) |
| Watermark stamped on the capture | src/AppContext.cpp:4057, src/AppContext.cpp:4310 | crates/page-capture/src/after.rs:151-157, crates/page-capture/src/after.rs:222-238, crates/page-settings/src/watermark.rs:258-275 | done | `a_capture_is_stamped_only_with_the_watermark_on` (crates/page-capture/src/after.rs:271), `a_capture_is_stamped_and_what_the_stamp_misses_is_left_exact` (crates/page-settings/src/watermark.rs:429) |
| Capture sound | src/AppContext.cpp:4061-4062, src/AppContext.cpp:5127-5129 | crates/page-capture/src/after.rs:102-106, crates/unisic-shell/src/sound.rs:80-82 | done | manual: needs real audio |
| Save and clipboard run side by side | src/AppContext.cpp:4069-4115 | crates/page-capture/src/after.rs:101-132 | done | none |
| Copy to the clipboard on Wayland (wl-copy, data-control, KDE force-image mime) | src/AppContext.cpp:6169-6200 | crates/page-capture/src/after.rs:83-89, crates/unisic-after/src/clipboard.rs:12-15, crates/unisic-after/src/clipboard.rs:58-66 | done | manual: needs the compositor (`live_image_reaches_the_compositor`, crates/unisic-after/src/clipboard.rs:228, is `#[ignore]`) |
| Copy to the clipboard on X11 and Windows | src/AppContext.cpp:6171 | crates/page-capture/src/after.rs:92-97 | done | manual: needs a desktop clipboard |
| External action after capture (temp PNG for an unsaved shot, 10 to 3600 s timeout) | src/AppContext.cpp:4119-4120, src/AppContext.cpp:5053-5126, src/actions/ExternalActionRunner.h:16-28 | crates/page-capture/src/after.rs:232 (after save and copy), crates/page-capture/src/action.rs:25-120 (four at a time, "External action failed/created/finished" toasts, the created file into History, the files still read kept from trash after upload), crates/unisic-after/src/action.rs:105-170 (start, timeout, merged output as the error, cleanup). The scratch file of an unsaved shot is a real PNG (the original writes the save format's bytes under a .png name) | done | `the_program_runs_four_at_a_time_and_its_file_is_not_trashed_meanwhile` (crates/page-capture/src/action.rs:127), `a_run_reports_its_output_its_words_or_its_code` (crates/unisic-after/src/action.rs:212), `a_hung_program_is_stopped_and_a_scratch_input_always_goes` (crates/unisic-after/src/action.rs:232); manual: `cp $input $output` on a capture gives the `-action` file, its History entry and the toast |
| Capture counted in the statistics | src/AppContext.cpp:4131-4132 | missing | missing | none |
| History entry for every capture | src/AppContext.cpp:4133-4134 | crates/page-capture/src/after.rs:99-129, crates/page-capture/src/after.rs:192 | done | `an_unsaved_capture_and_a_trashed_upload_keep_their_entry_for_the_link` (crates/unisic-history/src/lib.rs:740) |
| Hand-off to the capture card (card audited elsewhere) | src/AppContext.cpp:4136-4140 | crates/page-capture/src/after.rs:150-152, crates/page-capture/src/card.rs:82 | done | none |
| Upload hook (details in the uploads part) | src/AppContext.cpp:4142-4180 | crates/page-capture/src/after.rs:144-146, crates/page-capture/src/after.rs:27-32, crates/page-capture/src/upload.rs:107 | done | `an_upload_ends_in_the_history_entry_and_a_failure_names_the_picked_server` (crates/page-capture/src/upload.rs:217) |
| "Saved <path>" toast when not uploading | src/AppContext.cpp:4181-4182 | crates/page-capture/src/after.rs:207-210 | done | none |
| Open the editor | src/AppContext.cpp:4185-4186 | crates/page-capture/src/after.rs:35-37, crates/page-capture/src/after.rs:147-149 | done | none |
| Filename counter `%i%` raised once per capture | src/AppContext.cpp:4203-4204 | crates/page-capture/src/after.rs:139-141 | done | none |
| Save failure reported | src/AppContext.cpp:4109-4111 | crates/page-capture/src/after.rs:101-121 (the original's two texts as important toasts, the reason in the log) | done (while the main window is closed the toast reaches nobody; the system notification fallback is the shell's row "A problem toast goes out as a system notification") | none |
| CLI one-shot capture to a file (CLI audited elsewhere) | src/main.cpp:67-69, src/main.cpp:230-245, src/main.cpp:283-295, src/AppContext.cpp:4070-4085 | src/main.rs:621-640 (`cli_output`), crates/page-capture/src/lib.rs:563-575 (`cli_shot`), crates/page-capture/src/after.rs:308-330 (`save_cli`: the file or stdout, no history) | done (a GIF recording to a file is page_record::cli's) | `exact_save_keeps_the_name_it_was_given` (crates/unisic-after/src/save.rs:437), `output_takes_one_shot` (src/cli.rs) |

### Saving

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Save to disk automatically | src/AppContext.cpp:4047, src/AppContext.cpp:4104-4105, src/Settings.h:434 | crates/page-capture/src/after.rs:75-80, crates/page-capture/src/after.rs:105-108, crates/unisic-after/src/save.rs:141 | done | `auto_save_follows_the_options_and_never_overwrites` (crates/unisic-after/src/save.rs:277) |
| Save folder, with a default | src/Settings.h:431 | crates/page-capture/src/lib.rs:47, crates/unisic-after/src/save.rs:142 | done | `auto_save_follows_the_options_and_never_overwrites` (crates/unisic-after/src/save.rs:277) |
| Month subfolders (`yyyy-MM`) | src/AppContext.cpp:5811-5821, src/Settings.h:862 | crates/unisic-after/src/save.rs:143-145 | done | `auto_save_follows_the_options_and_never_overwrites` (crates/unisic-after/src/save.rs:277) |
| Never overwrite (`-1`, `-2` suffix) | src/AppContext.cpp:6126-6128 | crates/unisic-after/src/save.rs:157-164 | done | `auto_save_follows_the_options_and_never_overwrites` (crates/unisic-after/src/save.rs:277) |
| A short write removes the cut-off file | src/AppContext.cpp:6130-6137 | crates/unisic-after/src/save.rs:193-199 | done | none |
| Ask where to save | src/AppContext.cpp:4086-4103, src/Settings.h:856 | crates/page-capture/src/after.rs:198-210, crates/unisic-after/src/save.rs:155 (`save_chosen`) | done | `a_chosen_file_is_replaced_and_a_changed_name_never_replaces_one` (crates/unisic-after/src/save.rs:373), manual: needs the file dialog portal |
| Fallback notes ("Saved as PNG to keep transparency", "GIF needs ffmpeg") | src/AppContext.cpp:6116-6121 | crates/unisic-after/src/save.rs:31, crates/unisic-after/src/save.rs:44-52, crates/page-capture/src/after.rs:118 | done | `what_a_format_cannot_hold_becomes_png` (crates/unisic-after/src/save.rs:259) |
| Strip metadata | src/AppContext.cpp:6097-6101 | crates/unisic-after/src/save.rs:25-58 (the encoders write none) | done | none |
| Auto-convert large files | src/AppContext.cpp:5923-5960, src/AppContext.cpp:6141-6142, src/Settings.h:519 | crates/page-capture/src/after.rs:127-133, crates/unisic-after/src/save.rs:191 (`convert_if_large`) | done | `a_large_file_is_converted_only_when_that_makes_it_smaller` (crates/unisic-after/src/save.rs:415) |
| Open the file after saving | src/AppContext.cpp:6143-6144, src/Settings.h:554 | crates/page-capture/src/after.rs:226-228, crates/page-capture/src/after.rs:285-288 (CLI) | done | manual: opens the desktop's viewer |

### Filename variables

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| `%date%`, `%time%`, `%datetime%` | src/FilenameTemplate.h:23-25 | crates/unisic-after/src/template.rs:29-31 | done | `tokens_expand` (crates/unisic-after/src/template.rs:167) |
| `%unix%` | src/FilenameTemplate.h:26 | crates/unisic-after/src/template.rs:32 | done | `tokens_expand` (crates/unisic-after/src/template.rs:167) |
| `%rand%` (eight lowercase hex characters) | src/FilenameTemplate.h:27-28 | crates/unisic-after/src/template.rs:33, crates/unisic-after/src/template.rs:45-47 | done | `rand_token` (crates/unisic-after/src/template.rs:177) |
| `%i%` counter | src/FilenameTemplate.h:29 | crates/unisic-after/src/template.rs:34 | done | `tokens_expand` (crates/unisic-after/src/template.rs:167) |
| Empty template falls back to `Unisic_%date%_%time%` | src/FilenameTemplate.h:20-22 | crates/unisic-after/src/template.rs:6, crates/unisic-after/src/template.rs:26-27 | done | `empty_falls_back_to_default` (crates/unisic-after/src/template.rs:148) |
| Characters a file name cannot hold become `_` | src/FilenameTemplate.h:30-31 | crates/unisic-after/src/template.rs:34 | done | `illegal_chars_replaced` (crates/unisic-after/src/template.rs:185) |
| Leading and trailing dots and spaces dropped | src/FilenameTemplate.h:32-43 | crates/unisic-after/src/template.rs:35-39 | done | `hidden_and_trailing_names_rejected` (crates/unisic-after/src/template.rs:190) |
| Windows device names (`nul`, `COM1`) escaped | src/FilenameTemplate.h:44-51 | crates/unisic-after/src/template.rs:40-41, crates/unisic-after/src/template.rs:49-56 | done | `windows_device_names_escaped` (crates/unisic-after/src/template.rs:201) |
| Token list offered to the Settings field | src/FilenameTemplate.h:75-80 | crates/unisic-after/src/template.rs:9-16 | done | `offered_tokens_expand` (crates/unisic-after/src/template.rs:216) |

### Formats

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| PNG | src/ImageEncode.cpp:83-90 | crates/unisic-after/src/save.rs:56-58 | done | `each_format_decodes_as_itself` (crates/unisic-after/src/save.rs:240) |
| JPG at the quality setting, PNG when the shot has transparency | src/ImageEncode.cpp:11-25, src/ImageEncode.cpp:48-66, src/Settings.h:509 | crates/unisic-after/src/save.rs:31-38, crates/page-capture/src/lib.rs:52 | done | `what_a_format_cannot_hold_becomes_png` (crates/unisic-after/src/save.rs:259) |
| WebP at the quality setting | src/ImageEncode.cpp:67-78 | crates/unisic-after/src/save.rs:40-48 (lossy below 100 through ffmpeg's libwebp, `lossy_webp` and `through_ffmpeg` at crates/unisic-after/src/save.rs:125-150; lossless at 100 or without ffmpeg; PNG above 16383 px a side, as the original's encoder failure) | done | `webp_is_lossless_at_100_and_lossy_with_its_alpha_below` (crates/unisic-after/src/save.rs:370), `each_format_decodes_as_itself` (crates/unisic-after/src/save.rs:351) |
| Still GIF through ffmpeg, PNG without it | src/ImageEncode.cpp:37-47 | crates/unisic-after/src/save.rs:50-53, crates/unisic-after/src/save.rs:111-137 | done | `what_a_format_cannot_hold_becomes_png` (crates/unisic-after/src/save.rs:259) |

### Notes

- **Watermark on captures (done):** `finish` and `save_cli` stamp through `crates/page-capture/src/after.rs:224`.
- **External action (done):** `crates/page-capture/src/action.rs:25` runs it after a capture, four at a time, with a scratch PNG for an unsaved shot; trash after upload leaves a file it still reads. A recording calls the same function.
- **Copy last capture (done):** `finish` keeps the capture as PNG bytes, `crates/page-capture/src/after.rs:147` copies them.
- **Scrolling capture beyond KWin Wayland and X11 (partial, M):** the ScreenCast portal path is wired through the recording sources but not run and not on GNOME; Windows DXGI has no still source.
- **Force-blur warning (missing, S):** read kwinrc as `src/capture/KWinForceBlur.cpp:81` does and toast once after a scrolling capture.
- **Portal PermissionStore pre-grant (missing, S):** without it GNOME may show the screenshot dialog where the original is silent.
- **Delay, window hiding, single capture guard (partial, S):** take `captureDelayMs` in milliseconds, add a countdown toast, and hide the window and guard in the headless path too.
- **Screen under the pointer (partial, S to M):** needs a pointer position on non-KWin Wayland and on X11.
- **Windows pointer in the shot (partial, S):** draw the cursor into the GDI capture as `src/capture/KWinScreenShot2_win.cpp:30` does.
- **Error advice and silent cancel (partial, S):** add the per-desktop hints of `src/AppContext.cpp:1229` and skip the error when the portal answers "cancelled".
- **History and feedback (partial, S to M):** an unsaved capture gets no History entry (`Store::add_link` now takes an entry without a file); no "Saved <path>" toast; a save failure in a headless capture is dropped; statistics are not counted.
- **WebP quality (partial, S, dependency):** the `image` crate has no lossy WebP encoder; lossy needs libwebp.
- **CLI (partial, S):** `--delay`, `--output -` and gif, and no History entry in CLI mode; details in the CLI part.
- Undetermined: the Developer pane's "Template variables" check runs `crates/unisic-settings/src/filename.rs:35`, a second copy of `crates/unisic-after/src/template.rs:25`, so it does not prove the save path; the original's `m_kwinDenied` memo (`src/capture/CaptureManager.cpp:306-307`) has no port twin, which only costs a failed KWin call per capture after a denial, not verified live; live backends, the clipboard and Windows were not exercised (brief forbids running the app).

## Recording, GIF and instant replay

Covers `src/record/*`, `qml/RecordBorder.qml`, `qml/ClipOsd.qml`, `qml/ClipStatusDot.qml`, `qml/components/ClipOsdPill.qml`, `qml/components/ClipOsdPreview.qml`, `qml/components/ClipStatusDotMark.qml` and the recording entry points of `src/AppContext.cpp`. The trim window and the Record and Clips page controls are other parts. Original paths are relative to the `unisic` repo, kit paths start with `unisic-kit/`, port paths are relative to the worktree.

### Starting, stopping and pausing

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| GIF of a picked region | src/AppContext.cpp:1841-1852 | crates/page-record/src/lib.rs:188-197, crates/page-record/src/session.rs:202-229 | done | manual: needs real pointer |
| GIF of the full screen | src/AppContext.cpp:1854-1862, src/record/GifRecorder.cpp:601-611 | crates/page-record/src/session.rs:279-288, crates/page-record/src/session.rs:246-266 (the screen under the pointer first: KWin's active output, the X server's pointer; elsewhere the compositor's first, where the portal dialog picks) | done | `the_screen_under_the_pointer_comes_first` (crates/page-record/src/session.rs:496), manual: needs the compositor |
| Video of the full screen | src/AppContext.cpp:1870-1878, src/record/GifRecorder.cpp:601-611 | crates/page-record/src/session.rs:279-288, crates/page-record/src/session.rs:246-266 (the screen under the pointer first, as for a GIF) | done | `the_screen_under_the_pointer_comes_first` (crates/page-record/src/session.rs:496), manual: needs the compositor |
| Video of a picked region | src/AppContext.cpp:1880-1891 | crates/page-record/src/lib.rs:188-197, crates/page-record/src/session.rs:202-229 | done | manual: needs real pointer |
| Video of a window on KWin (click to pick) | src/AppContext.cpp:1893-1913, src/record/GifRecorder.cpp:594-600, src/record/GifRecorder.cpp:655-687 | crates/page-record/src/session.rs:278-281, crates/unisic-record/src/source.rs:136, crates/unisic-record/src/kwin_cast.rs:42, crates/unisic-record/src/kwin_window.rs:111-126 (queryWindowInfo, 60 s; no uuid is "No window was picked"), crates/unisic-record/src/source.rs:180-191 (a cancelled pick opens no portal) | done | `a_pick_without_a_window_id_is_no_pick` (crates/unisic-record/src/kwin_window.rs:134), `a_cancelled_kwin_pick_opens_no_portal` (crates/unisic-record/src/source.rs:258), manual: needs a click in KWin |
| Video of a window through the portal picker | src/record/GifRecorder.cpp:721-735 | crates/unisic-record/src/source.rs:136, crates/unisic-record/src/portal.rs:76 | done | manual: needs the portal |
| Window recording refused where no picker exists (X11) | src/AppContext.cpp:1896-1903 | crates/page-record/src/lib.rs:234-238 (the tray, the hotkey and the dev hook get the original's toast) | done | `a_window_recording_without_a_picker_starts_nothing` (crates/page-record/src/lib.rs:737) |
| Window recording on Windows (the window's area as a region) | src/AppContext.cpp:1904-1906, src/AppContext.cpp:1915-1970 | missing | missing | none |
| MP4 output (videoFormat) | src/AppContext.cpp:1864-1868 | crates/page-record/src/lib.rs:130, crates/unisic-record/src/lib.rs:891-897 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| WebM output (videoFormat) | src/AppContext.cpp:1864-1868, src/record/GifRecorder.cpp:2475-2560 | crates/page-record/src/lib.rs:130, crates/unisic-record/src/ffmpeg.rs:273-325 | done | `encoder_choice_and_fallback` (crates/unisic-record/src/ffmpeg.rs:327) |
| GIF output, two-pass palette | src/record/GifRecorder.cpp:2376-2474 | crates/unisic-record/src/lib.rs:886-890, crates/unisic-record/src/ffmpeg.rs:171-186 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Stop recording | src/AppContext.cpp:1972-1975, src/record/GifRecorder.cpp:1613 | crates/page-record/src/session.rs:122-127, crates/unisic-record/src/lib.rs:308 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Pause and resume | src/AppContext.cpp:1977-1986, src/record/GifRecorder.cpp:213 | crates/page-record/src/session.rs:129-135, crates/unisic-record/src/lib.rs:322 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Paused time cut from picture and sound | src/record/GifRecorder.cpp:2258-2375 | crates/unisic-record/src/lib.rs:873-877, crates/unisic-record/src/ffmpeg.rs:188 | done | `pauses_are_cut_from_both_streams` (crates/unisic-record/src/ffmpeg.rs:355) |
| Countdown before the first frame (recordCountdownSec, 0 to 10) | src/AppContext.cpp:2367-2395, src/AppContext.cpp:2443-2470 | crates/page-record/src/lib.rs:139, crates/page-record/src/session.rs:249-293 | done | manual: needs the compositor |
| Countdown number inside the region frame | qml/RecordBorder.qml:155-200, src/AppContext.cpp:2405-2409 | crates/page-record/src/session.rs:264-267, crates/page-record/src/border.rs:180-185 | done | manual: needs the compositor |
| Countdown disc in the middle of the screen (screen, window) | src/AppContext.cpp:2410-2438, qml/RecordBorder.qml:165-180 | crates/page-record/src/session.rs:377-404 (a window's disc on the screen under the pointer, sized to its stream: Recorder::size over the screen's scale), crates/page-record/src/session.rs:260-269, crates/page-record/src/border.rs:71-79, crates/unisic-record/src/lib.rs:323-327 | done | `the_countdown_disc_follows_the_recorded_target` (crates/page-record/src/border.rs:223), `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:1034), manual: needs the compositor |
| Countdown as toasts when no overlay opens | src/AppContext.cpp:2440-2461 | crates/page-record/src/session.rs:359-375 | done | manual: on a compositor without layer shell a counted-down recording shows "Recording in 3…", 2, 1 as toasts |
| Duration limit ends the recording (gifMaxDurationSec, videoMaxDurationSec) | src/record/GifRecorder.cpp:1463-1464 | crates/page-record/src/lib.rs:128, crates/page-record/src/lib.rs:132, crates/unisic-record/src/lib.rs:168, crates/unisic-record/src/lib.rs:762 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Hotkeys: record GIF, record video, record screen, GIF screen, record window (a second press stops), pause | src/AppContext.cpp:631-654 | crates/unisic-shell/src/binder.rs:730-745, src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641), manual: a bound key starts and a second press stops |
| Tray entries: record video (region, full screen, window), record GIF (region, full screen), stop | src/AppContext.cpp:7204-7215 | crates/unisic-shell/src/tray.rs:18-25, crates/unisic-shell/src/tray.rs:260, crates/unisic-shell/src/lib.rs:391-398, src/main.rs:732, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641), manual: needs a tray host |
| `--gif`: record a picked region as a GIF | src/main.cpp:64, src/main.cpp:1092 | crates/unisic-shell/src/instance.rs:27-68 (no file: the app picks the region), crates/page-record/src/cli.rs:20-117 (with --output) | done | `commands_parse_and_cross_the_wire` (crates/unisic-shell/src/instance.rs:243), `cli` (crates/page-record/src/cli.rs:186) |
| Recording CLI: `--record`, `--area`, `--duration`, `--audio`, `--source`, `--countdown` | none (port-only) | crates/page-record/src/cli.rs:7-17, crates/page-record/src/cli.rs:120-170 | not applicable (port-only addition) | `cli` (crates/page-record/src/cli.rs:182) |

### Capture sources and platform paths

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| KWin screencast of a region or a screen (no dialog) | src/record/GifRecorder.cpp:568-618 | crates/unisic-record/src/kwin_cast.rs:31-45, crates/unisic-record/src/source.rs:119 | done | manual: needs the compositor |
| KWin failure falls back to the portal | src/record/GifRecorder.cpp:629-644 | crates/unisic-record/src/source.rs:139 | done | manual: needs the compositor |
| KWin stills as a frame source (`kwin-shot`) | none (port-only) | crates/unisic-record/src/source.rs:122-126 | not applicable (port-only addition) | manual: needs the compositor |
| Portal ScreenCast with the share dialog | src/record/GifRecorder.cpp:689-736 | crates/unisic-record/src/portal.rs:60-94, crates/unisic-record/src/source.rs:127-135 | done | manual: needs the portal |
| Portal restore token (no dialog next time, not kept for multi-monitor full screen) | src/record/GifRecorder.cpp:190-198, 706-735, ../unisic-kit/src/capture/ScreenCastSession.cpp:140-200 | crates/unisic-record/src/portal.rs:60-93 (the keys in `portal-tokens.json` beside the settings), 105-154 (persist mode 2 from portal version 4), crates/unisic-record/src/source.rs:140-167 | done | `tokens_are_kept_by_name_and_forgotten_when_empty` (crates/unisic-record/src/portal.rs:217); manual: on a portal desktop record a region twice, the second asks nothing; with two monitors a full-screen recording asks every time |
| Wrong-monitor guard for a region | src/record/GifRecorder.cpp:746-790, src/record/StreamGeometry.h:1-20 | crates/unisic-record/src/portal.rs:161-190, crates/unisic-record/src/source.rs:149-160 (one round without the token, then the original's message) | done | `a_stream_is_the_monitor_or_it_is_not` (crates/unisic-record/src/portal.rs:194), `stream_places_read_from_the_portal_answer` |
| X11 session (MIT-SHM grab, XFixes pointer) | src/record/GifRecorder.cpp:325-330, src/record/GifRecorder.cpp:823-855, src/record/GifRecorder.cpp:520-553, unisic-kit/src/record/X11ShmGrabber.h:13-21 | crates/unisic-record/src/x11.rs:18-230 (MIT-SHM, GetImage when the server refuses the segment, XFixes pointer samples, RandR screens with the one under the pointer first), crates/unisic-record/src/source.rs:125-128, crates/unisic-record/src/lib.rs:173-182 (the bare pointer is drawn without the highlight), crates/page-record/src/session.rs:243-250, crates/page-record/src/lib.rs:100-102, crates/unisic-shell/src/dialogs.rs:166-174 | done | `grabs_an_xvfb_screen_with_its_pointer` (crates/unisic-record/src/x11.rs:248), `formats_and_pointer_pictures_read_like_the_original` (crates/unisic-record/src/x11.rs:236), `a_direct_grab_draws_the_bare_pointer_without_the_highlight` (crates/unisic-record/src/lib.rs:988) |
| Windows (DXGI duplication, GDI fallback) | unisic-kit/src/record/X11ShmGrabber_win.cpp:1-15 | crates/unisic-record/src/source.rs:145-149 (returns an error) | missing | none |
| Sharing stopped or window closed finishes the file | src/record/GifRecorder.cpp:645-652, src/record/GifRecorder.cpp:699-705 | crates/unisic-record/src/pw.rs:177-178, crates/unisic-record/src/lib.rs:768-773 | done | manual: needs the compositor |
| Window resized during a recording | src/record/GifRecorder.cpp:1526-1538 | crates/unisic-record/src/lib.rs:787-799 (a frame of another size is not taken: the last good one is written until the size is back) | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:1034) |
| Lossless intermediate in the cache folder, not /tmp | src/record/GifRecorder.cpp:954-959, src/record/GifRecorder.cpp:1129-1216 | crates/unisic-record/src/lib.rs:456-470, crates/unisic-record/src/ffmpeg.rs:152 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Wedged encoder killed, what it wrote kept | src/record/GifRecorder.cpp:1696-1730 | crates/unisic-record/src/lib.rs:564-590 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Even sides for 4:2:0 video | src/record/GifRecorder.cpp:913-916 | crates/unisic-record/src/ffmpeg.rs:291-292 | done | none |

### Encoding, quality and files

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| GIF frame rate (gifFps) | src/record/GifRecorder.cpp:927 | crates/page-record/src/lib.rs:126, crates/unisic-record/src/lib.rs:155 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| GIF quality, palette 0 to 2 (gifQuality) | src/record/GifRecorder.cpp:2376-2431 | crates/page-record/src/lib.rs:127, crates/unisic-record/src/ffmpeg.rs:171-186 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Video frame rate (videoFps) | src/record/GifRecorder.cpp:927 | crates/page-record/src/lib.rs:129, crates/unisic-record/src/lib.rs:155 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Video quality as CRF (videoQualityPercent) | src/record/VideoQuality.h:25, src/record/GifRecorder.cpp:2520 | crates/page-record/src/lib.rs:131, crates/unisic-record/src/ffmpeg.rs:166 | done | `crf_scale_matches_the_original` (crates/unisic-record/src/ffmpeg.rs:350) |
| Video encoder auto, software, NVENC, VAAPI (videoEncoder) | src/record/GifRecorder.cpp:2475-2530 | crates/page-record/src/lib.rs:148, crates/unisic-record/src/ffmpeg.rs:273-325 | done | `encoder_choice_and_fallback` (crates/unisic-record/src/ffmpeg.rs:327) |
| AV1 NVENC for WebM, VP9 otherwise | src/record/GifRecorder.cpp:2531-2545 | crates/unisic-record/src/ffmpeg.rs:275, crates/unisic-record/src/ffmpeg.rs:300-307 | done | `encoder_choice_and_fallback` (crates/unisic-record/src/ffmpeg.rs:327) |
| Save folder (videoSaveDirectory), a GIF too | src/record/GifRecorder.cpp:950 | crates/page-record/src/session.rs:292-300, crates/page-record/src/session.rs:392-400 | done | `a_gif_goes_where_a_video_goes_in_its_month` (crates/page-record/src/session.rs:448) |
| Month subfolders for recordings (dateSubfolders) | src/record/GifRecorder.cpp:946-953 | crates/page-record/src/session.rs:392-400 | done | `a_gif_goes_where_a_video_goes_in_its_month` (crates/page-record/src/session.rs:448) |
| File name `Unisic_<date>_<time>.<ext>` | src/record/GifRecorder.cpp:940-941, src/record/GifRecorder.cpp:996 | crates/unisic-record/src/lib.rs:419-435 | done | none |
| Poster frame for the history thumbnail | src/AppContext.cpp:3877-3943 | crates/page-record/src/session.rs:67-90, crates/unisic-record/src/lib.rs:439-453 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |

### Audio

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| System audio (recordSystemAudio) | src/record/GifRecorder.cpp:1049-1051, src/record/AudioCapture.cpp:34-51 | crates/page-record/src/lib.rs:141, crates/unisic-record/src/lib.rs:665-690 | done | `plans_the_tracks` (crates/unisic-record/src/audio.rs:288) |
| Microphone (recordMicrophone) | src/record/GifRecorder.cpp:1052-1054 | crates/page-record/src/lib.rs:142, crates/unisic-record/src/lib.rs:665-690 | done | `plans_the_tracks` (crates/unisic-record/src/audio.rs:288) |
| Microphone source (microphoneSource) | src/record/GifRecorder.cpp:1057, src/record/AudioCapture.cpp:23 | crates/page-record/src/lib.rs:143, crates/unisic-record/src/audio.rs:129 | done | `plans_the_tracks` (crates/unisic-record/src/audio.rs:288) |
| One application's audio through pw-record (recordAppAudioApps) | src/record/GifRecorder.cpp:1070-1100 | crates/page-record/src/lib.rs:144, crates/unisic-record/src/audio.rs:96, crates/unisic-record/src/lib.rs:706 | done | `plans_the_tracks` (crates/unisic-record/src/audio.rs:288), `reads_the_graph_like_pwdump` (crates/unisic-record/src/audio.rs:279) |
| Separate tracks behind a full mix (separateAudioTracks) | src/record/GifRecorder.cpp:1233-1285 | crates/page-record/src/lib.rs:145, crates/unisic-record/src/audio.rs:16-25 | done | `plans_the_tracks` (crates/unisic-record/src/audio.rs:288) |
| Track names in the saved file | src/record/GifRecorder.cpp:2149-2177 | crates/unisic-record/src/audio.rs:239 | done | `final_tracks_keep_their_names` (crates/unisic-record/src/audio.rs:317) |
| No sound in a GIF | src/record/GifRecorder.cpp:1039, src/record/GifRecorder.cpp:1075 | crates/unisic-record/src/lib.rs:665 | done | none |
| Windows audio (WASAPI loopback, process loopback) | src/record/AudioCapture_win.cpp:1-7 | missing | missing | none |

### Pointer, clicks, keys and watermark

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Include the pointer (includeCursor) | src/record/GifRecorder.cpp:509-560 | crates/page-record/src/lib.rs:133, crates/unisic-record/src/lib.rs:160 | done | manual: needs the compositor |
| Portal without pointer metadata falls back to the drawn pointer | src/record/GifRecorder.cpp:509-516 | crates/unisic-record/src/portal.rs:54-64 | done | manual: needs the portal |
| Pointer halo (cursorHighlight, cursorHighlightHalo) | src/record/GifRecorder.cpp:373-430, src/record/CursorOverlayPainter.cpp | crates/page-record/src/lib.rs:134-135, crates/unisic-record/src/overlay.rs:154-246 | done | `halo_ripple_and_pointer_land_in_either_byte_order` (crates/unisic-record/src/overlay.rs:536) |
| Halo colour (cursorHighlightColor) | src/record/CursorOverlayPainter.cpp | crates/page-record/src/lib.rs:136, crates/unisic-record/src/lib.rs:728 | done | `halo_ripple_and_pointer_land_in_either_byte_order` (crates/unisic-record/src/overlay.rs:536) |
| Click ripples (cursorClickRipple) | src/record/GifRecorder.cpp:434-463, src/record/ClickCapture.cpp | crates/page-record/src/lib.rs:137, crates/unisic-record/src/input.rs:74-114, crates/unisic-record/src/lib.rs:782-785 | done | `buttons_and_keys_are_read_repeats_and_the_rest_are_not` (crates/unisic-record/src/input.rs:156) |
| Pointer drawn from its own bitmap at the hotspot | src/record/CursorOverlayPainter.cpp | crates/unisic-record/src/overlay.rs:261-298 | done | `a_bitmap_replaces_the_vector_pointer_at_its_hotspot` (crates/unisic-record/src/overlay.rs:565) |
| Pointer smoothing | src/record/CursorSmoother.cpp | crates/unisic-record/src/overlay.rs:104-152 | done | `smoother_seeds_holds_and_follows` (crates/unisic-record/src/overlay.rs:520) |
| Keystroke badge (recordKeystrokes) | src/record/GifRecorder.cpp:465-497, src/record/KeystrokeOverlayPainter.cpp | crates/page-record/src/lib.rs:138, crates/unisic-record/src/overlay.rs:362-450 | done | `chords_repeat_fade_and_fall_back_to_held_modifiers` (crates/unisic-record/src/overlay.rs:580), `the_badge_is_a_pill_at_the_bottom_centre` (crates/unisic-record/src/overlay.rs:603) |
| Keystroke badge in the theme's colours | src/AppContext.cpp:178-179, src/record/GifRecorder.cpp:475-483 | crates/page-record/src/lib.rs:283-286, crates/page-record/src/lib.rs:307-308, crates/unisic-kit/src/theme.rs:264-265, crates/unisic-settings/src/themes.rs:74 | done (the theme in use, a theme file's keystrokeBg and keystrokeText included, for recordings and the replay ring) | `the_keystroke_badge_takes_the_theme_colours` (crates/page-record/src/lib.rs:737) |
| No /dev/input access: no ripples and no badge, no error | src/record/GifRecorder.cpp:470-473, src/record/InputPermission.cpp | crates/unisic-record/src/input.rs:66-72 | done | manual: needs the input group |
| Clicks and keys on Windows (hooks) | src/record/ClickCapture_win.cpp, src/record/KeyCapture_win.cpp | crates/unisic-record/src/lib.rs:372 (shortcut, none) | missing | none |
| Watermark on recordings and clips (replayWatermark*) | src/record/GifRecorder.cpp:1929-1983 | crates/page-record/src/stamp.rs:44-95, crates/page-record/src/lib.rs:149-152, crates/unisic-record/src/lib.rs:801-805 | done | `the_mark_is_cropped_to_its_corner_and_follows_its_version` (crates/page-record/src/stamp.rs:100), `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| %game% in the watermark once the game is found | src/record/GifRecorder.cpp:1953-1957, src/record/GifRecorder.cpp:1984-2002 | crates/page-record/src/stamp.rs:59, crates/page-record/src/game.rs:129-132 | done | none |
| Region frame painted into a ring on KWin's native stream | src/AppContext.cpp:3789-3797, src/record/GifRecorder.cpp:353-372 | crates/page-record/src/session.rs:352-358, crates/page-record/src/session.rs:461, crates/page-record/src/replay.rs:316-334, crates/unisic-record/src/lib.rs:334-336, crates/unisic-record/src/lib.rs:846-855, crates/unisic-record/src/overlay.rs:249-285, crates/unisic-record/src/kwin_cast.rs:53-56, crates/unisic-record/src/source.rs:59-64 | done (a ring of the whole screen the region is on, from KWin's screencast only; kept across a ring restart) | `the_own_frame_is_painted_outside_the_region_in_logical_pixels` (crates/unisic-record/src/overlay.rs:669), `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:1095-1109), `a_region_frame_goes_into_a_ring_of_its_screen_only` (crates/page-record/src/replay.rs:424) |

### Frame, badge, indicator and status dot

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Frame drawn outside the region (contrast, accent, contrast) | qml/RecordBorder.qml:115-150 | crates/page-record/src/border.rs:101-114 | done | manual: needs the compositor |
| Badge "REC m:ss" with a pulsing dot, "PAUSED" when paused | qml/RecordBorder.qml:205-251 | crates/page-record/src/border.rs:116-146, crates/page-record/src/border.rs:70 | done | `clock` (crates/page-record/src/border.rs:206) |
| Badge pause and stop buttons | qml/RecordBorder.qml:252-270 | crates/page-record/src/border.rs:147-151 | done | manual: needs real pointer |
| Click-through except the badge | qml/RecordBorder.qml:221-226 | crates/page-record/src/border.rs:57-59, crates/page-record/src/border.rs:157 | done | manual: needs real pointer |
| Badge above the region, else below | qml/RecordBorder.qml:206-219 | crates/page-record/src/border.rs:166 | done | manual: needs the compositor |
| Frame on GNOME through the XWayland helper | src/AppContext.cpp:3618-3690, src/record/RecordBorderHelper.cpp:537 | missing | missing | none |
| Frame, pill and dot on Windows (topmost, click-through with cursor poll) | src/record/RecordBorderController_win.cpp:1-7, src/notify/ClipOsd.h:9-15 | crates/page-record/src/border.rs:40-41, crates/page-record/src/osd.rs:89-90 | partial (a plain pop-up window, never reached: Windows has no recording source) | none |
| Clip indicator pill, tones rec, busy, ok, error | qml/ClipOsd.qml:28-52, qml/components/ClipOsdPill.qml:12-35 | crates/page-record/src/osd.rs:112-170, crates/page-settings/src/previews.rs:41 | done | manual: needs the compositor |
| Indicator looks pill, compact, dot, tinted (clipIndicatorStyle) | qml/components/ClipOsdPill.qml:14-35 | crates/page-record/src/osd.rs:116, crates/page-settings/src/previews.rs:41-120 | done | none |
| Indicator on or off (clipIndicator) | src/AppContext.cpp:2051-2059 | crates/page-record/src/osd.rs:113-115 | done | none |
| Indicator and dot on X11 and GNOME (`--osd-helper`) | src/notify/ClipOsd.cpp:124, src/notify/ClipOsd.cpp:200 | missing (crates/page-record/src/osd.rs:6-7) | missing | none |
| Status dot in a corner while the ring runs (clipStatusDot, clipStatusCorner) | qml/ClipStatusDot.qml:1-24, qml/components/ClipStatusDotMark.qml:6-16, src/AppContext.cpp:2040-2049 | crates/page-record/src/replay.rs:64-68, crates/page-record/src/osd.rs:172-200 | done | manual: needs the compositor |
| Settings preview of the pill and the dot | qml/components/ClipOsdPreview.qml, qml/pages/SettingsPage.qml:2978 | crates/page-settings/src/previews.rs:36, crates/page-settings/src/lib.rs:1151 | done | none |

### Around a recording: sounds, isolation and after the file

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Start cue before the first frame (recordStartSound) | src/AppContext.cpp:2376-2377, src/AppContext.cpp:2486-2509, src/AppContext.cpp:5137 | crates/page-record/src/session.rs:242-244, crates/page-record/src/session.rs:296-302, crates/unisic-shell/src/sound.rs:95-106 | done | manual: needs real audio and a recording |
| Sound when the file is done (recordingSound) | src/AppContext.cpp:3950, src/AppContext.cpp:5132 | crates/page-record/src/session.rs:81-83, crates/unisic-shell/src/sound.rs:85-87 | done | manual: needs real audio |
| Hide the main window while recording (hideWindowOnCapture) | src/AppContext.cpp:302-312, src/AppContext.cpp:1384-1390 | crates/page-record/src/session.rs:164-170, crates/page-record/src/session.rs:208-222 | partial (hidden only while the region is picked; gpui cannot unmap a window on Wayland, and one that draws nothing, as for a screenshot, would still catch clicks for the whole recording) | none |
| Do not disturb while recording (doNotDisturbWhileCapturing) | src/AppContext.cpp:1364-1365, src/AppContext.cpp:2381-2390, src/AppContext.cpp:332, src/AppContext.cpp:411 | crates/page-record/src/lib.rs:68-76 (held from the start, share dialog and countdown included, until the file starts encoding or the recording fails; never for the replay ring), crates/unisic-shell/src/notify.rs:207-236 | done | manual: needs a recording and Plasma's notification server |
| "Encoding…" while the file is written | src/AppContext.cpp:335 | crates/page-record/src/session.rs:369-372, crates/page-record/src/lib.rs:368 | done | manual: stop a GIF recording, "Encoding…" shows until "Saved" |
| Failure message | src/AppContext.cpp:414-424 | crates/page-record/src/lib.rs:212-213, crates/page-record/src/replay.rs:210-211, crates/page-record/src/replay.rs:266 | done | manual: a refused share dialog says nothing, a source that fails shows "Recording failed: …" |
| History entry for the new file | src/AppContext.cpp:3952 | crates/page-record/src/session.rs:67-90 | done | none |
| "Saved <path>" toast | src/AppContext.cpp:3953 | crates/page-record/src/session.rs:121 | done | manual: a hotkey recording with the window closed shows "Saved <path>" |
| Copy the file to the clipboard (copyToClipboard) | src/AppContext.cpp:3954-3955 | crates/page-record/src/session.rs:123-133 | done | manual: paste in a file manager after a recording |
| External action after a recording | src/AppContext.cpp:3956 | crates/page-record/src/session.rs:136, crates/page-capture/src/action.rs:25 | done | manual: needs a recording |
| Capture notification card | src/AppContext.cpp:3968-3969 | crates/page-record/src/session.rs:152-157, crates/page-capture/src/after.rs:353-361 (as a capture's: the master switch, Hide during fullscreen sampled when the file is done, the desktop's notification when the card is off), crates/page-capture/src/card.rs:347-359 | done | `a_recording_offers_its_file_and_trim_and_never_the_editor` (crates/page-capture/src/card.rs:680) |
| Upload after capture for recordings (uploadAfterCapture) | src/AppContext.cpp:3971-3993 | crates/page-record/src/session.rs:99-101, crates/page-record/src/session.rs:145-147 | done | `what_follows_a_recording_matches_finish_recording_entry` (crates/page-record/src/session.rs:435) |
| Red dot on the tray icon while recording or buffering | src/AppContext.cpp:7562-7587 | crates/unisic-shell/src/tray.rs:52, crates/unisic-shell/src/tray.rs:635, crates/page-record/src/lib.rs:44 | done (gone, with do not disturb, when the file starts encoding; Stop stays) | `the_recording_dot_sits_in_the_bottom_right_corner` (crates/unisic-shell/src/tray.rs:543), `the_red_dot_goes_when_the_file_starts_encoding_and_stop_stays` (crates/unisic-shell/src/tray.rs:755) |

### Instant replay

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Start the ring | src/AppContext.cpp:1988-2001 | crates/page-record/src/replay.rs:105-107, crates/page-record/src/replay.rs:130-270 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Stop the ring | src/AppContext.cpp:2003-2024 | crates/page-record/src/replay.rs:272-280 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Save a clip of the last seconds | src/AppContext.cpp:2026-2038, src/record/GifRecorder.cpp:1830 | crates/page-record/src/replay.rs:282-325, crates/unisic-record/src/lib.rs:334 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| "Start instant replay first" when nothing runs | src/AppContext.cpp:2028-2030 | crates/page-record/src/replay.rs:284 | done | none |
| Clip length (instantReplaySeconds) | src/AppContext.cpp:2026-2038 | crates/page-record/src/replay.rs:71-73, crates/page-record/src/lib.rs:147 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Ring of 2 s segments | src/record/GifRecorder.cpp:1355-1370 | crates/unisic-record/src/replay.rs:14, crates/unisic-record/src/replay.rs:85-95 | done | `ring_sizes_and_names` (crates/unisic-record/src/replay.rs:284) |
| Oldest segment found after the ring wraps | src/record/GifRecorder.cpp:1880-1915 | crates/unisic-record/src/replay.rs:97 | done | `the_list_orders_the_ring_and_times_are_the_fallback` (crates/unisic-record/src/replay.rs:294) |
| Ring on a hardware encoder (NVENC, VAAPI, AMF, QSV, then x264) | src/record/GifRecorder.cpp:60-135, src/record/GifRecorder.cpp:1161-1205 | crates/unisic-record/src/replay.rs:21-44 | done | manual: needs a GPU encoder |
| Ring of the screen | src/AppContext.cpp:2294-2296 | crates/page-record/src/replay.rs:180-184, crates/page-record/src/session.rs:246-266 (the screen under the pointer first) | done | `the_screen_under_the_pointer_comes_first` (crates/page-record/src/session.rs:496), manual: needs the compositor |
| Ring of the game's window, else the window in front (clipSource "window") | src/AppContext.cpp:2283-2365 | crates/page-record/src/replay.rs:135-187 | partial (KWin only; the Windows path that records the window's area is missing) | manual: needs the compositor |
| Automatic start waits up to 30 s for the game's window | src/AppContext.cpp:2348-2359 | crates/page-record/src/replay.rs:170-186 | done | none |
| "No window to record" when Unisic is in front | src/AppContext.cpp:2300-2307 | crates/page-record/src/replay.rs:139-141 | done | none |
| Start with Unisic (instantReplayAuto "launch") | src/AppContext.cpp:2259-2281 | crates/page-record/src/game.rs:51-54, crates/page-record/src/game.rs:59-87 | done | none |
| Run while a game runs (instantReplayAuto "game") | src/AppContext.cpp:2084-2098, src/AppContext.cpp:2259-2281 | crates/page-record/src/game.rs:59-87 | done | none |
| A ring the user stopped stays stopped until the mode or game changes | src/AppContext.cpp:2078-2083 | crates/page-record/src/game.rs:56-58, crates/page-record/src/game.rs:79-86 | done | none |
| Clip sound switches (clipSystemAudio, clipMicrophone) | src/record/GifRecorder.cpp:1046-1054 | crates/page-record/src/replay.rs:148-155 | done | manual: needs real audio |
| Clip volumes (clipSystemVolume, clipMicrophoneVolume) | src/record/GifRecorder.cpp:1051, src/record/GifRecorder.cpp:1054, src/record/GifRecorder.cpp:1063-1064 | crates/page-record/src/replay.rs:153-162, crates/unisic-record/src/audio.rs:180-245 (GifRecorder's volume filters) | done | `volumes_become_gains_on_their_source` (crates/unisic-record/src/audio.rs:343); manual: needs real audio |
| Application audio and separate tracks in the ring | src/record/GifRecorder.cpp:1075-1076, src/record/GifRecorder.cpp:1239 | crates/page-record/src/replay.rs:153-162 (the recording's audio, clips' switches over it), crates/unisic-record/src/replay.rs:224-226 (every track into the clip) | done | `plans_the_tracks` (crates/unisic-record/src/audio.rs:313); manual: needs real audio |
| Keys on clips (clipKeystrokes) | src/record/GifRecorder.cpp:467 | crates/page-settings/src/lib.rs:2882, crates/page-record/src/replay.rs:153-162 | done | none |
| Keep the whole session (clipKeepSession) | src/record/GifRecorder.cpp:308, src/record/GifRecorder.cpp:960-993, src/record/GifRecorder.cpp:2041 | crates/page-record/src/replay.rs:157-159, crates/page-record/src/replay.rs:250-260, crates/unisic-record/src/replay.rs:192 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Sessions folder, clips folder, video folder fallback (clipSessionDirectory, clipSaveDirectory) | src/record/GifRecorder.cpp:2003-2021 | crates/page-record/src/replay.rs:158, crates/page-record/src/replay.rs:161 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| A failed session is kept aside | src/record/GifRecorder.cpp:149 | crates/unisic-record/src/replay.rs:162-173 | done | `the_list_orders_the_ring_and_times_are_the_fallback` (crates/unisic-record/src/replay.rs:294) |
| Rings left by a crash are cleaned up | src/record/GifRecorder.cpp:968-990 | crates/unisic-record/src/lib.rs:514-530 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Clip and session names `Unisic_Replay_<stamp>_<game>` | src/record/GifRecorder.cpp:2023-2040 | crates/unisic-record/src/replay.rs:175 | done | `ring_sizes_and_names` (crates/unisic-record/src/replay.rs:284) |
| Saved clip in the history (origin "replay") | src/AppContext.cpp:3952 | crates/page-record/src/replay.rs:312, crates/page-record/src/session.rs:93-96 | done | none |
| Open the saved clip in the trim window (clipOpenReplay) | src/AppContext.cpp:3959-3960 | crates/page-record/src/session.rs:136-141 | done | none |
| Upload the saved clip (clipUpload) | src/AppContext.cpp:3973-3993 | crates/page-record/src/session.rs:99-101, crates/page-record/src/session.rs:145-147 | done | `what_follows_a_recording_matches_finish_recording_entry` (crates/page-record/src/session.rs:435) |
| Indicator texts: on, off, saving, saved, not saved, session saved | src/AppContext.cpp:319-322, src/AppContext.cpp:340, src/AppContext.cpp:397, src/AppContext.cpp:2035, src/AppContext.cpp:3958, src/AppContext.cpp:3962 | crates/page-record/src/replay.rs:221-229, crates/page-record/src/replay.rs:238, crates/page-record/src/replay.rs:259, crates/page-record/src/replay.rs:295, crates/page-record/src/replay.rs:315, crates/page-record/src/replay.rs:321 | done | none |
| Hotkeys: save clip (or start), replay on/off | src/AppContext.cpp:637-643 | crates/unisic-shell/src/binder.rs:734, crates/unisic-shell/src/binder.rs:745, src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641), manual: a bound key saves a clip |
| Tray entries: start instant replay, save instant replay | src/AppContext.cpp:7209-7210 | crates/unisic-shell/src/tray.rs:23-24, src/main.rs:732, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641), manual: needs a tray host |

### Game detection and game pictures

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Steam games (`reaper SteamLaunch AppId=`) | src/record/GameDetectorSteam.cpp:96-117 | crates/unisic-record/src/game.rs:58, crates/unisic-record/src/game.rs:277-292, crates/unisic-record/src/game.rs:324-338 | done | `launches_are_told_from_their_cmdline` (crates/unisic-record/src/game.rs:416) |
| Proton outside Steam (Heroic, Lutris, Bottles) | src/record/GameDetectorSteam.cpp:118-121, src/record/GameMatch.h:61 | crates/unisic-record/src/game.rs:72, crates/unisic-record/src/game.rs:339-343 | done | `launches_are_told_from_their_cmdline` (crates/unisic-record/src/game.rs:416) |
| Cloud clients (GeForce NOW, Steam Link, Moonlight, Boosteroid, Xbox Cloud) | src/record/GameMatch.h:76 | crates/unisic-record/src/game.rs:83-96 | done | `cloud_services_are_named_by_client_or_page` (crates/unisic-record/src/game.rs:426) |
| A browser on a cloud gaming page | src/record/GameMatch.h:95-133 | crates/unisic-record/src/game.rs:98-133 | done | `cloud_services_are_named_by_client_or_page` (crates/unisic-record/src/game.rs:426) |
| The game GeForce NOW streams, from its log | src/record/GameDetectorSteam.cpp:52-95, src/record/GameMatch.h:213 | crates/unisic-record/src/game.rs:183, crates/unisic-record/src/game.rs:296-322 | done | `steam_files_and_the_geforce_log_are_read` (crates/unisic-record/src/game.rs:443) |
| GameMode games | src/record/GameDetector.cpp:14-40, src/record/GameDetector.cpp:68-128 | crates/unisic-record/src/game.rs:364-400 | done | none |
| Steam games on Windows (registry RunningAppID) | src/record/GameDetectorSteam_win.cpp:112-125 | crates/unisic-record/src/game.rs:259-265 (returns None) | missing | none |
| A look every 5 s | src/record/GameDetector.cpp:41-44 | crates/page-record/src/game.rs:63-71 | done | none |
| The game's process tree for the window lookup | src/record/GameDetectorSteam.cpp:148 | crates/unisic-record/src/game.rs:216-257 | done | `our_own_process_tree_starts_with_us` (crates/unisic-record/src/game.rs:456) |
| The game names the ring's files | src/AppContext.cpp:2107-2140 | crates/page-record/src/game.rs:129-132, crates/page-record/src/replay.rs:122-127 | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Recently played (recentGames, at most 12, one per name) | src/AppContext.cpp:2109-2140 | crates/page-record/src/game.rs:107-127, crates/page-record/src/game.rs:133-136 | done | `a_game_goes_on_top_once_and_keeps_its_picture` (crates/page-record/src/game.rs:144) |
| The better picture wins (cover ranking) | src/AppContext.cpp:2142-2165 | crates/unisic-record/src/art.rs:44-59, crates/page-record/src/game.rs:283-297 | done | `names_and_ranks` (crates/unisic-record/src/art.rs:444), `a_picture_replaces_a_worse_one_only` (crates/page-record/src/game.rs:320) |
| Steam's library art on disk | src/record/GameMatch.h:176-212 | crates/unisic-record/src/game.rs:164-181 | done | `steam_files_and_the_geforce_log_are_read` (crates/unisic-record/src/game.rs:443) |
| Heroic's art | src/record/GameMatch.h:243-272, src/record/GameMatch.h:292 | crates/unisic-record/src/art.rs:211-235, crates/unisic-record/src/art.rs:283-301 | done | `launchers_and_desktop_entries_name_the_game` (crates/unisic-record/src/art.rs:510) |
| Lutris's art | src/record/GameMatch.h:273-291 | crates/unisic-record/src/art.rs:237-262, crates/unisic-record/src/art.rs:302-322 | done | `launchers_and_desktop_entries_name_the_game` (crates/unisic-record/src/art.rs:510) |
| The desktop entry's icon | src/record/GameMatch.h:339, src/AppContext.cpp:2169-2195 | crates/unisic-record/src/art.rs:342-467, crates/page-record/src/game.rs:269-280 | done (a theme name is looked up in the desktop's icon theme, Plasma's kdeglobals or GNOME's icon-theme, the themes it inherits, hicolor, then pixmaps, at the size nearest 256 px) | `launchers_and_desktop_entries_name_the_game` (crates/unisic-record/src/art.rs:585), `an_icon_name_is_found_in_the_desktop_theme_and_what_it_inherits` (crates/unisic-record/src/art.rs:607) |
| SteamGridDB with the user's key (steamGridDbKey) | src/record/GameArt.cpp:145-182, src/AppContext.cpp:2208-2250 | crates/unisic-record/src/art.rs:152-178, crates/page-record/src/game.rs:195-260, crates/unisic-upload/src/curl.rs:627 (one GET through curl) | done | `steamgriddb_asks_with_the_key_once_per_game` (crates/unisic-record/src/art.rs:456), `a_get_says_the_status_and_sends_the_headers` (crates/unisic-upload/src/tests.rs) |
| Wikipedia pictures (gameArtWikipedia) | src/record/GameArt.cpp:183-230, src/AppContext.cpp:2196-2205 | crates/unisic-record/src/art.rs:180-208, crates/page-record/src/game.rs:262-268 | done | `wikipedia_takes_the_article_or_a_search_hit_of_the_same_name` (crates/unisic-record/src/art.rs:487) |

### Notes

- **Recording hotkeys and tray entries (done):** `page_record::run` (`crates/page-record/src/lib.rs:130`) takes every recording action from `src/main.rs:587`; a hotkey toggles, a tray row only starts, as `dispatchHotkey` and `m_trayTrigger` do.
- **`--gif` without `--output` (partial, S):** `page_record::cli::parse` takes every `--gif`; a plain `--gif` should fall through to the shell's `Command::Run(Action::RecordGif)` (`crates/unisic-shell/src/instance.rs:39`), which needs the hotkey wiring above.
- **Monitor under the pointer (partial, S):** screen recordings and the screen ring take `monitors.first()`; the original takes the screen under the cursor.
- **KWin click-to-pick window (partial, S):** `org.kde.KWin.queryWindowInfo` as in `src/record/GifRecorder.cpp:659-687`.
- **Windows recording (missing, L):** DXGI duplication source, WASAPI audio, low-level click and key hooks, the Steam registry probe, the window-area recording, and topmost click-through frame and pill. Needs a decision on when Windows recording is in scope.
- **GNOME and X11 helpers for the frame, pill and dot (missing, M):** the original runs an override-redirect XWayland helper process; gpui would need an X11 override-redirect window or a helper binary.
- **After a recording (done):** `session::finished` (`crates/page-record/src/session.rs:95`) runs finishRecordingEntry for a recording, a clip, a session and a trimmed copy, the external action and the card choice included.
- **Sounds (done):** the start cue plays before the first frame, which waits for it (the replay ring too, with no countdown), and the finish sound plays when a file reaches History.
- **Isolation (partial, M):** hiding the main window for the whole recording needs a gpui hide on Wayland; do not disturb (`crates/page-record/src/lib.rs:68-76`) and the tray red dot are done, both ending when the file starts encoding, as endCaptureIsolation.
- **Ring gap (missing, S):** the region frame painted into the clip on KWin.
- **Window resized mid recording (partial, S):** hold the last frame (or scale to the first size) instead of ending.
- **Keystroke badge colours (partial, S):** once the theme loader reads keystrokeBg and keystrokeText, pass them into `Options::keystroke_colors`.
- **Game pictures (done but the icon theme):** `crates/unisic-record/src/art.rs` holds GameArt and the launcher lookups; `game::fill_covers` walks the chain 3 s after start, when a game is seen, and 1.5 s after the key or the switch changed. Settings > Clips carries the original's privacy wording. A theme icon is looked up in hicolor and pixmaps only.
- **Window-sized countdown disc (partial, S):** needs the window stream's size before the countdown.
- Undetermined: whether the gpui pop-up on Windows is really click-through and topmost (no Windows recording exists to reach it); whether `crates/page-settings/src/dev.rs:90-94` smoke entries exercise the recording actions or only hit the "not ported yet" log; whether a portal really answers a kept restore token without its dialog (no portal desktop was at hand). No test runs a real portal, KWin or PipeWire stream, so every source row rests on reading the code.

## Trim window

The trim window (`qml/TrimWindow.qml`, its `TrimController`, `AppContext` open and export actions and the kit `VideoPreview`) against `crates/page-record/src/trim.rs`, `crates/page-record/src/trim/edit.rs`, `crates/unisic-record/src/trim.rs`, `crates/unisic-record/src/preview.rs` and their callers. Original paths are relative to `unisic/` (kit files as `unisic-kit/qml/...`), port paths to the worktree.

### Opening the window

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| History "Trim recording" button | qml/pages/HistoryPage.qml:966 | crates/page-history/src/lib.rs:678-682, crates/page-capture/src/after.rs:67 | done | none |
| Recent strip opens a recording in the trim window | qml/components/RecentStrip.qml:158, src/AppContext.cpp:4446-4466 | crates/page-record/src/lib.rs:33, crates/page-edit/src/lib.rs:258 | done | none |
| Open dialog (Clips "Open", Edit page "Open video") | qml/pages/ClipsPage.qml:154, qml/pages/EditPage.qml:137, src/AppContext.cpp:4411-4443 | crates/page-clips/src/lib.rs:212, crates/page-edit/src/open.rs:186-196 | partial (both go through the router as the original's openPath; no title, filter or start folder: gpui's PathPromptOptions takes none, a gpui change) | none |
| Drop a recording on the app | qml/Main.qml:1017, src/AppContext.cpp:4592-4597 | crates/page-edit/src/open.rs:119-144 | done | none |
| Router: a recording by extension (GIF with frames) goes to the trim window | src/AppContext.cpp:4446-4466 | crates/page-edit/src/open.rs:22, crates/page-edit/src/open.rs:95-99, crates/page-record/src/lib.rs:31 | done | `the_router_goes_by_the_name_and_says_why_not` (crates/page-edit/src/open.rs:330) |
| Saved replay clip opens the trim window (clipOpenReplay) | src/AppContext.cpp:3959-3960 | crates/page-record/src/session.rs:136-141 | done | none |
| Capture card "Trim" action | src/notify/CaptureNotification.cpp:265-273 | crates/page-capture/src/card.rs:275-280, crates/page-capture/src/card.rs:354 | done | `a_recording_offers_its_file_and_trim_and_never_the_editor` (crates/page-capture/src/card.rs:680) |
| Open errors: file not found, no ffprobe, unreadable duration | src/AppContext.cpp:4603-4667 | crates/unisic-record/src/trim.rs:42-48, crates/page-record/src/trim.rs:71-104 | done | none |
| Developer "Trim recording" test (sample file, then the window) | qml/pages/SettingsPage.qml:5278, src/diag/SmokeTests.cpp:1408-1425 | crates/page-record/src/lib.rs:56-57 (UNISIC_GPUI_TRIM), crates/page-record/src/trim.rs:255-266 (UNISIC_GPUI_TRIM_DO) | partial (env variables on a file you bring, no Developer pane button) | none |
| Developer "Video preview" capability row | qml/pages/SettingsPage.qml:5097-5098 | crates/page-settings/src/lib.rs:3439, crates/page-settings/src/dev.rs:37-39 | partial (always reports no preview, though the trim window draws one) | none |

### Window and header

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Window 1100x720, minimum 960x600, title "Trim recording" | qml/TrimWindow.qml:9-12 | crates/page-record/src/trim.rs:77-83 | done | none |
| Frameless header: own minimize, maximize, close, drag to move, double-click maximize, resize edges, outline | qml/TrimWindow.qml:16-17, qml/TrimWindow.qml:711-728, qml/TrimWindow.qml:840-858, qml/TrimWindow.qml:1742-1743 | crates/page-record/src/trim.rs:80-82 | partial (always the system title bar, `shortcut:` comment; useSystemDecoration is not read) | none |
| Header: logo, "Trim recording", file name | qml/TrimWindow.qml:741-768 | crates/page-record/src/trim.rs:855-858 | done | none |
| Full path as a hover tip on the file name | qml/TrimWindow.qml:774 | crates/page-record/src/trim.rs:874-883, crates/unisic-kit/src/kit.rs:372 | done | manual: hover the file name; the full path shows below it |
| Undo and Redo buttons, enabled only when they apply | qml/TrimWindow.qml:788-802 | crates/page-record/src/trim.rs:843, crates/page-record/src/trim.rs:866-867 | done | none |
| Shortcuts button and the shortcut list | qml/TrimWindow.qml:806-810, qml/TrimWindow.qml:575-648 | crates/page-record/src/trim.rs:868, crates/page-record/src/trim.rs:37-64, crates/page-record/src/trim.rs:1341-1359 | done | none |
| Camera button and F: the frame on screen into the editor | qml/TrimWindow.qml:814-819, qml/TrimWindow.qml:221-223, qml/TrimWindow.qml:457-460, src/record/TrimController.cpp:50 | crates/page-record/src/trim.rs:869, crates/page-record/src/trim.rs:526-544, crates/unisic-record/src/trim.rs:196-207 | done | `a_recording_is_probed_cut_cropped_and_joined` (crates/unisic-record/src/trim.rs:589) |
| "Save trimmed copy" button, disabled while saving, under 0.1 s, or joining before the tracks are read | qml/TrimWindow.qml:825-832 | crates/page-record/src/trim.rs:839-842, crates/page-record/src/trim.rs:447-449, crates/page-record/src/trim.rs:870 | done | none |
| Tooltips on the icon buttons ("Undo (Ctrl+Z)", "Split at the playhead (S)", ...) | qml/TrimWindow.qml:792, qml/TrimWindow.qml:1020-1117 | crates/page-record/src/trim.rs:840-850, crates/unisic-kit/src/kit.rs:317-337 (the tip is also the button's spoken name) | done | manual: hover each trim tool; its tip shows as in the original, "Remove this part (Del)" turning into "Restore this part (Del)" on a dropped part |
| Errors as toasts ("Trim failed: ...", "Could not read this frame", "Can't join the parts ...") | src/AppContext.cpp:4926-4932, qml/TrimWindow.qml:294-297, qml/TrimWindow.qml:457-461 | crates/page-record/src/trim.rs:455, crates/page-record/src/trim.rs:482, crates/page-record/src/trim.rs:507, crates/page-record/src/trim.rs:537 | done | manual: a failed export, a frame that cannot be read and a join without the track list each show an important toast |

### Preview and playback

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Video picture fitted into the stage | qml/TrimWindow.qml:884-898, unisic-kit/qml/components/VideoPreview.qml:97 | crates/unisic-record/src/preview.rs:44, crates/page-record/src/trim.rs:552-556, crates/page-record/src/trim.rs:714-720, crates/page-record/src/trim.rs:928 | done | `frames_fit_the_box_and_stay_even` (crates/unisic-record/src/preview.rs:265) |
| Sound while previewing: stems voiced at the track gains, the mix muted | qml/TrimWindow.qml:890-891, unisic-kit/qml/components/VideoPreview.qml:31-32, unisic-kit/qml/components/VideoPreview.qml:97 | crates/unisic-record/src/preview.rs:37-95, crates/unisic-record/src/preview.rs:153-213, crates/page-record/src/trim.rs:246, crates/page-record/src/trim.rs:594-599 (ffmpeg mixes the voiced tracks into pw-play, or paplay; a gain change ramps over one chunk, a boost previews at full volume as AudioOutput caps at 1) | done | `the_stems_are_voiced_once_the_mix_is_known_or_a_track_edited`, `pairs_mix_to_stereo_and_a_gain_change_ramps`, `the_tracks_decode_side_by_side_at_the_speed` (crates/unisic-record/src/preview.rs:273-304); manual: play a recording with a microphone track, mute and lower tracks while it plays |
| Play / pause (button, Space, K), play lands inside the selection | qml/TrimWindow.qml:390-407, qml/TrimWindow.qml:1018-1020, qml/TrimWindow.qml:677-678 | crates/page-record/src/trim.rs:351-360, crates/page-record/src/trim.rs:963, crates/page-record/src/trim.rs:646 | done | `seek_gives_one_frame_and_play_runs_to_the_end` (crates/unisic-record/src/preview.rs:334) |
| Loop the selection (button, R), on by default, also at the file's end | qml/TrimWindow.qml:50, qml/TrimWindow.qml:1027-1031, qml/TrimWindow.qml:687, qml/TrimWindow.qml:494-507 | crates/page-record/src/trim.rs:199, crates/page-record/src/trim.rs:964, crates/page-record/src/trim.rs:655, crates/page-record/src/trim.rs:566-572 | done | none |
| Playback skips dropped parts, stops at the out-point on the last kept frame | qml/TrimWindow.qml:509-541 | crates/page-record/src/trim.rs:598-619 | done | none |
| Speed 0.25x to 2x (combo, < and >) | qml/TrimWindow.qml:214-216, qml/TrimWindow.qml:1043-1049, qml/TrimWindow.qml:692-693 | crates/page-record/src/trim.rs:33-34, crates/page-record/src/trim.rs:369-374, crates/page-record/src/trim.rs:948, crates/page-record/src/trim.rs:659-660 | done | `seek_gives_one_frame_and_play_runs_to_the_end` (crates/unisic-record/src/preview.rs:334) |
| Time readout "m:ss.cc / m:ss.cc" | qml/TrimWindow.qml:70-76, qml/TrimWindow.qml:1037 | crates/page-record/src/trim.rs:811-817, crates/page-record/src/trim.rs:966 | done | none |
| "First frame" / "Last frame" badge while a handle or the selection is dragged | qml/TrimWindow.qml:964-974 | crates/page-record/src/trim.rs:914-939 | done | none |
| Crop overlay: shaded bars, drag the frame along its free axis | qml/TrimWindow.qml:900-953 | crates/page-record/src/trim.rs:879-912, crates/page-record/src/trim.rs:768-779 | done | none |
| Pause when the window loses focus, release the decoder after 4 s, resume on return | qml/TrimWindow.qml:543-561, unisic-kit/qml/components/VideoPreview.qml:79-90 | crates/page-record/src/trim.rs:256-266 (paused, the port holds no decoder: the ffmpeg child ends with the frame on screen, so there is nothing to release or reload) | done | `leaving_the_window_pauses_the_preview` (crates/page-record/src/trim.rs:1411) |
| No-preview fallback ("No video preview available.", Start/End sliders) | qml/TrimWindow.qml:27, qml/TrimWindow.qml:981-985, qml/TrimWindow.qml:1622-1645 | the preview is an ffmpeg child (crates/unisic-record/src/preview.rs:81) | not applicable (shown only without Qt Multimedia; the port's preview needs only the ffmpeg trimming needs anyway) | none |

### Keys

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| J / L 10 s, Left / Right 5 s | qml/TrimWindow.qml:681-684 | crates/page-record/src/trim.rs:649-652 | done | none |
| , and . step one frame (pausing first) | qml/TrimWindow.qml:362-368, qml/TrimWindow.qml:694-695 | crates/page-record/src/trim.rs:362-367, crates/page-record/src/trim.rs:661-662 | done | none |
| Home / End: selection start, last kept frame | qml/TrimWindow.qml:66-68, qml/TrimWindow.qml:685-686 | crates/page-record/src/trim.rs:289-291, crates/page-record/src/trim.rs:653-654 | done | none |
| I / O and the mark buttons set start and end | qml/TrimWindow.qml:77-83, qml/TrimWindow.qml:679-680, qml/TrimWindow.qml:1105-1117 | crates/page-record/src/trim.rs:314-321, crates/page-record/src/trim.rs:647-648, crates/page-record/src/trim.rs:979-980 | done | none |
| S and the cut button split at the playhead | qml/TrimWindow.qml:118-130, qml/TrimWindow.qml:688, qml/TrimWindow.qml:1080-1084 | crates/page-record/src/trim/edit.rs:67, crates/page-record/src/trim.rs:656, crates/page-record/src/trim.rs:977 | done | `splits_make_parts_and_a_part_can_be_dropped_but_not_the_last` (crates/page-record/src/trim/edit.rs:122) |
| Del / Backspace and the trash button remove or restore the part (never the last) | qml/TrimWindow.qml:131-139, qml/TrimWindow.qml:689-690, qml/TrimWindow.qml:1088-1096 | crates/page-record/src/trim/edit.rs:79, crates/page-record/src/trim.rs:657, crates/page-record/src/trim.rs:978 | done | `splits_make_parts_and_a_part_can_be_dropped_but_not_the_last` (crates/page-record/src/trim/edit.rs:122) |
| + / = / - / 0 and the zoom buttons | qml/TrimWindow.qml:696-699, qml/TrimWindow.qml:1061-1073 | crates/page-record/src/trim.rs:663-665, crates/page-record/src/trim.rs:975-976 | done | none |
| Ctrl+W close, Ctrl+S save | qml/TrimWindow.qml:658-663 | crates/page-record/src/trim.rs:631-632 | done | none |
| Ctrl+Z undo, Ctrl+Shift+Z and Ctrl+Y redo | qml/TrimWindow.qml:664-670 | crates/page-record/src/trim.rs:633-635 | done | none |
| ? or Ctrl+/ shows and hides the shortcut list | qml/TrimWindow.qml:671-673 | crates/page-record/src/trim.rs:641-657, crates/page-record/src/trim.rs:1365 | done | `question_mark_and_ctrl_slash_toggle_the_shortcut_list` (crates/page-record/src/trim.rs:1428) |

### Timeline

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Filmstrip of 48 tiles, undistorted cells, nearest tile in time, "Loading thumbnails…" / "No thumbnails for this file" | qml/TrimWindow.qml:442-446, qml/TrimWindow.qml:1150-1197, src/record/TrimController.cpp:102-130 | crates/page-record/src/trim.rs:218-228, crates/page-record/src/trim.rs:990-1010, crates/unisic-record/src/trim.rs:185-194 | done | `a_recording_is_probed_cut_cropped_and_joined` (crates/unisic-record/src/trim.rs:589) |
| Outside the selection dimmed, the selection outlined | qml/TrimWindow.qml:1199-1211 | crates/page-record/src/trim.rs:1048-1051 | done | none |
| Dropped parts dimmed and struck, cut marks | qml/TrimWindow.qml:1212-1250 | crates/page-record/src/trim.rs:1011-1020 | done | none |
| Keyframe ticks while the lossless cut snaps | qml/TrimWindow.qml:1255-1288 | crates/page-record/src/trim.rs:303-308, crates/page-record/src/trim.rs:1021-1036 | done | none |
| Click or drag on the strip scrubs, one seek per 45 ms | qml/TrimWindow.qml:376-389, qml/TrimWindow.qml:1317-1345 | crates/page-record/src/trim.rs:341-344, crates/page-record/src/trim.rs:576-580, crates/page-record/src/trim.rs:1055-1069 | done | none |
| Drag inside the selection moves it with its cuts (5 px threshold, snaps when lossless) | qml/TrimWindow.qml:1325-1365 | crates/page-record/src/trim.rs:1061-1064, crates/page-record/src/trim.rs:753-767 | done | `moving_the_selection_takes_its_cuts_along` (crates/page-record/src/trim/edit.rs:154) |
| Playhead line with knob, draggable | qml/TrimWindow.qml:1389-1417 | crates/page-record/src/trim.rs:1071-1091 | done | none |
| In and out handles: pause, preview the cut frame, highlighted while held | qml/TrimWindow.qml:1419-1470 | crates/page-record/src/trim.rs:1093-1134, crates/page-record/src/trim.rs:739-752, crates/page-record/src/trim.rs:782-786 | done | `a_dropped_part_stays_dropped_while_the_in_point_moves_past_a_split` (crates/page-record/src/trim/edit.rs:143) |
| Wheel zooms around the pointer, Shift or a sideways wheel pans | qml/TrimWindow.qml:1301-1309 | crates/page-record/src/trim.rs:794-805, crates/page-record/src/trim.rs:1054 | done | none |
| The view follows the playhead | qml/TrimWindow.qml:354-357 | crates/page-record/src/trim.rs:588-591 | done | none |
| Screen-reader sliders for the playhead and handles, with arrow actions | qml/TrimWindow.qml:1379-1386, qml/TrimWindow.qml:1451-1461 | crates/page-record/src/trim.rs:1066-1087, crates/page-record/src/trim.rs:1143-1153 | done | `a_screen_reader_hears_the_playhead_the_handles_and_the_inspector` (crates/page-record/src/trim.rs:1472); manual: the increase and decrease actions need a screen reader |

### Inspector

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Head: "Selection", kept length of total | qml/TrimWindow.qml:1528-1551 | crates/page-record/src/trim.rs:1236-1250 | done | none |
| Clip name field (becomes the file name) | qml/TrimWindow.qml:1560-1566 | crates/page-record/src/trim.rs:1148-1150, crates/page-record/src/trim.rs:1264 | done | `a_recording_is_probed_cut_cropped_and_joined` (crates/unisic-record/src/trim.rs:589) |
| Aspect: As recorded, 16:9, 9:16, 1:1, starting from clipAspect | qml/TrimWindow.qml:266, qml/TrimWindow.qml:271-282, qml/TrimWindow.qml:1575-1585 | crates/page-record/src/trim.rs:176-177, crates/page-record/src/trim.rs:1151-1156, crates/page-record/src/trim/edit.rs:5, crates/unisic-record/src/trim.rs:209-226 | done | `crop_and_tail_match_the_original` (crates/unisic-record/src/trim.rs:526) |
| Position slider of the crop, disabled without a crop | qml/TrimWindow.qml:1589-1597 | crates/page-record/src/trim.rs:1171-1172, crates/page-record/src/trim.rs:1269 | done | none |
| Size: As recorded, 1080p, 720p, 480p, starting from clipShortSide | qml/TrimWindow.qml:268, qml/TrimWindow.qml:1601-1608 | crates/page-record/src/trim.rs:176-178, crates/page-record/src/trim.rs:1157-1160, crates/page-record/src/trim/edit.rs:7, crates/unisic-record/src/trim.rs:231-247 | done | `crop_and_tail_match_the_original` (crates/unisic-record/src/trim.rs:526) |
| Range: Start and End times | qml/TrimWindow.qml:1614-1645 | crates/page-record/src/trim.rs:1273-1276 | done | none |
| Fast lossless cut: off by default, keyframes read on first use, in-point snaps, sub-label per state, off for GIF and re-encoded cuts | qml/TrimWindow.qml:53-54, qml/TrimWindow.qml:449-455, qml/TrimWindow.qml:1649-1670, src/record/TrimController.cpp:160, src/record/TrimController.cpp:313 | crates/page-record/src/trim.rs:376-393, crates/page-record/src/trim.rs:1174-1199, crates/page-record/src/trim.rs:1277, crates/unisic-record/src/trim.rs:75-100 | done | `keyframes_are_relative_to_the_start_and_snap_backwards` (crates/unisic-record/src/trim.rs:511) |
| Audio tracks: named, the mix hidden with a note | qml/TrimWindow.qml:416-423, qml/TrimWindow.qml:1678-1689, src/record/TrimController.cpp:233-292 | crates/page-record/src/trim.rs:1201-1206, crates/unisic-record/src/trim.rs:102-123 | done | `tracks_are_named_and_only_a_first_mix_counts` (crates/unisic-record/src/trim.rs:519) |
| Keep switch per track, volume 0 to 200% in 5% steps, "off" when dropped | qml/TrimWindow.qml:424-441, qml/TrimWindow.qml:1700-1729 | crates/page-record/src/trim.rs:1207-1232 | done | `audio_edits_map_only_kept_tracks` (crates/unisic-record/src/trim.rs:554) |
| Screen-reader names on inspector controls ("Clip name", "Frame position", "Keep track N", "Volume of N") | qml/TrimWindow.qml:1565, qml/TrimWindow.qml:1595, qml/TrimWindow.qml:1704, qml/TrimWindow.qml:1720 | crates/page-record/src/trim.rs:1201-1202, crates/page-record/src/trim.rs:1216-1229, crates/page-record/src/trim.rs:1268-1276 | done | `a_screen_reader_hears_the_playhead_the_handles_and_the_inspector` (crates/page-record/src/trim.rs:1472; the track names need a file with sound, manual) |

### Undo, close and save

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Undo history: an edit counts once it rests 400 ms (a drag is one step), 200 steps | qml/TrimWindow.qml:141-212, qml/TrimWindow.qml:243-254 | crates/page-record/src/trim.rs:395-425, crates/page-record/src/trim.rs:582-587 | done | none |
| What loading fills in (the tracks) is the origin, not an edit | qml/TrimWindow.qml:155-180, qml/TrimWindow.qml:466-475 | crates/page-record/src/trim.rs:232-252 | done | none |
| Closing with edits asks "Discard your changes?" (Cancel, Discard) | qml/TrimWindow.qml:225-241 | crates/page-record/src/trim.rs:90, crates/page-record/src/trim.rs:432-445, crates/page-record/src/trim.rs:1314-1340 | done | none |
| Save exports the kept parts with gains, mix, titles, crop, size and name | qml/TrimWindow.qml:291-322 | crates/page-record/src/trim.rs:451-524 | done | `a_recording_is_probed_cut_cropped_and_joined` (crates/unisic-record/src/trim.rs:589) |
| Joining parts refused when ffprobe could not read the tracks | qml/TrimWindow.qml:293-298 | crates/page-record/src/trim.rs:456-460 | done | none |
| The window closes after a save of the same edits; edits made while saving keep it open | qml/TrimWindow.qml:323-343 | crates/page-record/src/trim.rs:509-519, crates/page-record/src/trim.rs:544-546 | done | none |
| Save progress and "Trimming recording…" | src/AppContext.cpp:2063, src/AppContext.cpp:4709-4766, src/AppContext.cpp:4897, qml/Main.qml:537-540 | crates/page-record/src/trim.rs:497, crates/page-record/src/trim.rs:510-516, crates/page-record/src/trim.rs:838-839, crates/unisic-record/src/trim.rs:157-177; the main window's pill: crates/page-record/src/saves.rs:34-37, src/main.rs:423, src/main.rs:430 | done ("Saving N%" on the trim window's button, the start toast, and "Saving… N%" on the main window's activity pill from 0% at the start, as runTrimStep's setSaveProgress(from)) | `the_bar_shows_the_save_furthest_from_done` (crates/page-record/src/saves.rs:48), `a_save_takes_the_activity_pill_before_an_upload` (src/main.rs:1143) |
| Closing the window while it saves | src/AppContext.cpp:4709-4766 (the export runs on) | crates/page-record/src/trim.rs:490-519 | done | manual: close the trim window during a save; the trimmed copy is still written and gets the Saved toast |
| The saved copy gets a history entry with a poster | src/AppContext.cpp:4934, src/AppContext.cpp:3877-3950 | crates/page-record/src/trim.rs:508-510, crates/page-record/src/session.rs:72-90 | done | none |
| A cut of a replay or session is filed as a clip | src/AppContext.cpp:4923-4925 | crates/page-record/src/trim.rs:496, crates/page-record/src/session.rs:105-110 | done | `what_follows_a_recording_matches_finish_recording_entry` (crates/page-record/src/session.rs:435) |
| After a save: "Saved" toast, sound, copy to clipboard, external action, capture card, upload after capture | src/AppContext.cpp:3950-3976 | crates/page-record/src/trim.rs:521, crates/page-record/src/session.rs:95-158 (`session::finished`, as after a recording) | done | `what_follows_a_recording_matches_finish_recording_entry` (crates/page-record/src/session.rs:495) |

### Export

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Output next to the source: name cleaned, 120 chars, "<stem>-trimmed", "-1", "-2" past existing files and running exports | src/AppContext.cpp:4872-4884 | crates/unisic-record/src/trim.rs:388-411, crates/page-record/src/trim.rs:67, crates/page-record/src/trim.rs:477-490 | done | `a_gif_is_cut_in_the_graph_and_a_bad_export_leaves_nothing` (crates/unisic-record/src/trim.rs:628) |
| Invalid range and missing ffmpeg refused | src/AppContext.cpp:4864-4870 | crates/unisic-record/src/trim.rs:388-393 | done | `a_gif_is_cut_in_the_graph_and_a_bad_export_leaves_nothing` (crates/unisic-record/src/trim.rs:628) |
| Lossless stream copy of one plain span, every track mapped, edited sound re-encoded | src/AppContext.cpp:4941-4966 | crates/unisic-record/src/trim.rs:437-447 | done | `a_recording_is_probed_cut_cropped_and_joined` (crates/unisic-record/src/trim.rs:589) |
| Re-encode: VP9 for WebM, VAAPI or NVENC when chosen and present, else libx264 or libopenh264, quality from videoQualityPercent | src/AppContext.cpp:4972-5011 | crates/unisic-record/src/trim.rs:448-461, crates/page-record/src/trim.rs:475-477 | done | `encoder_choice_and_fallback` (crates/unisic-record/src/ffmpeg.rs:327) |
| Crop, scale to the short side, even size | src/record/ClipGraph.h:99 | crates/unisic-record/src/trim.rs:209-247 | done | `crop_and_tail_match_the_original` (crates/unisic-record/src/trim.rs:526) |
| Several parts joined in one graph, the mix rebuilt from the edited stems, titles kept | src/AppContext.cpp:5020-5048, src/record/ClipGraph.h:25 | crates/unisic-record/src/trim.rs:263-305, crates/unisic-record/src/trim.rs:462-479 | done | `graph_joins_parts_and_rebuilds_the_mix` (crates/unisic-record/src/trim.rs:538) |
| Track gains and mutes on one part (edit or remix of the mix) | src/AppContext.cpp:4906-4920 | crates/unisic-record/src/trim.rs:313-349 | done | `audio_edits_map_only_kept_tracks` (crates/unisic-record/src/trim.rs:554) |
| GIF: cut in the graph, two palette passes at gifQuality | src/AppContext.cpp:4769-4836, src/AppContext.cpp:4899-4902 | crates/unisic-record/src/trim.rs:419-430, crates/page-record/src/trim.rs:476 | done | `a_gif_is_cut_in_the_graph_and_a_bad_export_leaves_nothing` (crates/unisic-record/src/trim.rs:628) |
| A failed export leaves no file and says "Trim failed: ..." | src/AppContext.cpp:4926-4932 | crates/unisic-record/src/trim.rs:482-495, crates/page-record/src/trim.rs:507 | done | `a_gif_is_cut_in_the_graph_and_a_bad_export_leaves_nothing` (crates/unisic-record/src/trim.rs:628) |

### Notes

- **Preview sound (done):** ffmpeg decodes the voiced tracks from the playhead at the speed, the player mixes them at the live gains into pw-play (paplay as the fallback), dropping what is already due so it starts in step with the frames.
- **After-save actions (done):** the trimmed copy goes through `session::finished` (origin "clip" for a replay or session source), so the sound, the external action and the card follow as after a recording.
- **Focus loss (done):** pause on deactivation; a paused preview holds no decoder.
- **Save progress on the main window (partial, S):** depends on the main window activity pill.
- **Capture card Trim (done):** `offered` and `act` in `crates/page-capture/src/card.rs`.
- **Frameless chrome (partial, M):** shared with the main window's frameless header and useSystemDecoration.
- **Tooltips and path tip (done):** the kit's `icon_button_tip` and `hover_tip_over`. **Screen-reader names (done):** the playhead, the handles and the inspector controls as the original names them.
- **Small ones (partial, S):** the open dialog's title, filter and start folder (gpui); Developer pane trim button and the stale "Video preview" row.
- **Undetermined:** whether the original's player-length clamp (`qml/TrimWindow.qml:41-47`) matters next to the port's end-of-file loop check (`crates/page-record/src/trim.rs:566-572`); the drop path for recordings was read, not run.

## History page, store and floating preview

The History page, its store (`HistoryStore`), filter model (`HistoryFilterModel`), capture statistics (`CaptureStats`), the AppContext actions the page and the preview call, external-change sync, and the floating preview (`qml/PreviewWindow.qml`, `src/PreviewController.cpp`). Original paths are relative to `unisic/`, kit files to `unisic-kit/`, port paths to the worktree. Upload details are in the uploads part; here `uploadFromHistory` is one row.

### Store

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| history.json and thumbs/ saved atomically | src/history/HistoryStore.cpp:213-242 | crates/unisic-history/src/lib.rs:364-378, crates/unisic-history/src/lib.rs:274-285 (one read-modify-write per change, no 500 ms debounce) | done | `json_round_trip_keeps_the_original_keys` (crates/unisic-history/src/lib.rs:535) |
| Newest entry first | src/history/HistoryStore.cpp:327-340 | crates/unisic-history/src/lib.rs:253-271 | done | `add_puts_the_newest_first_with_a_thumbnail` (crates/unisic-history/src/lib.rs:690) |
| 500-entry cap, starred entries never evicted | src/history/HistoryStore.cpp:342-353 | crates/unisic-history/src/lib.rs:25-35, crates/unisic-history/src/lib.rs:267-273, crates/page-capture/src/after.rs:136, crates/page-history/src/lib.rs:488, crates/page-record/src/session.rs:85 | done | `the_cap_spares_starred_entries` (crates/unisic-history/src/lib.rs:677) |
| Thumbnail 480x300, fast pass to 960x600 first | src/history/HistoryStore.cpp:25-31, src/history/HistoryStore.cpp:335 | crates/unisic-history/src/lib.rs:444-457, crates/unisic-history/src/lib.rs:253-260 | done | `thumb_size_follows_qt_keep_aspect_ratio` (crates/unisic-history/src/lib.rs:521) |
| GIFs and recordings listed with kind, origin and poster | src/history/HistoryStore.cpp:327-340 | crates/unisic-history/src/lib.rs:246-251, crates/page-record/src/session.rs:78 | done | `a_recording_is_listed_with_its_kind_and_poster` (crates/unisic-history/src/lib.rs:655) |
| Category: replay and clip, session, legacy `Unisic_Replay_` name | src/history/HistoryStore.cpp:249-262 | crates/unisic-history/src/lib.rs:79-90 | done | `replay_is_its_own_category` (crates/unisic-history/src/filter.rs:121) |
| File size and pixel size on the tile | src/history/HistoryStore.cpp:279-303 | crates/unisic-history/src/lib.rs:106-115, crates/unisic-history/src/label.rs:68-79, crates/page-history/src/lib.rs:67 | done (read from the file at each load of the list, as HistoryModel does; a picture whose header cannot be read keeps the size it was saved with) | `size_and_pixels_come_from_the_file_as_it_is_now` (crates/unisic-history/src/lib.rs:829), `sizes_as_qt_words_them` (crates/unisic-history/src/label.rs:128) |
| Thumbnail renewed after editing the file in place | src/history/HistoryStore.cpp:440-456, src/editor/EditorSession.cpp:126 | crates/unisic-history/src/lib.rs:397, crates/unisic-history/src/lib.rs:613, crates/page-edit/src/editor/window.rs:737-742 | done | `a_capture_saved_over_gets_a_new_thumbnail_and_an_unknown_file_an_entry` (crates/unisic-history/src/lib.rs:852) |
| Upload link stored on the entry | src/history/HistoryStore.cpp:362-392 | crates/unisic-history/src/lib.rs:337-344, crates/page-capture/src/upload.rs:76 | done | `add_puts_the_newest_first_with_a_thumbnail` (crates/unisic-history/src/lib.rs:690) |
| Star saved to the file | src/history/HistoryStore.cpp:602-617 | crates/unisic-history/src/lib.rs:299-301, crates/page-history/src/lib.rs:373-384 | done | `remove_star_and_rename_go_through_the_file` (crates/unisic-history/src/lib.rs:618) |
| Delete moves the file to the trash, starred entries skipped | src/history/HistoryStore.cpp:461-482, src/history/HistoryStore.cpp:567-600 | crates/unisic-history/src/lib.rs:287-297, crates/unisic-history/src/lib.rs:381-391, crates/page-capture/src/lib.rs:146-157 | done | `remove_star_and_rename_go_through_the_file` (crates/unisic-history/src/lib.rs:618) |
| Toast when a file cannot go to the trash | src/history/HistoryStore.cpp:468-470, src/AppContext.cpp:428-430 | crates/unisic-history/src/lib.rs:586-590, crates/page-history/src/lib.rs:38-49 | done | none (a trash that refuses a file is not made in a test; the toast route is the one of the two rows below) |
| Trash sound on an explicit delete or Clear all | src/AppContext.cpp:441, src/AppContext.cpp:5142-5147 | crates/page-capture/src/lib.rs:150-153, crates/unisic-shell/src/sound.rs:90-92 | done | manual: needs real audio |
| Damaged history.json kept aside, new history started, toast | src/history/HistoryStore.cpp:174-187, src/AppContext.cpp:431-432 | crates/unisic-history/src/lib.rs:553-562, crates/page-history/src/lib.rs:38-49 | done | `unreadable_json_is_set_aside` (crates/unisic-history/src/lib.rs:795) |
| Toast when the history cannot be saved | src/history/HistoryStore.cpp:241 | crates/unisic-history/src/lib.rs:565-577, crates/page-history/src/lib.rs:38-49 | done | `a_list_that_cannot_be_saved_is_said_and_still_loads` (crates/unisic-history/src/lib.rs:810) |
| Startup prune of deleted files, unmounted folder kept | src/history/HistoryStore.cpp:97-127, src/history/HistoryStore.cpp:66 | crates/unisic-history/src/lib.rs:199-207, crates/unisic-history/src/lib.rs:413-433 | done | `reconcile_drops_missing_files_and_stray_thumbs` (crates/unisic-history/src/lib.rs:585) |
| Orphan thumbnails swept, dangling thumb paths cleared | src/history/HistoryStore.cpp:129-151 | crates/unisic-history/src/lib.rs:413-433 | done | `reconcile_drops_missing_files_and_stray_thumbs` (crates/unisic-history/src/lib.rs:585) |
| File named after a game (exact tag, `-n`, `-trimmed`) | src/history/HistoryStore.cpp:527 | crates/unisic-history/src/lib.rs:95-117 | done | `file_is_for_game_matches_the_whole_field` (crates/unisic-history/src/lib.rs:674) |

### External changes

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Capture deleted in a file manager leaves History (folder watch, 250 ms debounce) | src/history/HistoryStore.cpp:38-56, src/history/HistoryStore.cpp:77-95 | crates/unisic-history/src/lib.rs:164-299, crates/page-history/src/lib.rs:50-75 | done (one inotify watch per capture folder beside the one on history.json, renewed when the folders change; Linux only, elsewhere the list is reread at the next write or restart) | `a_watch_wakes_when_the_list_is_written_and_not_before` (crates/unisic-history/src/lib.rs:688), `a_capture_deleted_elsewhere_wakes_the_watch_once_its_folder_settles` (crates/unisic-history/src/lib.rs:704) |
| History written by another process (the CLI) shows without a restart | none (CLI captures skip history, src/AppContext.cpp:4131-4134) | crates/page-history/src/lib.rs:35-71, crates/unisic-history/src/lib.rs:120-161, crates/unisic-history/src/lib.rs:209-227, src/main.rs:711 | not applicable (port-only addition) | `a_watch_wakes_when_the_list_is_written_and_not_before` (crates/unisic-history/src/lib.rs:483) |

### Header and filters

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Count line ("N items", "N of M") | qml/pages/HistoryPage.qml:250-252 | crates/page-history/src/lib.rs:1085-1089 | done | none |
| Search field, name or link, any case, not the folder | qml/pages/HistoryPage.qml:265-281, src/history/HistoryFilterModel.cpp:105 | crates/page-history/src/lib.rs:1094-1101, crates/unisic-history/src/filter.rs:24-34 | done | `filters` (crates/unisic-history/src/filter.rs:71) |
| Escape in the search field clears it | qml/pages/HistoryPage.qml:280 | crates/page-history/src/lib.rs:1096 | done | none |
| Clear search button | qml/pages/HistoryPage.qml:282-290 | crates/page-history/src/lib.rs:1124-1131 | done | none |
| Clear all button, disabled with no history | qml/pages/HistoryPage.qml:292-298 | crates/page-history/src/lib.rs:1133-1141 | done | none |
| Kind segments: All, Images, GIFs, Recordings, Clips, Sessions | qml/pages/HistoryPage.qml:167-174, qml/pages/HistoryPage.qml:319-327 | crates/page-history/src/lib.rs:75-82, crates/page-history/src/lib.rs:1151-1162 | done | `filters` (crates/unisic-history/src/filter.rs:71), `replay_is_its_own_category` (crates/unisic-history/src/filter.rs:121) |
| Starred toggle | qml/pages/HistoryPage.qml:333-338 | crates/page-history/src/lib.rs:1165-1170 | done | `filters` (crates/unisic-history/src/filter.rs:71) |
| Uploaded toggle | qml/pages/HistoryPage.qml:339-344 | crates/page-history/src/lib.rs:1171-1176 | done | `filters` (crates/unisic-history/src/filter.rs:71) |
| Game filter (gameTag) | src/history/HistoryFilterModel.cpp:105, qml/pages/ClipsPage.qml:28 | crates/unisic-history/src/filter.rs:13-14, crates/unisic-history/src/filter.rs:32, crates/page-clips/src/lib.rs:221, crates/page-clips/src/lib.rs:249-253, crates/unisic-record/src/replay.rs:181-191 | done (a game card on the Clips page narrows clips and sessions to the files named after the game running when they were recorded) | `game_tag_narrows_replays` (crates/unisic-history/src/filter.rs:151), `file_is_for_game_matches_the_whole_field` (crates/unisic-history/src/lib.rs:705), `ring_sizes_and_names` (crates/unisic-record/src/replay.rs:289) |
| Filter bar hidden while History is empty | qml/pages/HistoryPage.qml:313 | crates/page-history/src/lib.rs:1330 | done | none |
| Empty history message | qml/pages/HistoryPage.qml:485-499 | crates/page-history/src/lib.rs:1247-1262 | done | none |
| No-match message with Reset filters | qml/pages/HistoryPage.qml:497-517 | crates/page-history/src/lib.rs:1256-1273 | done | none |

### Grid and tiles

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Grid: columns of at least 220 px, 16:10 thumbnails | qml/pages/HistoryPage.qml:548-552 | crates/page-history/src/lib.rs:1222-1229 | done | none |
| Sticky date heading (Today, Yesterday, Earlier this week, month) | qml/pages/HistoryPage.qml:115-132, qml/pages/HistoryPage.qml:452-462 | crates/page-history/src/lib.rs:1232-1234, crates/unisic-history/src/label.rs:38-50 | done | `groups_follow_local_midnights` (crates/unisic-history/src/label.rs:90) |
| Thumbnail with a kind glyph until it loads, loaded near the view | qml/pages/HistoryPage.qml:669-697 | crates/page-history/src/lib.rs:726-739, crates/page-history/src/lib.rs:1236 | done | none |
| Badge: GIF, the recording's format, UPLOADED | qml/pages/HistoryPage.qml:779-803 | crates/page-history/src/lib.rs:605-613, crates/page-history/src/lib.rs:753-771 | done | none |
| Name line: link, file name or "(not saved)", middle-elided | qml/pages/HistoryPage.qml:1050-1064 | crates/page-history/src/lib.rs:614-620, crates/page-history/src/lib.rs:884-894 | done | none |
| Meta line: time, pixel size, file size | qml/pages/HistoryPage.qml:1065-1081, qml/pages/HistoryPage.qml:134-145 | crates/page-history/src/lib.rs:621-624, crates/unisic-history/src/label.rs:53-65 | done | `times_shrink_as_they_get_recent` (crates/unisic-history/src/label.rs:111) |
| Selection ring and tint, keyboard cursor ring | qml/pages/HistoryPage.qml:633-642, qml/pages/HistoryPage.qml:698-708 | crates/page-history/src/lib.rs:740-752, crates/page-history/src/lib.rs:862-878 | done | none |
| Spoken tile identity (name, kind, time, Starred, selected) | qml/pages/HistoryPage.qml:86-104, qml/pages/HistoryPage.qml:621-626 | crates/page-history/src/lib.rs:626-632, crates/page-history/src/lib.rs:864-868 | done | manual: needs a screen reader |
| Middle-click autoscroll and wheel boost on the grid | qml/pages/HistoryPage.qml:558-559 | crates/unisic-kit/src/flick.rs:1-235 (WheelBoost and MiddleScroll), crates/page-history/src/lib.rs:1343-1353 | done (no scroll cursor while the middle button is held, as MiddleScroll sets none) | `a_wheel_notch_glides_the_grid_one_step_and_a_held_middle_button_scrolls_it` (crates/page-history/src/lib.rs:1470), `one_notch_glides_one_step_and_rests_there` (crates/unisic-kit/src/flick.rs:263), `a_fast_spin_builds_the_boost_and_a_pause_drops_it` (crates/unisic-kit/src/flick.rs:277), `the_middle_button_scrolls_by_how_far_the_pointer_is_from_the_press` (crates/unisic-kit/src/flick.rs:341) |

### Clicks and selection

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Click opens: image in the floating preview, recording in the system player | qml/pages/HistoryPage.qml:72-78, qml/pages/HistoryPage.qml:765-767 | crates/page-history/src/lib.rs:1007-1012, crates/page-history/src/lib.rs:266-268 | done | none |
| Ctrl+click toggles | qml/pages/HistoryPage.qml:756-758 | crates/page-history/src/lib.rs:261-265 | done | `clicks_select_with_ctrl_extend_with_shift_and_toggle_once_a_batch_is_staged` (crates/page-history/src/lib.rs:1428) |
| Shift+click selects the range from the anchor | qml/pages/HistoryPage.qml:747-755, src/history/HistoryFilterModel.cpp:93 | crates/page-history/src/lib.rs:250-260, crates/unisic-history/src/filter.rs:48-52 | done | `clicks_select_with_ctrl_extend_with_shift_and_toggle_once_a_batch_is_staged` (crates/page-history/src/lib.rs:1428), `range_selection` (crates/unisic-history/src/filter.rs:150) |
| Plain click toggles while a batch is staged | qml/pages/HistoryPage.qml:759-764 | crates/page-history/src/lib.rs:261-265 | done | `clicks_select_with_ctrl_extend_with_shift_and_toggle_once_a_batch_is_staged` (crates/page-history/src/lib.rs:1428) |
| Select check box on the thumbnail | qml/pages/HistoryPage.qml:808-845 | crates/page-history/src/lib.rs:772-793 | done | `the_check_box_and_the_star_act_without_opening_the_capture` (crates/page-history/src/lib.rs:1448) |
| Star button on the thumbnail | qml/pages/HistoryPage.qml:849-876 | crates/page-history/src/lib.rs:795-816 | done | `the_check_box_and_the_star_act_without_opening_the_capture` (crates/page-history/src/lib.rs:1448) |
| Click past the tiles deselects | qml/pages/HistoryPage.qml:561-566 | crates/page-history/src/lib.rs:1308-1312 | done | none |
| Selection kept by entry id across filter changes | qml/pages/HistoryPage.qml:31-40 | crates/page-history/src/lib.rs:137, crates/unisic-history/src/filter.rs:41-43 | done | `ids_survive_filtering` (crates/unisic-history/src/filter.rs:161) |

### Keys

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Grid is one tab stop, tiles are not | qml/pages/HistoryPage.qml:532-541 | crates/page-history/src/lib.rs:169, crates/page-history/src/lib.rs:1294 | done | manual: needs real keyboard |
| Arrow keys move the cursor and scroll it into view | qml/pages/HistoryPage.qml:556 (GridView keys) | crates/page-history/src/lib.rs:343-350, crates/page-history/src/lib.rs:356-371 | done | `the_grid_keys_move_select_and_ask_before_deleting_a_batch` (crates/page-history/src/lib.rs:1464) |
| Space toggles the focused tile | qml/pages/HistoryPage.qml:576-579 | crates/page-history/src/lib.rs:328-331 | done | `the_grid_keys_move_select_and_ask_before_deleting_a_batch` (crates/page-history/src/lib.rs:1464) |
| Return opens the focused tile | qml/pages/HistoryPage.qml:580-582 | crates/page-history/src/lib.rs:332 | done | none |
| Ctrl+A selects every shown tile | qml/pages/HistoryPage.qml:573-575 | crates/page-history/src/lib.rs:327 | done | `the_grid_keys_move_select_and_ask_before_deleting_a_batch` (crates/page-history/src/lib.rs:1464) |
| Ctrl+C copies the focused tile | qml/pages/HistoryPage.qml:583-585 | crates/page-history/src/lib.rs:333 | done | none |
| Delete: a batch asks first, a single tile goes at once | qml/pages/HistoryPage.qml:586-592 | crates/page-history/src/lib.rs:334-341 | done | `the_grid_keys_move_select_and_ask_before_deleting_a_batch` (crates/page-history/src/lib.rs:1464) |
| Escape clears the selection, then the search | qml/pages/HistoryPage.qml:569-572 | crates/page-history/src/lib.rs:320-326 | done | `the_grid_keys_move_select_and_ask_before_deleting_a_batch` (crates/page-history/src/lib.rs:1464) |

### Tile action strip

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Copy image (image) or Copy file (recording) | qml/pages/HistoryPage.qml:928-935, qml/pages/HistoryPage.qml:79-83, src/AppContext.cpp:5318-5327 | crates/page-history/src/lib.rs:652, crates/page-history/src/lib.rs:1014-1019, crates/page-capture/src/files.rs:16-49 | done | none |
| Copy link | qml/pages/HistoryPage.qml:936-943 | crates/page-history/src/lib.rs:653-663 | done | none |
| Open file | qml/pages/HistoryPage.qml:944-951, src/AppContext.cpp:6360-6363 | crates/page-history/src/lib.rs:664 | done | none |
| Edit (overwrites the file on save), images | qml/pages/HistoryPage.qml:952-959, src/AppContext.cpp:5107-5115 | crates/page-history/src/lib.rs:666-675, crates/page-capture/src/after.rs:65 | done | none |
| Trim recording, GIFs and recordings | qml/pages/HistoryPage.qml:960-967 | crates/page-history/src/lib.rs:677-686, crates/page-capture/src/after.rs:67 | done | none |
| Strip dims and goes inert while a batch is staged | qml/pages/HistoryPage.qml:883-891 | crates/page-history/src/lib.rs:634-650, crates/page-history/src/lib.rs:824 | done | none |
| More button opens the tile's menu | qml/pages/HistoryPage.qml:969-978 | crates/page-history/src/lib.rs:688-704 | done | none |

### More menu

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| File path | qml/pages/HistoryPage.qml:980-981, src/AppContext.cpp:5329-5337, src/AppContext.cpp:6279 | crates/page-history/src/lib.rs:1031, crates/page-history/src/actions.rs:18-21 | done | `copy_as_prefers_the_link_and_escapes_the_rest` (crates/page-history/src/actions.rs:152) |
| Markdown image (link, else a file URI) | qml/pages/HistoryPage.qml:982-983 | crates/page-history/src/lib.rs:1032, crates/page-history/src/actions.rs:22-24 | done | `copy_as_prefers_the_link_and_escapes_the_rest` (crates/page-history/src/actions.rs:152) |
| HTML image (escaped) | qml/pages/HistoryPage.qml:984-985 | crates/page-history/src/lib.rs:1033, crates/page-history/src/actions.rs:25-28 | done | `copy_as_prefers_the_link_and_escapes_the_rest` (crates/page-history/src/actions.rs:152) |
| Upload (uploadFromHistory; details in the uploads part) | qml/pages/HistoryPage.qml:987-989, src/AppContext.cpp:5407 | crates/page-history/src/lib.rs:1036-1038, crates/page-history/src/lib.rs:465, crates/page-capture/src/after.rs:61 | done | none |
| Show QR code | qml/pages/HistoryPage.qml:990-992, src/AppContext.cpp:6258-6277 | crates/page-history/src/lib.rs:1040-1042, crates/page-capture/src/after.rs:63, crates/page-capture/src/preview.rs:141-153 | done | `a_qr_code_opens_in_a_preview_and_its_file_goes_with_it` (crates/page-capture/src/preview.rs:578) |
| Pin as floating preview | qml/pages/HistoryPage.qml:993-995, src/AppContext.cpp:5117-5125 | crates/page-history/src/lib.rs:1044, crates/page-history/src/lib.rs:471 | done | none |
| Copy text (OCR) | qml/pages/HistoryPage.qml:996-998, src/AppContext.cpp:1001 | crates/page-history/src/lib.rs:1045, crates/page-capture/src/after.rs:71, crates/page-edit/src/editor/session.rs:415-426 | done | `copy_text_insert_and_print_say_what_the_original_says` (crates/page-edit/src/editor/session.rs:653) |
| Print… | qml/pages/HistoryPage.qml:999-1001, src/AppContext.cpp:5339 | crates/page-history/src/lib.rs:1046, crates/page-capture/src/after.rs:73, crates/page-edit/src/print.rs:112-119 | done | `the_picture_keeps_its_size_or_shrinks_to_the_margins` (crates/page-edit/src/print.rs:227), `the_page_follows_the_paper_and_its_orientation` (crates/page-edit/src/print.rs:239), `the_cross_reference_points_at_each_object` (crates/page-edit/src/print.rs:256), manual: needs the print portal's dialog and a printer on a desktop |
| Convert to PNG, JPEG, WebP, GIF (own format left out, GIF needs ffmpeg) | qml/pages/HistoryPage.qml:1002-1027, src/AppContext.cpp:5834 | crates/page-history/src/lib.rs:1047-1059, crates/page-history/src/lib.rs:474-499, crates/page-history/src/actions.rs:47-64 | done | `convert_writes_beside_the_original_and_refuses_its_own_format` (crates/page-history/src/actions.rs:168) |
| Delete (moves file to trash), disabled with a reason when starred | qml/pages/HistoryPage.qml:1028-1032 | crates/page-history/src/lib.rs:1061-1062, crates/page-history/src/lib.rs:500 | done | none |
| Menu keys: arrows walk the live rows, Return or Space runs, Escape closes | unisic-kit/qml/components/UMenuButton.qml:140-143 | crates/page-history/src/lib.rs:289-313 | done | `the_more_menu_walks_only_its_live_rows` (crates/page-history/src/lib.rs:1497) |
| Menu closes on an outside click | unisic-kit/qml/components/UMenuButton.qml | crates/page-history/src/lib.rs:575-578 | done | none |

### Selection bar

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| "N selected" bar replaces the filters | qml/pages/HistoryPage.qml:347-370 | crates/page-history/src/lib.rs:1177-1209 | done | none |
| Star | qml/pages/HistoryPage.qml:378-382 | crates/page-history/src/lib.rs:1211, crates/page-history/src/lib.rs:386-388 | done | none |
| Unstar | qml/pages/HistoryPage.qml:383-387 | crates/page-history/src/lib.rs:1212 | done | none |
| Copy paths | qml/pages/HistoryPage.qml:388-404 | crates/page-history/src/lib.rs:1213, crates/page-history/src/lib.rs:390-398 | done | none |
| Upload each selected file | qml/pages/HistoryPage.qml:405-418 | crates/page-history/src/lib.rs:1214, crates/page-history/src/lib.rs:400-407 | done | none |
| Export ZIP (save dialog, unique names, zip missing reported) | qml/pages/HistoryPage.qml:419-422, src/AppContext.cpp:6421-6480 | crates/page-history/src/lib.rs:1215, crates/page-history/src/lib.rs:410-436, crates/page-history/src/actions.rs:90-145 | done | `zip_members_never_share_a_name` (crates/page-history/src/actions.rs:161), `convert_writes_beside_the_original_and_refuses_its_own_format` (crates/page-history/src/actions.rs:168) |
| Delete (asks first) | qml/pages/HistoryPage.qml:423-427 | crates/page-history/src/lib.rs:1216 | done | none |
| Cancel | qml/pages/HistoryPage.qml:433-437 | crates/page-history/src/lib.rs:1218 | done | none |

### Confirmations

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Clear the whole history? (starred kept) | qml/pages/HistoryPage.qml:190-197, src/history/HistoryStore.cpp:636-663 | crates/page-history/src/lib.rs:909-916, crates/page-history/src/lib.rs:439-448 | done | none |
| Delete the selected captures? (starred kept) | qml/pages/HistoryPage.qml:198-207 | crates/page-history/src/lib.rs:917-921, crates/page-history/src/lib.rs:439-448 | done | `the_grid_keys_move_select_and_ask_before_deleting_a_batch` (crates/page-history/src/lib.rs:1464) |
| Cancel focused: Return does not confirm, Escape or a scrim click cancels | unisic-kit/qml/components/UConfirmDialog.qml:40-42 | crates/page-history/src/lib.rs:282-288, crates/page-history/src/lib.rs:940 | done | `the_grid_keys_move_select_and_ask_before_deleting_a_batch` (crates/page-history/src/lib.rs:1464) |
| Window drop and Ctrl+V off while a confirmation is up | qml/pages/HistoryPage.qml:21, qml/Main.qml:107-110, qml/Main.qml:167, qml/Main.qml:903 | src/main.rs:85-95 (`page_modal`), src/main.rs:553, src/main.rs:582, src/main.rs:632, crates/page-history/src/lib.rs:177 | done | manual: History's Clear all confirmation up, Ctrl+V and a dropped file open nothing |

### Drag out

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Drag a tile out to another app as a file | qml/pages/HistoryPage.qml:716-745, src/AppContext.cpp:6365-6372 | crates/page-history/src/lib.rs:715-721, crates/page-history/src/lib.rs:123-131 | partial (the gpui fork starts a system drag on Wayland and macOS only, none on X11 or Windows) | manual: needs a real pointer and the compositor |
| Window drop target stands down during the own drag-out | qml/pages/HistoryPage.qml:23-29, qml/pages/HistoryPage.qml:738-739, qml/Main.qml:119-120, qml/Main.qml:903 | src/main.rs:283-289 (no own-drag guard) | partial (inside the window the drag is internal and ignored; dragged out and back, the drop router takes it) | none |

### Floating preview

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Opens an image from History, toast when unreadable | src/AppContext.cpp:5117-5125 | crates/page-capture/src/preview.rs:131-134, crates/page-capture/src/preview.rs:155-165 | done | none |
| Card sized to the picture or 70% of the screen, minimum 380 (280 bare) by 160 | qml/PreviewWindow.qml:20-45 | crates/page-capture/src/preview.rs:24-28, crates/page-capture/src/preview.rs:84-88, crates/page-capture/src/preview.rs:156, crates/page-capture/src/preview.rs:174-180, crates/page-capture/src/preview.rs:199-205 | done | `the_card_fits_the_picture_or_seven_tenths_of_the_screen` (crates/page-capture/src/preview.rs:624) |
| Opens on the screen under the pointer | src/AppContext.cpp:5641-5642 | crates/page-capture/src/preview.rs:160-165, crates/page-capture/src/preview.rs:236-241, crates/page-capture/src/preview.rs:197-205, crates/unisic-capture/src/lib.rs:97-114 | done (KWin names the active output; another Wayland compositor gives its first output and X11 the primary display, where Qt on Wayland knows the pointer only over its own windows) | manual: checked in a virtual KWin |
| Drag the bar to move, 6 px threshold | qml/PreviewWindow.qml:128-164, src/PreviewController.cpp:85-89 | crates/page-capture/src/preview.rs:282-311, crates/page-capture/src/preview.rs:455-468, crates/page-capture/src/preview.rs:533-556 (the card inside a layer surface, the window elsewhere) | done | manual: needs a real pointer |
| Carry the card onto another monitor | src/PreviewController.cpp:99-155, qml/PreviewWindow.qml:150-158 | crates/page-capture/src/preview.rs:321-347, crates/page-capture/src/preview.rs:349-375 (past the screen's edge the card goes on a new surface on the screen under the pointer; off every screen it stays against the edge; an ordinary window is moved by the compositor) | done | manual: needs a real pointer and two screens |
| Pin on top (on at open), tooltip follows the state | qml/PreviewWindow.qml:166-178, src/PreviewController.cpp:51-83 | crates/page-capture/src/preview.rs:414-427, crates/page-capture/src/preview.rs:266-278, crates/unisic-capture/src/linux/kwin.rs:229-250 | partial (layer shell, or a KWin script for the plain window; an X11 window manager other than KWin, Windows and macOS get nothing: gpui has no keep-above for a window, see the notes) | manual: unpinning checked in a virtual KWin |
| Layer-shell surface: pinned above fullscreen, unpinned still above windows | src/PreviewController.cpp:20-49, src/PreviewController.cpp:63-76 | crates/page-capture/src/preview.rs:166-196, crates/page-capture/src/preview.rs:234-260, crates/page-capture/src/preview.rs:349-375, crates/page-capture/src/preview.rs:380-385 (overlay layer pinned, top layer unpinned, input clipped to the card; the pin opens the card on a new surface, as gpui cannot change a surface's layer) | done | manual: checked in a virtual KWin |
| Edit, then the preview closes | qml/PreviewWindow.qml:189-193 | crates/page-capture/src/preview.rs:396-401 | done | none |
| Copy image | qml/PreviewWindow.qml:194-198 | crates/page-capture/src/preview.rs:402 | done | none |
| Upload | qml/PreviewWindow.qml:199-203 | crates/page-capture/src/preview.rs:403-407 | done | none |
| Copy text (OCR) | qml/PreviewWindow.qml:204-208 | crates/page-capture/src/preview.rs:408-412, crates/page-capture/src/after.rs:71, crates/page-edit/src/editor/session.rs:415-426 | done | `copy_text_insert_and_print_say_what_the_original_says` (crates/page-edit/src/editor/session.rs:653) |
| Show in folder | qml/PreviewWindow.qml:209-213, src/platform/DesktopShell.cpp:29 | crates/page-capture/src/preview.rs:413 | done | none |
| File buttons only for a history file | qml/PreviewWindow.qml:183-187 | crates/page-capture/src/preview.rs:136-139, crates/page-capture/src/preview.rs:472 | done | none |
| Opacity slider 0.2 to 1.0 | qml/PreviewWindow.qml:226-236, unisic-kit/qml/components/USlider.qml:104-118 | crates/page-capture/src/preview.rs:30, crates/page-capture/src/preview.rs:116-128, crates/page-capture/src/preview.rs:428-453, crates/page-capture/src/preview.rs:559-565 (Tab reaches it; arrows, Page Up and Down, Home and End) | done | `a_qr_code_opens_in_a_preview_and_its_file_goes_with_it` (crates/page-capture/src/preview.rs:578) |
| Close | qml/PreviewWindow.qml:216-225 | crates/page-capture/src/preview.rs:475 | done | none |
| Resize grip, aspect ratio kept | qml/PreviewWindow.qml:255-323 | crates/page-capture/src/preview.rs:102-108, crates/page-capture/src/preview.rs:290-293, crates/page-capture/src/preview.rs:476-490 (aspect kept on a layer surface; the plain window gets the system resize, as in the original) | done | `a_layered_card_starts_top_right_and_keeps_the_pictures_shape` (crates/page-capture/src/preview.rs:604) |
| Screen-reader names for the bar, slider and grip | qml/PreviewWindow.qml:134-137, qml/PreviewWindow.qml:228, qml/PreviewWindow.qml:270-273 | crates/page-capture/src/preview.rs:457-459, crates/page-capture/src/preview.rs:435, crates/page-capture/src/preview.rs:484-485 | done | manual: needs a screen reader |
| Owner-only temp PNG copy, removed on close, stale ones swept | src/AppContext.cpp:5543-5600, src/AppContext.cpp:5643-5652 | crates/page-capture/src/preview.rs:527 (shows the saved file itself) | not applicable (the port writes no copy for a history file) | none |

### Capture statistics

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Each screenshot counted per day in a signed unisic.stats, damaged file kept aside | src/history/CaptureStats.cpp:61-107, src/AppContext.cpp:4129-4132 | missing (crates/page-settings/src/lib.rs:2633) | missing | none |
| Settings row "N today, N this month, N this year, N in all" (or unreadable message) | qml/pages/SettingsPage.qml:1586-1606, src/AppContext.cpp:2697 | missing (crates/page-settings/src/lib.rs:2633; help text only at crates/page-settings/src/help.rs:10) | missing | none |
| Show statistics file button | qml/pages/SettingsPage.qml:1608-1613 | missing | missing | none |
| Open unisic.app/stats button | qml/pages/SettingsPage.qml:1614-1619 | missing | missing | none |

### Notes

- Thumbnail, size and pixel size stale after an in-place edit (S): the editor's overwrite save (crates/page-edit/src/editor/window.rs:721) needs a store call that renews the thumbnail and size of the existing entry; touches the editor part.
- Store problems said on stderr only (S): trash failure, damaged history.json, failed save. They need a path from `unisic_history` to a toast. The trash sound plays (`crates/page-capture/src/lib.rs:150-153`).
- External deletion sync (S to M): an inotify watch on the capture folders that runs `reconcile`, as the history.json watch already does; off Linux it is a 1 s poll today.
- Game filter (S): `Filter.game` exists and is tested; the Clips page has to set it (pages part).
- Middle-click autoscroll and wheel boost (S to M): kit components the port lacks; likely the same for every scrolling page.
- Confirmation is page-local (S): register it as a shell dialog, or have the page report it, so the drop router and Ctrl+V stand down.
- Drag-out (M): X11 and Windows have no `start_external_drag` in the gpui fork; the own-drag guard needs a flag while `external_drag` is live (gpui fork change).
- Floating preview keep-above without layer shell (S, gpui fork): a `Window::set_keep_above(bool)` in gpui that sets `_NET_WM_STATE_ABOVE` on X11, `HWND_TOPMOST` on Windows and a floating window level on macOS; xdg-shell has no such state, so GNOME stays as in the original. A `Window::set_layer(Layer)` (zwlr_layer_surface_v1.set_layer) would let the pin change the layer in place instead of opening a new surface.
- Capture statistics (M): `unisic.stats` writer with the same signature as the website's check, plus the Settings group with its two buttons; the signing key lives in the original's CaptureStats.cpp. Overlaps the settings part.
- Undetermined: whether the scrim's `occlude()` already blocks external drops while a History confirmation is up (not run); whether KWin `keepAbove` keeps the preview above a fullscreen window; the Windows `tar -a` ZIP path is marked untested in crates/page-history/src/actions.rs:133-134; AT-SPI press actions on the tile, check box and star (the original wires `Accessible.onPressAction`) were not checked against gpui's accessibility layer.

## Uploads and Servers

The upload engine (`crates/unisic-upload`), the Servers page (`crates/page-servers`) and the upload steps of the capture pipeline (`crates/page-capture`).

### Server store

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| destinations.json load, pretty save | src/upload/UploadManager.cpp:334, src/upload/UploadManager.cpp:367 | crates/unisic-upload/src/lib.rs:380, crates/unisic-upload/src/lib.rs:404 | done | `chain_and_store` (crates/unisic-upload/src/tests.rs:137) |
| File locked to owner (secrets inside) | src/upload/UploadManager.cpp:324 | crates/unisic-upload/src/lib.rs:269, crates/unisic-upload/src/lib.rs:286 | done | `chain_and_store` (crates/unisic-upload/src/tests.rs:137) |
| Damaged file reported, not overwritten | src/upload/UploadManager.cpp:362 | crates/unisic-upload/src/lib.rs:389-399, crates/page-servers/src/lib.rs:83 | done | `chain_and_store` (crates/unisic-upload/src/tests.rs:137) |
| Unknown JSON keys survive an edit | src/upload/UploadManager.h:18-28 (schema comment) | crates/page-servers/src/draft.rs:8-10 | done | `round_trip_keeps_what_the_form_does_not_own` (crates/page-servers/src/draft.rs:180) |
| Built-in catbox.moe | src/upload/UploadManager.cpp:397 | crates/unisic-upload/src/lib.rs:321 | done | `chain_and_store` (crates/unisic-upload/src/tests.rs:137) |
| Built-in Imgur (anonymous), no shipped Client-ID | src/upload/UploadManager.cpp:84, src/upload/UploadManager.cpp:92 | crates/unisic-upload/src/lib.rs:325, crates/unisic-upload/src/lib.rs:30 | done | `old_config_is_cleaned` (crates/unisic-upload/src/tests.rs:207) |
| Built-in uguu.se (48h) | src/upload/UploadManager.cpp:467 | crates/unisic-upload/src/lib.rs:327 | done | none |
| Built-in litterbox (72h) | src/upload/UploadManager.cpp:480 | crates/unisic-upload/src/lib.rs:331 | done | none |
| Built-in tmpfiles.org (1h) with urlReplace | src/upload/UploadManager.cpp:495-506 | crates/unisic-upload/src/lib.rs:340-342 | done | none |
| Built-in buzzheavier.com (curl PUT, %file%) | src/upload/UploadManager.cpp:517-522 | crates/unisic-upload/src/lib.rs:345 | done | none |
| Built-in vgy.me (user key) | src/upload/UploadManager.cpp:527 | crates/unisic-upload/src/lib.rs:348 | done | `imgur_and_vgy_me_own_their_key` (crates/page-servers/src/draft.rs:236) |
| Old 0x0.st builtin removed | src/upload/UploadManager.cpp:417 | crates/unisic-upload/src/lib.rs:420 | done | `old_config_is_cleaned` (crates/unisic-upload/src/tests.rs:207) |
| activeDestination reset from 0x0.st to catbox | src/upload/UploadManager.cpp:426-427 | crates/page-servers/src/lib.rs:79-82 | done | `the_setting_names_the_top_server` (crates/page-servers/src/lib.rs:1213) |
| Save, rename in place (`replacing`) | src/upload/UploadManager.cpp:574 | crates/unisic-upload/src/lib.rs:442 | done | `chain_and_store` (crates/unisic-upload/src/tests.rs:137) |
| Reorder (moveDestination) | src/upload/UploadManager.cpp:591 | crates/unisic-upload/src/lib.rs:455 | done | `chain_and_store` (crates/unisic-upload/src/tests.rs:137) |
| Remove | src/upload/UploadManager.cpp:600 | crates/unisic-upload/src/lib.rs:476 | done | `chain_and_store` (crates/unisic-upload/src/tests.rs:137) |
| GitHub Pages destination | src/upload/UploadManager.cpp:45, src/upload/UploadManager.cpp:118 (`#if 0`, parked) | none | not applicable (parked in the original) | none |

### Sending

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| HTTP multipart upload, form name, extra fields | src/upload/UploadManager.cpp:1264 | crates/unisic-upload/src/curl.rs:256-276 | done | `multipart_upload` (crates/unisic-upload/src/tests.rs:266) |
| HTTP custom JSON body ($base64$, $filename$, $mime$) | src/upload/UploadManager.cpp:757 | crates/unisic-upload/src/curl.rs:240-255 | done | `json_body_upload` (crates/unisic-upload/src/tests.rs:330) |
| Custom headers | src/upload/UploadManager.cpp:1264 | crates/unisic-upload/src/curl.rs:210-213 | done | `multipart_upload` (crates/unisic-upload/src/tests.rs:266) |
| Method other than POST | src/upload/UploadManager.h:22 (schema comment) | crates/unisic-upload/src/curl.rs:235-239 | done | `json_body_upload` (crates/unisic-upload/src/tests.rs:330) |
| %file% in request URL | src/upload/UploadManager.cpp:1448 | crates/unisic-upload/src/lib.rs:177 | done | `urls_and_tokens` (crates/unisic-upload/src/tests.rs:104) |
| curl target URL (name appended) | src/upload/UploadManager.cpp:1462 | crates/unisic-upload/src/lib.rs:183 | done | `urls_and_tokens` (crates/unisic-upload/src/tests.rs:104) |
| curl FTP/FTPS/SFTP upload | src/upload/UploadManager.cpp:1509 | crates/unisic-upload/src/curl.rs:197, crates/unisic-upload/src/curl.rs:232 | done | `curl_destinations` (crates/unisic-upload/src/tests.rs:355) |
| S3 signed PUT (aws-sigv4), https only | src/upload/UploadManager.cpp:1488, qml/pages/DestinationsPage.qml:766 | crates/unisic-upload/src/curl.rs:185, crates/unisic-upload/src/curl.rs:225 | done | `curl_destinations` (crates/unisic-upload/src/tests.rs:355) |
| Credentials and headers kept off argv | src/upload/UploadManager.cpp:1477 | crates/unisic-upload/src/curl.rs:206-222 | done | `secrets_stay_off_argv` (crates/unisic-upload/src/tests.rs:401) |
| `insecure` opt-in for SFTP | src/upload/UploadManager.h:37-38 (schema comment) | crates/unisic-upload/src/curl.rs:203 | done | `curl_destinations` (crates/unisic-upload/src/tests.rs:355) |
| Stall timeout, test vs capture | src/upload/UploadManager.cpp:1279 | crates/unisic-upload/src/curl.rs:192, crates/unisic-upload/src/curl.rs:27-28 | done | none |
| File name sanitized | src/upload/UploadManager.cpp:1255 | crates/unisic-upload/src/curl.rs:260, crates/unisic-upload/src/curl.rs:274 | done | `multipart_upload` (crates/unisic-upload/src/tests.rs:266) |
| Regular files only, no symlink | tests/UploadUrlTest.cpp:23 | crates/unisic-upload/src/curl.rs:418, crates/unisic-upload/src/curl.rs:500 | done | `file_upload_and_test_image` (crates/unisic-upload/src/tests.rs:296) |
| Imgur without Client-ID refused with how-to | src/upload/UploadManager.cpp:928 | crates/unisic-upload/src/curl.rs:393-398 | done | `errors_quote_the_server` (crates/unisic-upload/src/tests.rs:425) |
| vgy.me without user key refused | src/upload/UploadManager.cpp:1048 | crates/unisic-upload/src/curl.rs:399-404 | done | `errors_quote_the_server` (crates/unisic-upload/src/tests.rs:425) |
| Missing curl reported | src/upload/UploadManager.cpp:1509 | crates/unisic-upload/src/curl.rs:89, crates/page-servers/src/lib.rs:84-86 | done | `curl_lookup_and_config` (crates/unisic-upload/src/tests.rs:573) |
| Upload data from memory (uploadData) | src/upload/UploadManager.cpp:877 | crates/unisic-upload/src/curl.rs:426-430 | done | `multipart_upload` (crates/unisic-upload/src/tests.rs:266) |
| Transport: Qt Network for http | src/upload/UploadManager.cpp:1264 | curl for everything (crates/unisic-upload/src/curl.rs:172) | done | `multipart_upload` (crates/unisic-upload/src/tests.rs:266) |

### Answer and links

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| $text$ extractor | src/upload/UploadManager.cpp:1177 | crates/unisic-upload/src/extract.rs:22 | done | `urls_and_tokens` (crates/unisic-upload/src/tests.rs:104) |
| $json:path$ extractor | src/upload/UploadManager.cpp:1177 | crates/unisic-upload/src/extract.rs:22 | done | `urls_and_tokens` (crates/unisic-upload/src/tests.rs:104) |
| $regex:…$ extractor | src/upload/UploadManager.cpp:1177 | crates/unisic-upload/src/extract.rs:42-51 | done | `urls_and_tokens` (crates/unisic-upload/src/tests.rs:104) |
| Template with text around tokens | src/upload/UploadManager.cpp:1212 | crates/unisic-upload/src/extract.rs:56 | done | `urls_and_tokens` (crates/unisic-upload/src/tests.rs:104) |
| urlReplace / urlReplaceWith | src/upload/UploadManager.cpp:505-506 | crates/unisic-upload/src/curl.rs:452 | done | `multipart_upload` (crates/unisic-upload/src/tests.rs:271) |
| Deletion URL extracted | src/upload/UploadManager.cpp:206 (schema), src/upload/UploadManager.cpp:812 | crates/unisic-upload/src/curl.rs:456 | done | `failure_chain_and_links` (crates/unisic-upload/src/tests.rs:461) |
| Public URL base for curl servers | src/upload/UploadManager.h:34-36, src/upload/UploadManager.h:48 (schema comment) | crates/unisic-upload/src/curl.rs:476-477 | done | `curl_destinations` (crates/unisic-upload/src/tests.rs:355) |
| Server error message quoted | src/upload/UploadManager.cpp:1155 | crates/unisic-upload/src/extract.rs:72, crates/unisic-upload/src/curl.rs:446-448 | done | `errors_quote_the_server` (crates/unisic-upload/src/tests.rs:425) |
| "No URL found in response" error | src/upload/UploadManager.cpp:1212 | crates/unisic-upload/src/curl.rs:473 | done | `errors_quote_the_server` (crates/unisic-upload/src/tests.rs:425) |
| Link and delete link stored in History | src/history/HistoryStore.h:55 | crates/unisic-history/src/lib.rs:337, crates/page-capture/src/upload.rs:77 | done | `an_upload_ends_in_the_history_entry_and_a_failure_names_the_picked_server` (crates/page-capture/src/upload.rs:217) |

### Chain, progress, cancel

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Failure chain order, unready servers skipped | src/upload/UploadManager.cpp:907, src/upload/UploadManager.cpp:921-928 | crates/unisic-upload/src/lib.rs:193, crates/unisic-upload/src/lib.rs:496 | done | `chain_and_store` (crates/unisic-upload/src/tests.rs:137) |
| Chain run, fallback named in toast | src/upload/UploadManager.cpp:978 | crates/unisic-upload/src/curl.rs:489-521, crates/unisic-upload/src/lib.rs:583-590 | done | `failure_chain_and_links` (crates/unisic-upload/src/tests.rs:461) |
| Server picked by hand has no chain | src/notify/CaptureNotification.h:84 | crates/page-capture/src/upload.rs:70-72 | done | `an_upload_ends_in_the_history_entry_and_a_failure_names_the_picked_server` (crates/page-capture/src/upload.rs:217) |
| Progress value per job | src/upload/UploadManager.cpp:849, src/upload/UploadManager.cpp:859 | crates/unisic-upload/src/curl.rs:64, crates/unisic-upload/src/curl.rs:355-356 | done | `progress_survives_any_split_of_the_bar` (crates/unisic-upload/src/tests.rs:587) |
| Progress shown on capture card | qml/Main.qml:540 (bar) | crates/page-capture/src/card.rs:355, crates/page-capture/src/card.rs:529 | done | manual: needs the card window |
| Progress bar in main window (busy) | qml/Main.qml:540-541 | src/main.rs:423, src/main.rs:430, src/main.rs:485, crates/unisic-upload/src/curl.rs:61 | done (the header's activity pill: "Uploading… N%" with its bar, behind a save) | `a_save_takes_the_activity_pill_before_an_upload` (src/main.rs:1143) |
| Cancel a job | src/upload/UploadManager.cpp:951 | crates/unisic-upload/src/curl.rs:55, crates/unisic-upload/src/curl.rs:367 | done | `cancel_kills_curl` (crates/unisic-upload/src/tests.rs:534) |
| No curl left behind | src/upload/UploadManager.cpp:839 | crates/unisic-upload/src/curl.rs:323-330 | done | `no_curl_left_after_success_or_failure` (crates/unisic-upload/src/tests.rs:561) |

### After upload

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Copy link to clipboard | qml/pages/SettingsPage.qml:3472 | crates/page-capture/src/upload.rs:113-116, crates/page-servers/src/sources.rs:193-196 | done | `the_toast_says_what_happened_to_the_link` (crates/page-capture/src/upload.rs:159) |
| Open link in browser, web schemes only | qml/pages/SettingsPage.qml:3479 | crates/page-capture/src/upload.rs:120-123, crates/unisic-upload/src/lib.rs:552 | done | `failure_chain_and_links` (crates/unisic-upload/src/tests.rs:461) |
| Shorten link, is.gd | src/upload/UploadManager.cpp:1788 | crates/unisic-upload/src/curl.rs:554-561 | done | `shortener` (crates/unisic-upload/src/tests.rs:507) |
| Shorten link, TinyURL | src/upload/UploadManager.cpp:1762 | crates/unisic-upload/src/curl.rs:556 | done | `shortener` (crates/unisic-upload/src/tests.rs:507) |
| Shortener reply validated, failure keeps full link | src/upload/UploadManager.cpp:1772 | crates/unisic-upload/src/curl.rs:541, crates/unisic-upload/src/lib.rs:600-605 | done | `shortener` (crates/unisic-upload/src/tests.rs:507) |
| Move file to trash after upload | src/AppContext.cpp:4227-4235 | crates/page-capture/src/after.rs:30, crates/page-capture/src/after.rs:173, crates/page-capture/src/upload.rs:89-91, crates/page-capture/src/upload.rs:110-122, crates/unisic-history/src/lib.rs:346-363 (capture auto-upload; a recording's auto-upload is the record part's) | done | `the_trash_waits_for_its_switch_and_never_takes_a_file_a_program_reads` (crates/page-capture/src/upload.rs:167), `an_uploaded_file_moved_out_leaves_its_entry_with_the_link_alone` (crates/unisic-history/src/lib.rs:561) |
| Upload format re-encode | src/AppContext.cpp:5913-5920 | crates/unisic-after/src/save.rs:66-100, crates/page-servers/src/sources.rs:110-124, crates/page-capture/src/upload.rs:57-66, crates/page-edit/src/editor/window.rs:508-511 | done | `a_still_goes_up_in_the_upload_format_and_the_rest_as_it_is` (crates/unisic-after/src/save.rs:221), `an_upload_ends_in_the_history_entry_and_a_failure_names_the_picked_server` (crates/page-capture/src/upload.rs:217) |
| QR code of uploaded link (History, card) | qml/pages/HistoryPage.qml:992, qml/NotificationPopup.qml:216 | crates/page-capture/src/after.rs:63, crates/page-capture/src/preview.rs:141-153, crates/page-capture/src/card.rs:223, crates/page-capture/src/card.rs:267-271 | done | `a_qr_code_opens_in_a_preview_and_its_file_goes_with_it` (crates/page-capture/src/preview.rs:578) |

### Upload sources

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Upload after capture | qml/pages/CapturePage.qml:369 | crates/page-capture/src/after.rs:27-29, crates/page-capture/src/upload.rs:57 | done | `an_upload_ends_in_the_history_entry_and_a_failure_names_the_picked_server` (crates/page-capture/src/upload.rs:217) |
| Capture page names the active server | qml/pages/CapturePage.qml:371 | crates/page-capture/src/lib.rs:255-325 | done | manual: /tmp/pc-shot/servers2.png (the top server of destinations.json named on the step and the combo) |
| Upload from History (one, selection) | qml/pages/HistoryPage.qml:412 | crates/page-history/src/lib.rs:400-406, :465 | done | manual: needs real pointer |
| Card Upload button | src/notify/CaptureNotification.h:84 | crates/page-capture/src/card.rs:264 | done | manual: needs the card window |
| Card right-click server menu | src/notify/CaptureNotification.h:86, qml/NotificationPopup.qml:252 | crates/page-capture/src/card.rs:418-494, crates/page-capture/src/card.rs:604-607, crates/page-capture/src/card.rs:936, crates/page-capture/src/card.rs:988-1042 | partial (on Wayland a popup of the card at the pointer that may hang past its edge, closed by a pick, Escape, a press elsewhere or the card going, and holding the countdown; X11 and Windows have no gpui popup, so there the list is drawn over the card) | `the_servers_menu_is_a_popup_of_the_card_that_holds_the_countdown_until_it_closes` (crates/page-capture/src/card.rs:1056); manual: needs real pointer |
| Editor Upload | qml/EditorWindow.qml:1615 | crates/page-edit/src/editor/session.rs:384-409 | done | `the_upload_goes_in_its_format_and_a_picture_in_no_entry_gets_a_link_tile` (crates/page-edit/src/editor/session.rs:583) |
| Upload a file… (dialog) | src/upload/UploadSources.cpp:49-54 | crates/page-servers/src/sources.rs:206, src/main.rs:584 | partial (no title, filter or start folder) | manual: needs the portal |
| Folder / missing file refused | src/upload/UploadSources.cpp:60-64 | crates/page-servers/src/sources.rs:85-101 | done | `a_folder_or_a_missing_file_is_refused_by_name` (crates/page-servers/src/sources.rs:370) |
| Upload clipboard: copied file | src/upload/UploadSources.cpp:148-154 | crates/page-servers/src/sources.rs:282 | done | manual: needs a real clipboard |
| Upload clipboard: image | src/upload/UploadSources.cpp:157-163 | crates/page-servers/src/sources.rs:126-157, crates/page-servers/src/sources.rs:283-286, crates/unisic-history/src/lib.rs:237 | done | `an_upload_ends_in_the_history_entry_and_a_failure_names_the_picked_server` (crates/page-capture/src/upload.rs:217), `clipboard_kinds` (crates/page-servers/src/sources.rs:400), `an_uploaded_file_moved_out_leaves_its_entry_with_the_link_alone` (crates/unisic-history/src/lib.rs:561) |
| Upload clipboard: text | src/upload/UploadSources.cpp:166-169 | crates/page-servers/src/sources.rs:287-289 | done | `clipboard_kinds` (crates/page-servers/src/sources.rs:400) |
| QR code of copied text | src/upload/UploadSources.cpp:190 | src/main.rs:697, crates/page-servers/src/sources.rs:294, crates/page-capture/src/preview.rs:142 | done | `qr_code_or_the_reason` (crates/page-servers/src/sources.rs:346), `a_qr_code_opens_in_a_preview_and_its_file_goes_with_it` (crates/page-capture/src/preview.rs:578) |
| Tray entries (file, clipboard) | src/AppContext.cpp:7217-7218 | crates/unisic-shell/src/tray.rs:27-28 | done | manual: needs a tray host |
| Hotkeys upload-file, upload-clipboard | src/AppContext.cpp:661-662 | crates/unisic-shell/src/lib.rs:174-175, src/main.rs:584-585 | done | manual: needs the compositor |
| Edit page share tiles | qml/pages/EditPage.qml:167, :176 | crates/page-edit/src/lib.rs:173-182 (each tile dispatches its shell action, as the hotkeys and tray do) | done | manual: needs real pointer |
| Watched folder upload | src/upload/UploadSources.cpp:76-92 | crates/page-servers/src/sources.rs:30-79, crates/unisic-upload/src/watch.rs:58 | done | `hands_over_new_files_once_they_hold_still` (crates/unisic-upload/src/watch.rs:116) |
| Watch cleared cancels its uploads | src/upload/UploadSources.cpp:86 | crates/page-servers/src/sources.rs:67-69 | done | none |
| "Not a folder" warning in Settings | qml/pages/SettingsPage.qml:3723-3726 | crates/page-settings/src/lib.rs:248, :3234 | done | none |
| `--upload <file>` CLI | none found in src/main.cpp | src/main.rs:360 | not applicable (port-only addition) | none |

### Servers page

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Header, subtitle follows copy-link setting | qml/pages/DestinationsPage.qml:218-223 | crates/page-servers/src/lib.rs:865-870 | done | none |
| Add custom server | qml/pages/DestinationsPage.qml:236 | crates/page-servers/src/lib.rs:876-878 | done | manual: needs real pointer |
| Import .sxcu (file dialog) | qml/pages/DestinationsPage.qml:18-27, qml/pages/DestinationsPage.qml:245 | crates/page-servers/src/lib.rs:208-229 | partial (no title or .sxcu filter) | manual: needs the portal |
| .sxcu parse, tokens, Parameters, RegexList refused | src/upload/UploadManager.cpp:625, src/upload/UploadManager.cpp:649, src/upload/UploadManager.cpp:813-818 | crates/unisic-upload/src/sxcu.rs:9-62 | done | `sxcu_import` (crates/unisic-upload/src/tests.rs:226) |
| Imported server becomes active | qml/pages/DestinationsPage.qml:24 | crates/unisic-upload/src/lib.rs:489 | done | `sxcu_import` (crates/unisic-upload/src/tests.rs:226) |
| Failure Chain switch | qml/pages/DestinationsPage.qml:301-318 | crates/page-servers/src/lib.rs:182, crates/page-servers/src/lib.rs:946 | done | manual: needs real pointer |
| Chain help text, tip when compact | qml/pages/DestinationsPage.qml:334-341 | crates/page-servers/src/lib.rs:25, crates/page-servers/src/lib.rs:959-976 | done | none |
| Empty-list message | qml/pages/DestinationsPage.qml:358-361 | crates/page-servers/src/lib.rs:979-982 | done | none |
| Server row: name, URL, type icon | qml/pages/DestinationsPage.qml:515, qml/pages/DestinationsPage.qml:570 | crates/page-servers/src/lib.rs:336, crates/page-servers/src/lib.rs:358, crates/page-servers/src/lib.rs:370 | done | none |
| Default chip on top row | qml/pages/DestinationsPage.qml:525-536 | crates/page-servers/src/lib.rs:360 | done | none |
| "Needs a Client-ID / user key" chip | qml/pages/DestinationsPage.qml:500-504, qml/pages/DestinationsPage.qml:546-559 | crates/page-servers/src/lib.rs:361, crates/unisic-upload/src/lib.rs:127 | done | none |
| Drag to reorder, top is default | qml/pages/DestinationsPage.qml:436-465 | crates/page-servers/src/lib.rs:402-435, crates/page-servers/src/lib.rs:893-911 | done | manual: needs real pointer |
| Reorder with Up/Down on the grip | qml/pages/DestinationsPage.qml:414-415 | crates/page-servers/src/lib.rs:302-305, crates/page-servers/src/lib.rs:438 | done | manual: needs real keyboard |
| Row glide animation | qml/pages/DestinationsPage.qml:462 | crates/page-servers/src/lib.rs:399 | done | none |
| Edit button | qml/pages/DestinationsPage.qml:590-597 | crates/page-servers/src/lib.rs:391-393 | done | manual: needs real pointer |
| Delete button, hidden for builtins | qml/pages/DestinationsPage.qml:599-603 | crates/page-servers/src/lib.rs:383-388, crates/page-servers/src/lib.rs:188-195 | done | manual: needs real pointer |
| Page out of the tab chain under the sheet | qml/pages/DestinationsPage.qml:181 | crates/page-servers/src/lib.rs:642-648, crates/page-servers/src/lib.rs:760 | done | manual: needs real keyboard |

### Edit sheet

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| New / Edit title, Escape and scrim close | qml/pages/DestinationsPage.qml:832, qml/pages/DestinationsPage.qml:855, qml/pages/DestinationsPage.qml:901 | crates/page-servers/src/lib.rs:634, crates/page-servers/src/lib.rs:651-656, crates/page-servers/src/lib.rs:675 | done | manual: needs real keyboard |
| Name | qml/pages/DestinationsPage.qml:1008-1013 | crates/page-servers/src/lib.rs:516 | done | `round_trip_keeps_what_the_form_does_not_own` (crates/page-servers/src/draft.rs:180) |
| Type http / curl | qml/pages/DestinationsPage.qml:1017 | crates/page-servers/src/lib.rs:517-521 | done | `what_stops_save_and_test` (crates/page-servers/src/draft.rs:202) |
| Request URL with %file% pill | qml/pages/DestinationsPage.qml:1106-1113 | crates/page-servers/src/lib.rs:522-553, crates/page-servers/src/lib.rs:1025 | done | `var_runs_pills_only_variables` (crates/page-servers/src/lib.rs:1177) |
| Request body: multipart / JSON | qml/pages/DestinationsPage.qml:1119-1120 | crates/page-servers/src/lib.rs:554-556 | done | `what_stops_save_and_test` (crates/page-servers/src/draft.rs:202) |
| File form field name | qml/pages/DestinationsPage.qml:1128-1132 | crates/page-servers/src/lib.rs:557-559 | done | `what_stops_save_and_test` (crates/page-servers/src/draft.rs:202) |
| JSON body with variable pills | qml/pages/DestinationsPage.qml:1136-1142 | crates/page-servers/src/lib.rs:560-566, crates/page-servers/src/lib.rs:1030 | done | `var_runs_pills_only_variables` (crates/page-servers/src/lib.rs:1177) |
| Extra form fields (JSON), validated | qml/pages/DestinationsPage.qml:1146-1150, qml/pages/DestinationsPage.qml:748 | crates/page-servers/src/lib.rs:567-573, crates/page-servers/src/draft.rs:144 | done | `what_stops_save_and_test` (crates/page-servers/src/draft.rs:202) |
| vgy.me user key field | qml/pages/DestinationsPage.qml:1155-1166 | crates/page-servers/src/lib.rs:574-578, crates/page-servers/src/draft.rs:137-142 | done | `imgur_and_vgy_me_own_their_key` (crates/page-servers/src/draft.rs:236) |
| URL extractor with pills | qml/pages/DestinationsPage.qml:1172-1179 | crates/page-servers/src/lib.rs:579-587, crates/page-servers/src/lib.rs:1020 | done | `var_runs_pills_only_variables` (crates/page-servers/src/lib.rs:1177) |
| Imgur Client-ID field and note | qml/pages/DestinationsPage.qml:1188-1199 | crates/page-servers/src/lib.rs:588-593, crates/page-servers/src/draft.rs:115-123 | done | `imgur_and_vgy_me_own_their_key` (crates/page-servers/src/draft.rs:236) |
| Headers (JSON), validated | qml/pages/DestinationsPage.qml:1207-1211, qml/pages/DestinationsPage.qml:720 | crates/page-servers/src/lib.rs:594-600, crates/page-servers/src/draft.rs:125 | done | `what_stops_save_and_test` (crates/page-servers/src/draft.rs:202) |
| Credentials (curl -u) | qml/pages/DestinationsPage.qml:1215-1219 | crates/page-servers/src/lib.rs:602 | done | `what_stops_save_and_test` (crates/page-servers/src/draft.rs:202) |
| S3 region | qml/pages/DestinationsPage.qml:1223-1228 | crates/page-servers/src/lib.rs:603-607 | done | `what_stops_save_and_test` (crates/page-servers/src/draft.rs:202) |
| Public URL base | qml/pages/DestinationsPage.qml:1232-1237 | crates/page-servers/src/lib.rs:608-612 | done | none |
| Variable chip bar (click inserts a token) | qml/pages/DestinationsPage.qml:129-152, qml/pages/DestinationsPage.qml:1253-1261, src/upload/UploadManager.cpp:740 | crates/page-servers/src/lib.rs:530-546, crates/page-servers/src/lib.rs:1051-1155, crates/unisic-kit/src/input.rs:164-177, crates/unisic-kit/src/input.rs:332-343 | done | `a_chip_types_its_variable_into_the_focused_field` (crates/page-servers/src/lib.rs:1264), `the_chips_of_a_field_at_the_bottom_edge_stay_in_the_sheet` (crates/page-servers/src/lib.rs:1281), `a_token_steps_past_the_one_it_left_the_caret_in` (crates/unisic-kit/src/input.rs:982) |
| GitHub fields (repo, branch, token) | qml/pages/DestinationsPage.qml:1033-1099 (`visible: gitHubMode`, parked) | none | not applicable (parked in the original) | none |
| Test upload button, checkerboard PNG | qml/pages/DestinationsPage.qml:1293-1306, src/upload/UploadManager.cpp:1084 | crates/page-servers/src/lib.rs:231-254, crates/unisic-upload/src/curl.rs:528-536 | done | `file_upload_and_test_image` (crates/unisic-upload/src/tests.rs:296) |
| Test result banner, selectable link | qml/pages/DestinationsPage.qml:943-999 | crates/page-servers/src/lib.rs:446-484 | done | none |
| curl test warning (file stays on server) | qml/pages/DestinationsPage.qml:1277-1279 | crates/page-servers/src/lib.rs:693-696 | done | none |
| Closing the sheet stops the test | qml/pages/DestinationsPage.qml:665 | crates/page-servers/src/lib.rs:160-172 | done | `cancel_kills_curl` (crates/unisic-upload/src/tests.rs:534) |
| Save, duplicate name refused | qml/pages/DestinationsPage.qml:1344-1363 | crates/page-servers/src/lib.rs:256-267, crates/page-servers/src/draft.rs:152-161 | done | `round_trip_keeps_what_the_form_does_not_own` (crates/page-servers/src/draft.rs:180) |
| Tab cycles inside the sheet | qml/pages/DestinationsPage.qml:1324, qml/pages/DestinationsPage.qml:1340 | crates/page-servers/src/lib.rs:760-773, crates/page-servers/src/lib.rs:777 | done | manual: needs real keyboard |
| Focus returns to the opener on close | qml/pages/DestinationsPage.qml:624 | crates/page-servers/src/lib.rs:838-846 | done | manual: needs real keyboard |

### Notes

- **Main-window upload progress bar (missing, S):** only the capture card shows progress; file, clipboard and watched-folder uploads show a toast at start and end.
- **File dialogs (partial, S, blocked on gpui):** `prompt_for_paths` takes no title, filter or start folder.
- **Card server menu (partial, M):** drawn over the card because a layer surface has no child popup in gpui.
- **Transport difference:** the port sends http servers through curl too; behaviour is covered by loopback tests, live hosts were not contacted in this audit.
- **Undetermined:** whether the original offers a user-facing cancel for a running capture upload (only the watched-folder cancel at `src/upload/UploadSources.cpp:86` was confirmed); the deletion link is stored by both apps but no UI that opens it was found in either; `tests/UploadUrlTest.cpp` live tests (`liveBuzzheavierUpload`, `liveVgyMeUpload`) have no port twin by design.

## Global hotkeys

Backends, desktop shortcut stores, every hotkey action id, the recorder and its conflict lines, and the default chord policy; the `hotkey*` setting rows themselves are in the settings part. Original paths are relative to `unisic/` (kit files as `unisic-kit/...`), port paths to the worktree.

### Backends

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| KGlobalAccel only on KDE (KWin on the bus or XDG_CURRENT_DESKTOP kde/plasma), daemon D-Bus activated | src/hotkeys/GlobalHotkeys.cpp:62-96 | crates/unisic-shell/src/hotkeys.rs:267-281 | done | manual: needs KDE Plasma (KWin) |
| KGlobalAccel registration under its own component, IsDefault with autoloading so a KCM key survives | src/hotkeys/GlobalHotkeys.cpp:245-290, src/AppContext.cpp:6888-6891 | crates/unisic-shell/src/hotkeys.rs:237-240, crates/unisic-shell/src/hotkeys.rs:287-290, crates/unisic-shell/src/hotkeys.rs:348-358 | done | manual: needs KDE Plasma (KWin) |
| An edit is pushed with SetPresent and NoAutoloading, then the active keys are read back | src/hotkeys/GlobalHotkeys.cpp:312-343, src/AppContext.cpp:7078-7117 | crates/unisic-shell/src/hotkeys.rs:326-337 | done | manual: needs KDE Plasma (KWin) |
| Verify and repair on every launch: a lost key is asserted again, a KCM key adopted | src/AppContext.cpp:6949-6977, src/AppContext.cpp:3177 | crates/unisic-shell/src/hotkeys.rs:349-367 | done | manual: needs KDE Plasma (KWin) |
| A key press runs the action (globalShortcutPressed) | src/hotkeys/GlobalHotkeys.cpp:188-198, src/hotkeys/GlobalHotkeys.cpp:519 | crates/unisic-shell/src/hotkeys.rs:341-347, crates/unisic-shell/src/hotkeys.rs:374-387 | done | manual: needs KDE Plasma (KWin) |
| An edit in System Settings shows on the row | src/hotkeys/GlobalHotkeys.cpp:200-243, src/AppContext.cpp:6803-6830 | crates/unisic-shell/src/hotkeys.rs:418-447 (both signals; kglobalacceld 6.8.4 exports both, its `setForeignShortcutKeys` emits `yourShortcutsChanged`) | done | manual: needs KDE Plasma (KWin) |
| Alternates the daemon reorders keep the user's chip order | src/AppContext.cpp:6805-6814 | crates/unisic-shell/src/hotkeys.rs:84-90, crates/unisic-shell/src/keys.rs:146-156 | done | `a_reordered_answer_keeps_the_users_order` (crates/unisic-shell/src/hotkeys.rs:714) |
| Shift+digit bound in all three encodings, folded back for display | src/hotkeys/GlobalHotkeys.cpp:98 | crates/unisic-shell/src/keys.rs:125-151 | done | `shift_digit_variants_expand_and_fold_back` (crates/unisic-shell/src/keys.rs:262) |
| An unparseable chord is never sent to the daemon | src/hotkeys/GlobalHotkeys.cpp:178 | crates/unisic-shell/src/keys.rs:99-104 | done | `portable_strings_round_trip_through_qt_keys` (crates/unisic-shell/src/keys.rs:248) |
| Upgrade cleanup: dead actions released and unregistered, zombie component purged | src/AppContext.cpp:6864-6866, src/AppContext.cpp:6921-6948 | none | not applicable (the port's component is new, no older keys live under it) | none |
| Dev build: F8 smoke test as a global key | src/AppContext.cpp:6917-6920, src/AppContext.cpp:7051-7053 | src/main.rs:294-297 (in-window F8 only) | not applicable (dev build only) | none |
| GlobalShortcuts portal: interface probe, then the bind response is the real test | src/hotkeys/PortalGlobalShortcuts.cpp:133, src/AppContext.cpp:6981-7013 | crates/unisic-shell/src/hotkeys.rs:508-514 | done | manual: needs the portal |
| Portal session binds every action with a description and a preferred trigger | src/AppContext.cpp:7017-7028, src/hotkeys/PortalGlobalShortcuts.cpp:209-353 | crates/unisic-shell/src/hotkeys.rs:427-453, crates/unisic-shell/src/hotkeys.rs:478-506, crates/unisic-shell/src/keys.rs:206-240 | done | `portal_triggers` (crates/unisic-shell/src/keys.rs:286) |
| Portal Activated signal runs the action | src/hotkeys/PortalGlobalShortcuts.cpp:389-395 | crates/unisic-shell/src/hotkeys.rs:458-476 | done | manual: needs the portal |
| A broken portal falls back to the shortcut stores card | src/AppContext.cpp:6993-7004 | crates/unisic-shell/src/hotkeys.rs:511-513, crates/unisic-shell/src/binder.rs:769-776 | done | manual: needs the portal |
| Portal counted as the backend while the first bind runs (no card flash) | src/AppContext.cpp:7008-7011 | crates/unisic-shell/src/hotkeys.rs:633-637 | done | manual: needs the portal |
| A failed portal bind is retried once through a fresh session | src/hotkeys/PortalGlobalShortcuts.cpp:355-370 | crates/unisic-shell/src/hotkeys.rs:604-616 | done | manual: needs the portal |
| Re-bind after the portal restarts (owner change, Session.Closed) | src/hotkeys/PortalGlobalShortcuts.cpp:66-100, src/hotkeys/PortalGlobalShortcuts.cpp:281-291 | crates/unisic-shell/src/hotkeys.rs:535-570, crates/unisic-shell/src/hotkeys.rs:655-667 | done | manual: needs the portal |
| App id registered with the host portal Registry before binding | src/hotkeys/PortalGlobalShortcuts.cpp:107-131 | crates/unisic-shell/src/hotkeys.rs:478-490, crates/unisic-shell/src/hotkeys.rs:575, crates/unisic-shell/src/hotkeys.rs:658-660 (on the hotkey thread's private connection) | done | manual: needs the portal |
| X11 XGrabKey backend (NumLock and CapsLock variants, BadAccess conflicts) | unisic-kit/src/hotkeys/X11Hotkeys.cpp:93-140, src/AppContext.cpp:6872-6886, src/AppContext.cpp:7033-7069 | crates/unisic-shell/src/hotkeys.rs:338-347 (on an X11 session without KGlobalAccel), crates/unisic-shell/src/hotkeys.rs:740-925 (grabs on the root window from its own `x11rb` connection, the four lock variants, an action refused when none of its chords was given and one was held, shown with the whole list as "taken by another application"), crates/unisic-shell/src/keys.rs:243-276 (ShortcutKeyMap's keysyms) | done | `x11_grabs_fire_under_the_lock_keys_and_report_a_held_key` (crates/unisic-shell/src/hotkeys.rs:1033: a virtual KWin with Xwayland, keys pressed through XTEST), `x11_keysyms_follow_the_originals_map` (crates/unisic-shell/src/keys.rs:291) |
| Windows RegisterHotKey backend | unisic-kit/src/hotkeys/X11Hotkeys_win.cpp:1-60, src/hotkeys/HotkeyDefaults.h:14-17 | missing (crates/unisic-shell/src/hotkeys.rs:9-11) | missing | none |
| Backend forced by an environment variable (`UNISIC_HOTKEY_BACKEND` portal or x11) | src/hotkeys/GlobalHotkeys.cpp:80-83, src/AppContext.cpp:6874-6878 | crates/unisic-shell/src/hotkeys.rs:318-347 (`UNISIC_GPUI_HOTKEYS` portal, x11 or none; x11 takes XGrabKey over KGlobalAccel on a KDE X11 session) | done | none |

### Desktop shortcut stores

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Desktop detected from XDG_CURRENT_DESKTOP and the store's tool on PATH | src/hotkeys/ShortcutBinder.cpp:718-752 | crates/unisic-shell/src/binder.rs:569-603, crates/unisic-shell/src/binder.rs:665-671 | done | `desktops_are_detected_and_manual_text_lists_every_command` (crates/unisic-shell/src/binder.rs:1283) |
| COSMIC: Spawn entries in the custom shortcuts file, user entries kept, idempotent, removable | src/hotkeys/ShortcutBinder.cpp:105-228 | crates/unisic-shell/src/binder.rs:213-262, crates/unisic-shell/src/binder.rs:616-619 | done | `cosmic_writes_spawn_entries` (crates/unisic-shell/src/binder.rs:1031), `cosmic_keeps_the_users_entries_and_is_idempotent` (crates/unisic-shell/src/binder.rs:1042), `cosmic_strips_our_multiline_entry_on_reinstall` (crates/unisic-shell/src/binder.rs:1055) |
| GNOME, Budgie, Unity, Pop: gsettings custom keybindings, one per accelerator, keys the desktop reserves reported | src/hotkeys/ShortcutBinder.cpp:230-478 | crates/unisic-shell/src/binder.rs:264-448 | done | `gnome_writes_one_entry_per_accelerator_and_reports_a_taken_key` (crates/unisic-shell/src/binder.rs:1190), `gsettings_failure_is_reported_and_writes_nothing` (crates/unisic-shell/src/binder.rs:1248), `accelerators_compare_whatever_the_modifier_spelling` (crates/unisic-shell/src/binder.rs:1275) |
| Cinnamon: gsettings custom keybindings | src/hotkeys/ShortcutBinder.cpp:242-251, src/hotkeys/ShortcutBinder.cpp:341-350 | crates/unisic-shell/src/binder.rs:333-350 | done | `cinnamon_writes_one_entry_per_action_with_bare_names` (crates/unisic-shell/src/binder.rs:1224) |
| Xfce: xfconf-query application shortcuts | src/hotkeys/ShortcutBinder.cpp:480-546 | crates/unisic-shell/src/binder.rs:450-484 | done | `xfce_resets_ours_and_creates_one_property_per_accelerator` (crates/unisic-shell/src/binder.rs:1257) |
| Singularity: labwc rc.xml keybinds, then `labwc --reconfigure` | src/hotkeys/ShortcutBinder.cpp:548-687 | crates/unisic-shell/src/binder.rs:486-556, crates/unisic-shell/src/binder.rs:704-722 | done | `labwc_inserts_inside_keyboard` (crates/unisic-shell/src/binder.rs:1090), `labwc_keeps_the_desktops_entries_and_is_idempotent` (crates/unisic-shell/src/binder.rs:1105), `labwc_creates_a_missing_file_and_keyboard` (crates/unisic-shell/src/binder.rs:1152), `labwc_escapes_the_command` (crates/unisic-shell/src/binder.rs:1166) |
| Singularity: shortcuts put back when the desktop rewrites rc.xml, giving up after 5 rewrites | src/AppContext.cpp:6720-6795 | crates/unisic-shell/src/binder.rs:817-857 (the file is polled once a second instead of watched) | done | manual: needs the Singularity desktop |
| Other desktops: the commands to paste, with niri, Hyprland and sway examples | src/hotkeys/ShortcutBinder.cpp:689-714, src/hotkeys/ShortcutBinder.cpp:794-806 | crates/unisic-shell/src/binder.rs:633-663 | done | `desktops_are_detected_and_manual_text_lists_every_command` (crates/unisic-shell/src/binder.rs:1283) |
| Command: own binary, shell-quoted, ` --hotkey <id>`, in hotkeyActions order | src/AppContext.cpp:6617-6656 | crates/unisic-shell/src/binder.rs:723-761 | done | none |
| Entries marked as ours, the other app's entries left alone | src/hotkeys/ShortcutBinder.cpp:21-27 | crates/unisic-shell/src/binder.rs:9-11, crates/unisic-shell/src/binder.rs:24-26, crates/unisic-shell/src/binder.rs:63-65 (marker `unisic-gpui`; the original, matching `unisic`, still strips the port's) | done | `cosmic_remove_clears_ours_and_keeps_the_rest` (crates/unisic-shell/src/binder.rs:1067), `xfce_resets_ours_and_creates_one_property_per_accelerator` (crates/unisic-shell/src/binder.rs:1257) |
| Unmappable key skipped, taken key named in the toast | src/AppContext.cpp:6678-6705 | crates/unisic-shell/src/binder.rs:776-801 | done | `cosmic_skips_the_unmappable_and_writes_the_rest` (crates/unisic-shell/src/binder.rs:1080), `desktops_are_detected_and_manual_text_lists_every_command` (crates/unisic-shell/src/binder.rs:1283) |
| "Add shortcuts to <desktop>" and Remove, the installed flag stored | qml/pages/SettingsPage.qml:4928-4985, src/AppContext.cpp:6678-6716 | crates/unisic-shell/src/binder.rs:787-815, crates/unisic-shell/src/binder.rs:931-958 | done | manual: needs a desktop with a shortcut store |
| Show or hide the commands | qml/pages/SettingsPage.qml:4986-4995 | crates/unisic-shell/src/binder.rs:947-951, crates/unisic-shell/src/binder.rs:963-966 | done | none |
| Unavailable card only where no backend binds a key | qml/pages/SettingsPage.qml:4928-4930 | crates/page-settings/src/lib.rs:2330-2341, crates/page-settings/src/lib.rs:3617 | done | none |

### Hotkey actions (one row per action id)

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| capture-fullscreen | src/AppContext.cpp:607-615 | src/main.rs:567-580, crates/page-capture/src/lib.rs:79-89 | done | `a_hotkey_task_replaces_the_four_switches` (crates/unisic-after/src/options.rs:194) |
| capture-region | src/AppContext.cpp:616-620 | src/main.rs:880-893, crates/page-capture/src/lib.rs:501-515 (a second press while one is in flight is dropped, wherever the first started) | done | `a_capture_asked_for_while_one_is_in_flight_is_dropped` (crates/page-capture/src/lib.rs:1358) |
| capture-scroll | src/AppContext.cpp:621-623 | src/main.rs:880-893, crates/page-capture/src/lib.rs:303-308, crates/page-capture/src/lib.rs:501-515 (the in-flight guard on the page and without it) | done | `a_capture_asked_for_while_one_is_in_flight_is_dropped` (crates/page-capture/src/lib.rs:1358) |
| capture-window | src/AppContext.cpp:624-629 | src/main.rs:567-580, crates/page-capture/src/lib.rs:79-89 | done | `a_hotkey_task_replaces_the_four_switches` (crates/unisic-after/src/options.rs:194) |
| ocr-region | src/AppContext.cpp:630 | crates/page-capture/src/lib.rs:397, src/main.rs:565 | done | `read_text_takes_its_crop_and_the_others_go_on` (crates/page-capture/src/lib.rs:1153) |
| record-gif (start or stop) | src/AppContext.cpp:631-633 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| record-video (start or stop) | src/AppContext.cpp:634-636 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| instant-replay (save, or start) | src/AppContext.cpp:637-639 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| replay-toggle | src/AppContext.cpp:640-643 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| record-screen | src/AppContext.cpp:644-646 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| gif-screen | src/AppContext.cpp:647-649 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| record-window | src/AppContext.cpp:650-652 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| pause-recording | src/AppContext.cpp:653-654 | src/main.rs:587-591, crates/page-record/src/lib.rs:130-168 | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:641) |
| measure | src/AppContext.cpp:655-658 | crates/page-capture/src/lib.rs:396, src/main.rs:565 | done | none |
| copy-last | src/AppContext.cpp:606 | src/main.rs:879, crates/page-capture/src/after.rs:236 | done | `copy_last_before_any_capture_says_so` (crates/page-capture/src/after.rs:452) |
| edit-image | src/AppContext.cpp:659, src/AppContext.cpp:4411-4430 | src/main.rs:583, crates/page-edit/src/open.rs:186-196 | partial (the picker has no file filter or start folder) | none |
| trim-video | src/AppContext.cpp:660, src/AppContext.cpp:4411-4430 | src/main.rs:583, crates/page-edit/src/open.rs:186-196 | partial (the picker has no file filter or start folder) | none |
| upload-file | src/AppContext.cpp:661 | src/main.rs:584, crates/page-servers/src/sources.rs:206 | done | none |
| upload-clipboard | src/AppContext.cpp:662 | src/main.rs:585, crates/page-servers/src/sources.rs:276 | done | none |
| qr-clipboard | src/AppContext.cpp:663 | src/main.rs:586, crates/page-servers/src/sources.rs:296 | done | none |
| stop-recording (emergency stop: every recording and the replay ring) | src/AppContext.cpp:596-603 | src/main.rs:587-591 (`page_record::session::stop` and `page_record::replay::stop`), crates/page-record/src/lib.rs:130-168, crates/unisic-shell/src/lib.rs:389 (passes the shortcut recorder) | done | `hotkeys_toggle_and_the_tray_only_starts` (crates/page-record/src/lib.rs:719) |

### Recorder and conflicts

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| A chip per binding, its × removes it, "+ Add shortcut" or "+ Add alternative", up to 4 | unisic-kit/qml/components/UShortcutList.qml:16, unisic-kit/qml/components/UShortcutList.qml:80-111 | crates/unisic-kit/src/kit.rs:648-726, crates/unisic-shell/src/hotkeys.rs:143-157, crates/page-settings/src/lib.rs:1404-1416 | done | `chord_lists_edit` (crates/unisic-shell/src/hotkeys.rs:531) |
| A chord already on the row is not added twice | unisic-kit/qml/components/UShortcutList.qml:104-106 | crates/unisic-shell/src/hotkeys.rs:144-150 | done | `chord_lists_edit` (crates/unisic-shell/src/hotkeys.rs:531) |
| Listening label: "Press shortcut..." then the modifiers held so far | unisic-kit/qml/components/UShortcutRecorder.qml:113-114 | crates/unisic-kit/src/kit.rs:698-702, crates/unisic-shell/src/hotkeys.rs:201-209 | done | manual: needs a real keyboard |
| The next key press is the chord and nothing else sees it | unisic-kit/qml/components/UShortcutRecorder.qml:138-166 | crates/unisic-shell/src/hotkeys.rs:158-182 | done | manual: needs a real keyboard |
| Escape cancels, Backspace and Delete leave the row, an unbindable key keeps listening | unisic-kit/qml/components/UShortcutRecorder.qml:65-73, unisic-kit/qml/components/UShortcutRecorder.qml:154-162 | crates/unisic-shell/src/hotkeys.rs:166-177 | done | manual: needs a real keyboard |
| A click elsewhere (focus loss) ends listening | unisic-kit/qml/components/UShortcutRecorder.qml:182-185 | crates/unisic-shell/src/hotkeys.rs:186-199 | done | manual: needs a real pointer |
| Keyboard: Tab to the recorder, Space or Return starts it | unisic-kit/qml/components/UShortcutRecorder.qml:86, unisic-kit/qml/components/UShortcutRecorder.qml:138-150, unisic-kit/qml/components/UShortcutRecorder.qml:180 | crates/unisic-kit/src/kit.rs:748-750 (a Tab stop while idle, Enter or Space starts recording, the focus drawn as a 2 px accent border) | done | `tab_reaches_buttons_and_switches_but_not_a_disabled_one` (crates/unisic-kit/src/kit.rs:1737) |
| Recorded chord stored portably, Shift+symbol as Shift+digit checked against the physical key | src/hotkeys/ShortcutFormat.h:71-115, src/AppContext.cpp:1131-1136 | crates/unisic-shell/src/keys.rs:164-205 | partial (assumes the US digit row: gpui gives no scan code, crates/unisic-shell/src/keys.rs:164-166) | `recorded_keys_become_portable_chords` (crates/unisic-shell/src/keys.rs:273) |
| While listening: window shortcuts off, hotkey and forwarded actions dropped | qml/Main.qml:154-170, src/AppContext.cpp:604-605 | crates/unisic-shell/src/hotkeys.rs:158-182, crates/unisic-shell/src/lib.rs:383-384 | done | manual: needs a real keyboard |
| X11 grabs let go while listening, emergency stop kept | src/AppContext.cpp:1138-1155, src/AppContext.cpp:7039-7046 | crates/unisic-shell/src/hotkeys.rs:148-158 (the recorder tells the hotkey thread), crates/unisic-shell/src/hotkeys.rs:844-848, crates/unisic-shell/src/hotkeys.rs:870-880 (only the stop grabbed and marked while it listens) | done | `a_listening_recorder_releases_every_grab_but_the_stop` (crates/unisic-shell/src/hotkeys.rs:968), `x11_grabs_fire_under_the_lock_keys_and_report_a_held_key` (crates/unisic-shell/src/hotkeys.rs:1033) |
| Windows: Print Screen handed to the recorder | src/hotkeys/PrintKeyRelay.h:3-13, src/AppContext.cpp:1144 | missing (no Windows backend) | missing | none |
| The row names who holds a refused key (an app, the release or dev build of Unisic) | src/AppContext.cpp:3045-3110, qml/pages/SettingsPage.qml:690-701, qml/pages/SettingsPage.qml:726-741 | crates/unisic-shell/src/hotkeys.rs:303-360, crates/page-settings/src/lib.rs:1442-1445, crates/page-settings/src/lib.rs:1473-1492 (the line under the list, and in the description of its chips and recorder as nameBridge gives it) | done | `the_desktops_answer_replaces_the_binding_and_the_conflict` (crates/unisic-shell/src/hotkeys.rs:717), manual: the description read in code, not heard with a screen reader |
| Portal: a chord the portal did not take is marked on its row | none (the original turns the backend off instead, src/AppContext.cpp:6993-7004) | crates/unisic-shell/src/hotkeys.rs:500-504 | not applicable (port-only addition) | none |
| Emergency stop conflict line in the pane | qml/pages/SettingsPage.qml:4574-4594 | crates/unisic-shell/src/binder.rs:894-901, crates/unisic-shell/src/hotkeys.rs:330-360 | done | manual: needs KDE Plasma (KWin) with Ctrl+Escape held elsewhere |
| "Apply hotkeys" asserts every binding again, toast | qml/pages/SettingsPage.qml:4596-4605, src/AppContext.cpp:7119-7151 | crates/unisic-shell/src/binder.rs:886-892, crates/unisic-shell/src/hotkeys.rs:113-118 | done | `apply_hotkeys_sends_every_action_a_cleared_one_as_unbound` (crates/unisic-shell/src/hotkeys.rs:703) |
| Pane text per backend | qml/pages/SettingsPage.qml:4556-4568 | crates/unisic-shell/src/binder.rs:887-918 (X11, KGlobalAccel, portal and none; the Windows text goes with that backend) | done | none |
| Hotkey groups hidden where nothing can bind | qml/pages/SettingsPage.qml:4551, qml/pages/SettingsPage.qml:4624, qml/pages/SettingsPage.qml:712 | crates/page-settings/src/lib.rs:2328-2341 | done | manual: screenshot with `UNISIC_GPUI_HOTKEYS=none` on a desktop without a store shows only the unavailable card |
| A settings import binds every key again | src/AppContext.cpp:6607-6608 | crates/unisic-shell/src/lib.rs:317-327, crates/unisic-shell/src/hotkeys.rs:131-141 | done | none |
| Capture tiles show the first binding as key caps | qml/components/ActionTile.qml:81, qml/components/Hotkeys.js:6-8, qml/pages/CapturePage.qml:213-216 | crates/page-capture/src/lib.rs:553, crates/page-capture/src/lib.rs:579, crates/unisic-kit/src/settings.rs:168-179, crates/unisic-kit/src/kit.rs:1243-1245 | done | `a_tile_shows_the_first_binding_key_by_key` (crates/unisic-kit/src/settings.rs:196) |
| "No hotkey yet, set one" opens Settings at Hotkeys | qml/components/SourceTile.qml:135-146 | crates/unisic-kit/src/kit.rs:1265-1280 | done | `set_one_opens_settings_and_never_starts_the_tile` (crates/unisic-kit/src/kit.rs:1600) |

### Default chords and policy

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Linux defaults: Meta+Shift+1, 2, 3 for the shots, R record, T OCR, C copy last, G GIF, I save replay | src/hotkeys/HotkeyDefaults.h:26-32, src/Settings.h:483-487, src/Settings.h:654, src/Settings.h:751-754 | crates/unisic-settings/src/defs.rs:32-38, crates/unisic-settings/src/defs.rs:112, crates/unisic-settings/src/defs.rs:153-155 ("" in settings.json is unbound, an absent key the default) | done | `hotkeys_default_to_the_originals_and_an_unbound_one_stays_unbound` (crates/unisic-settings/src/tests.rs:29) |
| Windows defaults on Print Screen (Print, Ctrl+Print, Alt+Print, Shift+Print, Ctrl+Shift+Print) | src/hotkeys/HotkeyDefaults.h:16-24 | crates/unisic-settings/src/defs.rs:34-38, crates/unisic-settings/src/defs.rs:112, crates/unisic-settings/src/defs.rs:153-155 | partial (the defaults are there, there is no Windows backend) | none |
| Emergency stop always bound, not editable: Ctrl+Escape (Ctrl+Alt+Escape on Windows), fires even while a recorder listens | src/AppContext.cpp:592-603, src/AppContext.cpp:6893-6916, src/AppContext.cpp:7025-7026, src/AppContext.cpp:7047-7050, src/hotkeys/HotkeyDefaults.h:24, src/hotkeys/HotkeyDefaults.h:33 | crates/unisic-settings/src/defs.rs:156-158 (hidden `hotkeyEmergencyStop`, no row; "" binds none, for a desktop where the C++ app holds the key), crates/unisic-shell/src/hotkeys.rs:64-80, crates/unisic-shell/src/hotkeys.rs:146-155, crates/unisic-shell/src/hotkeys.rs:423-427, crates/unisic-shell/src/lib.rs:367-370, src/main.rs:587-591 | done | `hotkeys_default_to_the_originals_and_an_unbound_one_stays_unbound` (crates/unisic-settings/src/tests.rs:29), manual: needs KDE Plasma (KWin) or the portal |
| What the desktop reports bound is what the row shows and the settings store | src/AppContext.cpp:7099-7112, src/AppContext.cpp:6803-6830 | crates/unisic-shell/src/hotkeys.rs:118-130 | done | `the_desktops_answer_replaces_the_binding_and_the_conflict` (crates/unisic-shell/src/hotkeys.rs:541) |
| Bindings kept in the settings file under the original's hotkey keys | src/Settings.h:483-487, src/Settings.h:750-767 | crates/unisic-shell/src/lib.rs:84-108, crates/unisic-shell/src/hotkeys.rs:61-63 | done | `the_old_files_are_taken_over_once` (crates/unisic-shell/src/store.rs:158) |

### Notes

- **Hotkey actions with no handler (done):** copy-last goes to `page_capture::after::copy_last` (`src/main.rs:747`), the recording verbs to `page_record::run`, OCR and measure to the capture overlay.
- **Emergency stop (done):** Ctrl+Escape is bound on every start by both backends, passes a listening recorder and stops every recording and the replay ring. On a desktop that also runs the original, one of the two holds it and the other shows the conflict line; the port-only hidden key `hotkeyEmergencyStop` set to `""` binds none (and releases one an earlier run bound).
- **Per-hotkey task presets and the in-flight guard (done):** a hotkey capture carries its task to `options_for` (`a_hotkey_task_replaces_the_four_switches`), and a second press while one is in flight is dropped on the page and without it (`a_capture_asked_for_while_one_is_in_flight_is_dropped`).
- **Default chords (done):** the original's, in `crates/unisic-settings/src/defs.rs`. An action the user clears is stored as `""`, which stays unbound across restarts; an absent key is the default.
- **X11 XGrabKey backend (done):** gpui is built with the `x11` feature (`Cargo.toml:40`); on an X11 session without KGlobalAccel, or with `UNISIC_GPUI_HOTKEYS=x11`, an XGrabKey thread on its own `x11rb` connection grabs every chord with the four lock variants (`crates/unisic-shell/src/hotkeys.rs:740-925`). The build needs the `libxkbcommon-x11` development package. Tested on a throwaway `kwin_wayland --virtual --xwayland` (`crates/nested-kwin`), keys pressed through XTEST.
- **Portal robustness (done):** a failed bind is retried once through a fresh session, a portal restart or our session's Closed binds again (re-registering the app id after a restart), and Portal counts as the backend while the first bind runs.
- **KGlobalAccel details (done):** both change signals are heard, pure reorders dropped, "Apply hotkeys" unbinds cleared actions, the conflict line names the release or dev build and joins the row's accessible description.
- **Recorder (partial, needs gpui):** the idle add button is a tab stop with a Space or Return start; checking the physical key for Shift+symbol waits until the gpui fork exposes scan codes.
- **Smaller UI gaps (partial, needs gpui):** the edit-image and trim-video picker needs a filter, which depends on the gpui fork: `PathPromptOptions` has no filter. The "set one" link opens Settings at the row; hotkey groups are hidden where nothing can bind, as in the original.
- **Undetermined:**
  - which of its two change signals kglobalacceld 6.8.4 emits for a KCM edit (both are exported; the port hears both);
  - whether a portal `Activated` from a closed session can reach the port (no session-handle check, `crates/unisic-shell/src/hotkeys.rs:467-471`).
  - No backend or store was exercised on a real desktop, because the brief allows no app runs.

## Capture card, notifications, toasts and sounds

Covers the capture card (`qml/NotificationPopup.qml`, `src/notify/*` without ClipOsd), the native notification fallback, toasts, Do Not Disturb and the sound cues. Original paths are relative to the original repo root, port paths to the worktree root. Upload internals are in the Uploads part; only the card's side of them is here.

### Where the card appears

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Layer-shell card (overlay layer, `unisic-notification` namespace, no exclusive zone, no keyboard) | src/notify/CardSurface.cpp:47-69, src/notify/LayerShellNotifier.cpp:40-82 | crates/page-capture/src/card.rs:141-155 | done | manual: needs the compositor |
| Card on the screen under the pointer | src/notify/LayerShellNotifier.cpp:50-52, src/notify/LayerShellNotifier.cpp:79-80 | crates/page-capture/src/card.rs:137 (no output set on the layer surface; the fallback window uses the primary display) | partial (the compositor or the primary display picks the screen) | manual: needs two screens |
| GNOME and X11 card (override-redirect helper process) | src/AppContext.cpp:3437-3461, src/AppContext.cpp:3487, src/notify/NotificationHelper.cpp:279-302 | crates/page-capture/src/card.rs:133-140, crates/page-capture/src/card.rs:161-170 (an ordinary pop-up window once the layer surface fails) | partial (no helper: mutter places the pop-up where it likes, nothing keeps it above a fullscreen app) | manual: needs the compositor |
| Windows card (tool window, on top, never focused, work area of the pointer's screen) | src/notify/CardSurface_win.cpp:19-47 | crates/page-capture/src/card.rs:118, crates/page-capture/src/card.rs:137-140, crates/page-capture/src/card.rs:157 | partial (full bounds of the primary display, so a bottom card can sit under the taskbar; staying on top not confirmed) | manual: needs Windows |
| Native desktop notification when the card is off or unsupported (thumbnail, Open, Copy, Upload, Delete, expiry from Hide after, cached `notif-*.png`) | src/AppContext.cpp:5790-5794, src/notify/DesktopNotifier.cpp:91-170, src/notify/DesktopNotifier.cpp:172-187, src/notify/CaptureNotification.cpp:30-45 | crates/page-capture/src/after.rs:196-200, crates/page-capture/src/card.rs:170-175 (no layer shell and no X server), crates/page-capture/src/card.rs:192-250, crates/unisic-shell/src/notify.rs:47-104, crates/unisic-shell/src/notify.rs:253-268 | done | `a_capture_goes_out_with_its_buttons_thumbnail_file_and_expiry` (crates/unisic-shell/src/notify.rs:360), manual: fake notification server on a private bus with a virtual KWin got the Notify call, Delete trashed the file and its History entry, the thumbnail went on close |
| One card at a time, a new capture replaces it | src/AppContext.cpp:5748-5756 | crates/page-capture/src/card.rs:75-80, crates/page-capture/src/card.rs:83, crates/page-capture/src/card.rs:170-173 | done | none |
| Card after a screenshot | src/AppContext.cpp:4136-4137 | crates/page-capture/src/after.rs:196-200 | done | `the_master_switch_silences_both_and_a_fullscreen_app_only_the_card` (crates/page-capture/src/after.rs:213) |
| Card after a recording or GIF (kind badge, Trim, Copy file) | src/AppContext.cpp:3965-3968, qml/NotificationPopup.qml:412-424, qml/NotificationPopup.qml:179 | crates/page-record/src/session.rs:147-152, crates/page-capture/src/card.rs:347-359, crates/page-capture/src/card.rs:558-573 | done | `a_recording_offers_its_file_and_trim_and_never_the_editor` (crates/page-capture/src/card.rs:680) |
| Card closed as soon as the next capture starts | none (the old card is retired only when the new one shows, src/AppContext.cpp:5748-5756) | crates/page-capture/src/lib.rs:289, crates/page-capture/src/lib.rs:399 | not applicable (port-only: keeps the card out of the next shot) | none |
| Developer hook `UNISIC_GPUI_CARD` (plain window, auto-click a button) | none | crates/page-capture/src/card.rs:30-33, crates/page-capture/src/card.rs:131 | not applicable (port-only developer hook) | none |

### Card styles

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Casual 400x150 (122 px thumbnail, "Capture ready", status line, 32 px buttons) | qml/NotificationPopup.qml:395-445, src/notify/NotifCard.h:50-58 | crates/page-capture/src/card.rs:64-73, crates/page-capture/src/card.rs:512-524 | done | none |
| Compact 380x96 (76 px thumbnail, 28 px buttons) | qml/NotificationPopup.qml:447-477 | crates/page-capture/src/card.rs:431-436 | done | none |
| Small 380x52 (one row, inline close, 24 px buttons) | qml/NotificationPopup.qml:479-526 | crates/page-capture/src/card.rs:437-452 | done | none |
| Minimal 300x36 pill (dot red while uploading, click opens the preview, inline close) | qml/NotificationPopup.qml:528-571 | crates/page-capture/src/card.rs:453-478 | done | none |
| Thumbnail 240x150 image-first (scrim darker on hover, buttons over the image, status strip) | qml/NotificationPopup.qml:573-620 | crates/page-capture/src/card.rs:479-511 | done | none |
| Style latched when the card is made, unknown style is casual | qml/NotificationPopup.qml:38, qml/NotificationPopup.qml:113-114 | crates/page-capture/src/card.rs:84-85, crates/page-capture/src/card.rs:64-73 | done | none |
| Corner close on casual, compact and thumbnail | qml/NotificationPopup.qml:622-631 | crates/page-capture/src/card.rs:526, crates/page-capture/src/card.rs:593 | done | none |

### Card buttons

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Edit (opens the editor, closes the card) | qml/NotificationPopup.qml:192, src/notify/CaptureNotification.cpp:139-143 | crates/page-capture/src/card.rs:241-244, crates/page-capture/src/after.rs:35-37 | done | none |
| Copy image ("Copied to clipboard" toast, 900 ms checkmark) | qml/NotificationPopup.qml:149-158, qml/NotificationPopup.qml:210-214, src/notify/CaptureNotification.cpp:152-156 | crates/page-capture/src/card.rs:245-262, crates/page-capture/src/card.rs:295 | done | none |
| Copy link (after an upload, checkmark, "Link copied" toast) | qml/NotificationPopup.qml:195, qml/NotificationPopup.qml:215, src/notify/CaptureNotification.cpp:168-174 | crates/page-capture/src/card.rs:307, crates/page-capture/src/card.rs:360-366, crates/page-capture/src/card.rs:391 | done | none |
| Show QR code of the link | qml/NotificationPopup.qml:196, src/notify/CaptureNotification.cpp:176-180 | crates/page-capture/src/card.rs:223, crates/page-capture/src/card.rs:267-271, crates/page-capture/src/preview.rs:142 | done | none |
| Show in folder (saves an unsaved capture first) | qml/NotificationPopup.qml:198, src/notify/CaptureNotification.cpp:208-214 | crates/page-capture/src/card.rs:309, crates/page-capture/src/card.rs:351-358, crates/page-capture/src/after.rs:55-77 | done | none |
| Upload to the active server, card follows its progress and link | qml/NotificationPopup.qml:200-201, qml/NotificationPopup.qml:219, src/notify/CaptureNotification.cpp:224-236, src/AppContext.cpp:5665 | crates/page-capture/src/card.rs:220, crates/page-capture/src/card.rs:229-234, crates/page-capture/src/after.rs:27-32, crates/page-capture/src/upload.rs:57-124 | done | `an_upload_ends_in_the_history_entry_and_a_failure_names_the_picked_server` (crates/page-capture/src/upload.rs:217) |
| Upload: right-click menu of servers (more than one server) | qml/NotificationPopup.qml:236-254, src/notify/CaptureNotification.cpp:238-245, src/notify/NotifCard.h:132 | crates/page-capture/src/card.rs:104, crates/page-capture/src/card.rs:418-494, crates/page-capture/src/card.rs:604-607, crates/page-capture/src/card.rs:936, crates/page-capture/src/card.rs:988-1042 | partial (on Wayland a popup of the card at the pointer that may hang past its edge, closed by a pick, Escape, a press elsewhere or the card going, and holding the countdown; X11 and Windows have no gpui popup, so there the list is drawn over the card) | `the_servers_menu_is_a_popup_of_the_card_that_holds_the_countdown_until_it_closes` (crates/page-capture/src/card.rs:1056) |
| Copy text (OCR) | qml/NotificationPopup.qml:203, src/notify/CaptureNotification.cpp:261-264 | crates/page-capture/src/card.rs:224, crates/page-capture/src/card.rs:272, crates/page-capture/src/after.rs:41 | done | none |
| Trim recording | qml/NotificationPopup.qml:204-205, src/notify/CaptureNotification.cpp:266-274 | crates/page-capture/src/card.rs:275-280, crates/page-capture/src/card.rs:354 | done | `a_recording_offers_its_file_and_trim_and_never_the_editor` (crates/page-capture/src/card.rs:680) |
| Delete (to the trash, refuses a starred capture with a toast, closes the card) | qml/NotificationPopup.qml:206, src/notify/CaptureNotification.cpp:247-259, src/history/HistoryStore.cpp:619-634 | crates/page-capture/src/card.rs:368-372, crates/page-capture/src/after.rs:79-89, crates/page-capture/src/lib.rs:146-157, crates/unisic-history/src/lib.rs:299-309 | done | `remove_star_and_rename_go_through_the_file` (crates/unisic-history/src/lib.rs:649) |
| Dismiss button | src/notify/CaptureNotification.cpp:276-279 | crates/page-capture/src/card.rs:422-428 | done | none |
| Hidden actions (`hiddenNotifActions`) only take buttons away | qml/NotificationPopup.qml:160-163, qml/NotificationPopup.qml:191-192 | crates/page-capture/src/card.rs:287-289 | done | none |
| Action order (`notificationActionOrder`: unknown ids dropped, new ones appended) | qml/NotificationPopup.qml:59-78 | crates/page-capture/src/card.rs:335-345 | done | `action_order_takes_known_ids_once_and_appends_the_rest` (crates/page-capture/src/card.rs:614) |
| Button tooltips and spoken names | qml/NotificationPopup.qml:177-190 | crates/page-capture/src/card.rs:293-308 | done | none |

### Card behaviour

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Hide after `capturePopupDurationSec`, 0 keeps it open | qml/NotificationPopup.qml:33, qml/NotificationPopup.qml:86-105, qml/NotificationPopup.qml:127-135 | crates/page-capture/src/card.rs:91, crates/page-capture/src/card.rs:193-199 | done | none |
| Pointer on the card pauses the countdown and keeps the time left | qml/NotificationPopup.qml:57-58, qml/NotificationPopup.qml:381-392 | crates/page-capture/src/card.rs:282-295, crates/page-capture/src/card.rs:699-702, crates/page-capture/src/card.rs:745-747 | done (140 ms grace after the pointer leaves; manual: needs real pointer) | `the_countdown_waits_a_moment_after_the_pointer_leaves_and_through_a_drag` (crates/page-capture/src/card.rs:760) |
| Open server menu pauses the countdown | qml/NotificationPopup.qml:46, qml/NotificationPopup.qml:108-112 | crates/page-capture/src/card.rs:195 | done | none |
| Thumbnail drag pauses the countdown | qml/NotificationPopup.qml:39-43, qml/NotificationPopup.qml:300-302 | crates/page-capture/src/card.rs:498-504, crates/page-capture/src/card.rs:716-740 | done (from the press until the release, or until the drag out ends with gpui's FileDropEvent::Ended; manual: needs real pointer) | `the_countdown_waits_a_moment_after_the_pointer_leaves_and_through_a_drag` (crates/page-capture/src/card.rs:760) |
| Countdown bar, brighter while paused | qml/NotificationPopup.qml:366-378, qml/NotificationPopup.qml:633-647 | crates/page-capture/src/card.rs:527-533, crates/page-capture/src/card.rs:594-603 | done | none |
| Upload progress in the bar | qml/NotificationPopup.qml:635-647 | crates/page-capture/src/card.rs:527-533 | done | none |
| Status line (Uploading n%, link in accent, failure in red, file name, "Not saved") | qml/NotificationPopup.qml:316-331 | crates/page-capture/src/card.rs:354-360 | done | none |
| Thumbnail click opens the floating preview | qml/NotificationPopup.qml:303, src/notify/CaptureNotification.cpp:145-150 | crates/page-capture/src/card.rs:394-398, crates/page-capture/src/preview.rs:137 | done | manual: needs real pointer |
| Always-on preview cue over the thumbnail | qml/NotificationPopup.qml:284-296 | crates/page-capture/src/card.rs:414-419 | done | none |
| Drag the file out to another app (unsaved capture as a temp PNG kept owner-only) | qml/NotificationPopup.qml:264-313, src/notify/CaptureNotification.cpp:60-84 | crates/page-capture/src/card.rs:510-514, crates/page-capture/src/after.rs:44-62 | done (manual: the drop into another app needs real pointer) | `an_unsaved_capture_is_handed_over_as_a_png_only_its_owner_reads` (crates/page-capture/src/after.rs:222) |
| Card read as one notification with a state name | qml/NotificationPopup.qml:338-345 | crates/page-capture/src/card.rs:362-368, crates/page-capture/src/card.rs:577-578 | done | none |
| Never takes the keyboard | src/notify/CardSurface.cpp:56, src/notify/CardSurface_win.cpp:21-25 | crates/page-capture/src/card.rs:118, crates/page-capture/src/card.rs:151 | done | manual: needs the compositor |
| Only the card takes the pointer, the shadow gutter lets clicks through | src/notify/NotifCard.h:33-37 | crates/page-capture/src/card.rs:97-98 | done | manual: needs the compositor |
| Six positions, centres included | src/notify/CardSurface.cpp:58-67, src/notify/CardSurface_win.cpp:37-46, src/notify/NotificationHelper.cpp:307-313 | crates/page-capture/src/card.rs:128-129, crates/page-capture/src/card.rs:143-149 (no side anchor), crates/page-capture/src/card.rs:181-192 | done | `the_margin_is_kept_outside_the_gutter_and_centres_are_centred` (crates/page-capture/src/card.rs:636), manual: needs the compositor |
| Distance from the screen edge, measured outside the 16 px gutter | src/notify/LayerShellNotifier.cpp:47-48, src/notify/CardSurface.cpp:62-67, src/notify/NotificationHelper.cpp:305-313 | crates/page-capture/src/card.rs:130, crates/page-capture/src/card.rs:152 | done | `the_margin_is_kept_outside_the_gutter_and_centres_are_centred` (crates/page-capture/src/card.rs:636) |

### Notification settings and preview

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Live card preview on the Notifications pane (style, corner) | qml/pages/SettingsPage.qml:3848-3850, qml/components/UNotifPreview.qml:1-487 | crates/page-settings/src/notif.rs:239-335, crates/page-settings/src/lib.rs:3279 | done | `order_slots_and_sizes_follow_the_original` (crates/page-settings/src/notif.rs:342) |
| Preview: click a button to hide or show it | qml/components/UNotifPreview.qml:109 | crates/page-settings/src/notif.rs:218-229 | done | manual: needs real pointer |
| Preview: drag a button to reorder | qml/components/UNotifPreview.qml:92 | crates/page-settings/src/notif.rs:192-233, crates/page-settings/src/notif.rs:68-75 | done | `order_slots_and_sizes_follow_the_original` (crates/page-settings/src/notif.rs:342) |
| Show notifications master switch (cards, native notifications and non-important toasts) | src/Settings.h:546, qml/pages/SettingsPage.qml:3863, src/AppContext.cpp:5739-5740, src/AppContext.cpp:1102-1103 | crates/page-settings/src/lib.rs:3365, crates/page-capture/src/after.rs:196, crates/unisic-kit/src/feedback.rs:34 | done | `the_master_switch_silences_both_and_a_fullscreen_app_only_the_card` (crates/page-capture/src/after.rs:213) |
| Show Unisic's own card (off by the master switch, hint without layer-shell) | src/Settings.h:774, qml/pages/SettingsPage.qml:3875-3889 | crates/page-settings/src/lib.rs:3366-3372, crates/page-settings/src/lib.rs:244-248, crates/page-settings/src/lib.rs:265 | done | `a_greyed_row_names_a_missing_capability_not_a_switched_off_setting` (crates/page-settings/src/lib.rs:4080) |
| Notification style combo (greyed with a hint without a card) | src/Settings.h:777, qml/pages/SettingsPage.qml:3895 | crates/page-settings/src/lib.rs:3373-3379, crates/page-capture/src/lib.rs:62 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Notification position combo (greyed with a hint without a card) | src/Settings.h:775, qml/pages/SettingsPage.qml:3916 | crates/page-settings/src/lib.rs:3380-3386, crates/page-capture/src/lib.rs:59 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Distance from the screen edge combo | src/Settings.h:784, qml/pages/SettingsPage.qml:3930 | crates/page-settings/src/lib.rs:3305-3311, crates/page-capture/src/lib.rs:61 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Hide after combo | src/Settings.h:778, qml/pages/SettingsPage.qml:3946 | crates/page-settings/src/lib.rs:3312-3318, crates/page-capture/src/lib.rs:60 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3699) |
| Real card preview on screen with unsaved values (previewCapturePopup, hideCapturePopupPreview) | src/AppContext.cpp:2913-2932, src/AppContext.h:823-836 (callers: src/diag/SmokeTests.cpp:3347, src/diag/SmokeTests.cpp:3389, src/diag/SmokeTests.cpp:6871) | crates/page-capture/src/card.rs:247-312 (the options with the overrides, withdrawn only while it is still the card shown), reached from the Developer pane | done | manual: a virtual KWin run (scratch config) showed the card and withdrew it after 3 s; with "order" the actions came folder, upload, copy, edit and the card left after 6 s |

### Quiet times

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Hide during fullscreen and Do Not Disturb (`muteOnFullscreen`, server's Inhibited sampled at capture start) | src/Settings.h:799, qml/pages/SettingsPage.qml:3962, src/AppContext.cpp:5757-5767, src/AppContext.cpp:1256-1259 | crates/page-settings/src/lib.rs:3407, crates/page-capture/src/lib.rs:241, crates/page-capture/src/lib.rs:290, crates/page-capture/src/lib.rs:403 (sampled before the overlay), crates/page-capture/src/after.rs:196 | done | `the_master_switch_silences_both_and_a_fullscreen_app_only_the_card` (crates/page-capture/src/after.rs:213) |
| Stuck-inhibitor guard (inhibitors already on at startup ignored) | src/notify/DesktopNotifier.cpp:26-80 | crates/unisic-shell/src/notify.rs:146-171, crates/unisic-shell/src/notify.rs:305-356 | done | `an_inhibitor_on_before_the_start_is_ignored_until_it_rises_again` (crates/unisic-shell/src/notify.rs:379) |
| Do not disturb while capturing (KDE Inhibit for the capture's length) | src/Settings.h:562, qml/pages/SettingsPage.qml:1769, src/AppContext.cpp:1364-1371, src/notify/NotificationInhibitor.cpp:32-80 | crates/page-settings/src/lib.rs:2497, crates/unisic-shell/src/notify.rs:173-227, crates/page-capture/src/lib.rs:449 (screenshots; recordings are the Recording part's) | done | manual: fake notification server on a private bus took Inhibit at the capture's start and UnInhibit at its end |

### Toasts

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Toast at the bottom of the main window, 4 s, up to 3 lines, newest replaces; off with the master switch unless important | qml/Main.qml:1104-1173, src/AppContext.cpp:1096-1106 | crates/unisic-kit/src/feedback.rs:30-55, crates/unisic-kit/src/feedback.rs:43-67, src/main.rs:328 | done | none |
| Important toast written to the log | src/AppContext.cpp:1100-1101 | crates/unisic-kit/src/feedback.rs:20-22 | done | none |
| Important toast while the window is closed goes out as a tray message (held while recording, a click opens the window) | src/AppContext.cpp:1107-1121, src/AppContext.cpp:7447-7450 | crates/unisic-kit/src/feedback.rs:20-41, src/main.rs:733-738, crates/unisic-shell/src/notify.rs:105-143, crates/unisic-shell/src/notify.rs:270-273, crates/unisic-shell/src/lib.rs (set_tray_state) | done | manual: fake notification server on a private bus got "No region to re-capture yet" as a dialog-warning message from a `--recapture` in the tray |
| Toast announced as a notification to screen readers | qml/Main.qml:1141-1142 | crates/unisic-kit/src/feedback.rs:66-68 (AccessKit Alert, which accesskit_atspi_common 0.19.1 maps to AT-SPI Notification, named with the text) | done | manual: the role mapping read in accesskit_atspi_common/src/node.rs:93; not heard with a screen reader |

### Sounds

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Capture sound on every capture (not for CLI output) | src/Settings.h:468, qml/pages/SettingsPage.qml:3978, src/AppContext.cpp:4059-4062, src/AppContext.cpp:5127-5130 | crates/page-capture/src/after.rs:102-106 (`save_cli` plays none), crates/unisic-shell/src/sound.rs:80-82 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3770), manual: needs real audio |
| Recording finished sound | src/Settings.h:471, qml/pages/SettingsPage.qml:4031, src/AppContext.cpp:3950, src/AppContext.cpp:5132-5135 | crates/page-record/src/session.rs:81-83 (every file that reaches History: recording, clip, session, trimmed copy), crates/unisic-shell/src/sound.rs:85-87 | done | `every_bound_row_names_a_setting_its_control_can_hold` (crates/page-settings/src/lib.rs:3770), manual: needs real audio |
| Record start sound, played before encoding with a tail sized to the cue | src/Settings.h:474, qml/pages/SettingsPage.qml:4071, src/AppContext.cpp:2367-2391, src/AppContext.cpp:2486-2499, src/AppContext.cpp:5249-5275 | crates/unisic-shell/src/sound.rs:95-106, crates/unisic-record/src/lib.rs:115-116, crates/unisic-record/src/lib.rs:639, crates/page-record/src/session.rs:242-244, crates/page-record/src/session.rs:253, crates/page-record/src/session.rs:296-302, crates/page-record/src/replay.rs:149-152, crates/page-record/src/replay.rs:220-230 (the ring: no countdown, the cue stays) | done | `the_bundled_cues_are_wavs_of_a_known_length` (crates/unisic-shell/src/sound.rs:228), manual: needs real audio and a recording |
| Trash sound (fixed, on every History trash) | src/AppContext.cpp:441, src/AppContext.cpp:5142-5147 | crates/page-capture/src/lib.rs:150-153 (one cue for a batch), crates/unisic-shell/src/sound.rs:90-92 | done | manual: needs real audio |
| Nine bundled cues (shutter, click, beep, ding, pop, chime, blip, snap, knock) plus trash | src/AppContext.cpp:2785-2793, src/AppContext.cpp:5162-5177 | assets/sounds (the original's files), crates/unisic-shell/src/sound.rs:15-33, crates/unisic-shell/src/sound.rs:156-171 (written to the cache, again when the size changed) | done | `the_bundled_cues_are_wavs_of_a_known_length` (crates/unisic-shell/src/sound.rs:228) |
| Player: pw-play, paplay, aplay, Windows PlaySound; notification media role | src/AppContext.cpp:2771-2783, src/AppContext.cpp:5196-5246, src/notify/NativeSound_win.cpp:12-17 | crates/unisic-shell/src/sound.rs:63-72, crates/unisic-shell/src/sound.rs:113-153 (Windows PlaySound: Windows is out of scope) | done | `the_player_gets_the_originals_role_and_volume_flags` (crates/unisic-shell/src/sound.rs:219), manual: needs real audio |
| Sound volume (0 mutes, per-player volume flags) | src/Settings.h:853, qml/pages/SettingsPage.qml:4112-4123, src/AppContext.cpp:5191-5223 | crates/unisic-shell/src/sound.rs:123-126, crates/unisic-shell/src/sound.rs:145-151 | done | `the_player_gets_the_originals_role_and_volume_flags` (crates/unisic-shell/src/sound.rs:219) |
| Custom sounds from ~/.config/unisic/sounds in the combos (OGG only when the player takes it, bare file names only) | src/AppContext.cpp:5277-5287, src/AppContext.cpp:2796-2801, src/AppContext.cpp:5178-5184 | crates/unisic-shell/src/sound.rs:36-61, crates/unisic-shell/src/sound.rs:74-77, crates/unisic-shell/src/sound.rs:165-169, crates/page-settings/src/lib.rs:507-514 (the folder is the port's, ~/.config/unisic-gpui/sounds) | done | `a_custom_sound_is_copied_beside_the_others_and_only_wav_or_ogg_are_listed` (crates/unisic-shell/src/sound.rs:237) |
| Add custom sound button (pick, copy in, de-dupe the name, select it) | qml/pages/SettingsPage.qml:4014-4028, src/AppContext.cpp:5289-5318 | crates/page-settings/src/lib.rs:807-827, crates/unisic-shell/src/sound.rs:189-212 (gpui's file prompt takes no type filter; the extension is checked after) | done | `a_custom_sound_is_copied_beside_the_others_and_only_wav_or_ogg_are_listed` (crates/unisic-shell/src/sound.rs:237) |
| Play (preview) button on each sound row, off for "Off" | qml/pages/SettingsPage.qml:4006-4013, src/AppContext.h:820-822 | crates/page-settings/src/lib.rs:2123-2142, crates/unisic-shell/src/sound.rs:108-111 | done | manual: needs real audio |

### Developer checks

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Test notification | qml/pages/SettingsPage.qml:5182, src/diag/SmokeTests.cpp:3356-3376 | crates/page-settings/src/dev.rs:56, crates/page-capture/src/card.rs:257-279 (the same gates and toasts, then the card or the desktop's notification) | done | manual: needs a notification server |
| Card preview (3 s) | qml/pages/SettingsPage.qml:5183, src/diag/SmokeTests.cpp:3338-3354 | crates/page-settings/src/dev.rs:57, crates/page-capture/src/card.rs:280-305 | done | manual: a virtual KWin run (scratch config) showed the card and withdrew it after 3 s; with "order" the actions came folder, upload, copy, edit and the card left after 6 s |
| Notification action order | qml/pages/SettingsPage.qml:5184, src/diag/SmokeTests.cpp:3378-3394 | crates/page-settings/src/dev.rs:58, crates/page-capture/src/card.rs:283-289 | done | manual: a virtual KWin run (scratch config) showed the card and withdrew it after 3 s; with "order" the actions came folder, upload, copy, edit and the card left after 6 s |
| Notification drag payload | qml/pages/SettingsPage.qml:5234, src/diag/SmokeTests.cpp:5067-5090 | crates/page-settings/src/dev.rs:106, crates/page-capture/src/card.rs:314-332 (gpui writes the URI list, so the check is on the file handed over) | done | `the_drag_payload_check_passes_and_leaves_nothing_behind` (crates/page-capture/src/card.rs:840) |
| Capture, Recording, Record start and Trash sound buttons | qml/pages/SettingsPage.qml:5236-5239, src/diag/SmokeTests.cpp:3114-3138 | crates/page-settings/src/dev.rs:108-111 | done | manual: needs real audio |
| Do not disturb | qml/pages/SettingsPage.qml:5265 | crates/page-settings/src/dev.rs:137 | done | manual: needs a KDE notification server |
| Notification server and layer-shell capability rows | src/AppContext.cpp:2521, src/AppContext.cpp:3464-3485 | crates/page-settings/src/dev.rs:16-33 | done | none |

### Notes

- **Sound cues (done):** `crates/unisic-shell/src/sound.rs` plays the original's bundled WAVs (written to the cache) and the user's files through pw-play, paplay or aplay with the volume flags and the notification media role, from the capture finish, the recording finish, the start cue and the History trash. Windows PlaySound waits with the rest of Windows.
- **Custom sounds (done):** `~/.config/unisic-gpui/sounds` is listed in the three combos and the add button copies a file in; gpui's file prompt has no type filter, so the extension is checked after the pick.
- **Native desktop notification (done):** `crates/unisic-shell/src/notify.rs` talks to `org.freedesktop.Notifications` over zbus: the capture with Open, Copy, Upload and Delete, its thumbnail in the cache and the Hide after expiry; the server's Inhibited flag with the stuck-inhibitor guard; KDE's Inhibit while a screenshot runs; the tray's message for a problem no window shows. The card falls back to it when there is no layer shell and no X server for its window. The recorder can call `notify::capture_begins` and `capture_ends` for Do not disturb while recording.
- **Master switch (done):** silences cards, native notifications and non-important toasts; the own card row is greyed while it is off.
- **Card position and margin (done):** the margin is measured to the surface, the card sits 16 px inside it, and the centre positions anchor only the top or bottom edge, as the original. Output under the pointer needs gpui to take an output for a layer surface.
- **Recording card (done):** video and GIF cards with the badge, Trim and Copy file; the thumbnail of a recording only drags the file out, as DragThumb.
- **Card actions (partial, S each):** QR and OCR wait on their hooks (`crates/page-capture/src/after.rs:63`, `crates/page-capture/src/after.rs:71`).
- **GNOME, X11 and Windows hosts (partial, M to L):** no override-redirect helper; the pop-up fallback uses the primary display's full bounds, not the work area of the pointer's screen.
- **Real card preview (partial, S):** `previewCapturePopup` is reached only from the Developer pane and smoke tests in the original; the port's Developer pane buttons run it through `page_capture::card::dev` (set as `unisic_shell::DevCard` by the app); the smoke test's two card lines wait for a check that can open a window. The settings preview is a drawn mock (`crates/page-settings/src/notif.rs`), like UNotifPreview.
- **Undetermined:** whether gpui's layer surface on COSMIC hits the cosmic-comp disconnect the original avoids by skipping layer-shell there (`src/AppContext.cpp:510-521`); whether gpui keeps hover true during an external drag (decides how often the countdown closes a card mid-drag); whether a gpui PopUp window on X11 and Windows stays above other windows. None of these were run.

## Shell: tray, first run, updates, themes, languages, accessibility, settings files, diagnostics

Covers the tray, window lifetime and single instance, start at login, the first-run flow, updates and release notes, themes and window decoration, interface languages, accessibility, the settings file with export and import, and diagnostics with the activity log. The Developer pane and its smoke tests belong to another part. Original paths are relative to `unisic/`, kit paths to `unisic-kit/`, port paths to the worktree.

### Tray

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Tray icon (StatusNotifierItem) | src/AppContext.cpp:7391 | crates/unisic-shell/src/tray.rs:427, crates/unisic-shell/src/lib.rs:350 | done | manual: needs a tray host |
| Left click opens the window | src/AppContext.cpp:7442-7444 | crates/unisic-shell/src/tray.rs:195-197 | done | manual: needs a tray host |
| Menu: capture, recording, copy/upload/QR, Open Unisic, Quit, with separators | src/AppContext.cpp:7191-7221, src/AppContext.cpp:7286 | crates/unisic-shell/src/tray.rs:8-32, crates/unisic-shell/src/tray.rs:61, src/main.rs:1104-1107 (every row but the update entry has a handler) | done | `menu_layout_hides_disables_and_separates` (crates/unisic-shell/src/tray.rs:709), `every_tray_row_has_a_handler` (src/main.rs:1114) |
| Icons on menu rows, styled menu | src/AppContext.cpp:7157-7170, src/AppContext.cpp:7250-7278 | crates/unisic-shell/src/tray.rs:224, crates/unisic-shell/src/tray.rs:434-480 | done (each row's sym icon as 16 px PNG `icon-data` in the palette's window text, kdeglobals on Plasma, drawn again on a scheme flip; the stylesheet is the original's Windows-only branch) | `every_menu_entry_has_its_icon_in_the_scheme_ink` (crates/unisic-shell/src/tray.rs:519); manual: tray-only run on a private bus and virtual KWin, GetLayout gave icon-data on all 21 rows, inked #fcfcfc dark, light again after the flip |
| Rows that follow state: start/save replay, stop recording, re-capture | src/AppContext.cpp:7361-7367 | crates/unisic-shell/src/tray.rs:38-46 | done | `menu_follows_the_recording_and_the_screens` (crates/unisic-shell/src/tray.rs:539) |
| Capture monitor submenu with screen sizes | src/AppContext.cpp:7371-7383 | crates/unisic-shell/src/tray.rs:88-91 | done | `menu_follows_the_recording_and_the_screens` (crates/unisic-shell/src/tray.rs:539) |
| Update entry (Restart to update, Install update, Update available) | src/AppContext.cpp:7335-7348 | missing | missing | none |
| Hide menu entries (hiddenTrayItems), Open and Quit locked | src/Settings.h:841, qml/pages/SettingsPage.qml:429-440, qml/pages/SettingsPage.qml:4424-4432 | crates/unisic-shell/src/tray.rs:33, crates/page-settings/src/lib.rs:1687, crates/page-settings/src/lib.rs:3414-3419, crates/unisic-shell/src/lib.rs:437 | done | `menu_layout_hides_disables_and_separates` (crates/unisic-shell/src/tray.rs:520) |
| Custom tray icon: tiles, icons folder, add, reset | src/Settings.h:835, qml/pages/SettingsPage.qml:4247-4387, src/AppContext.cpp:7590 | crates/page-settings/src/lib.rs:442, crates/page-settings/src/lib.rs:1745, crates/page-settings/src/lib.rs:1807, crates/page-settings/src/lib.rs:2039-2051 | done | `a_tray_icon_is_copied_under_a_free_name_and_listed_by_its_stem` (crates/page-settings/src/lib.rs:3809) |
| Tray icon recoloured for a light or dark panel | src/AppContext.cpp:455-458, src/AppContext.cpp:7491, src/AppContext.cpp:7498 | crates/unisic-shell/src/lib.rs:319, crates/unisic-shell/src/lib.rs:385, crates/unisic-shell/src/tray.rs:613 | done (the portal's color-scheme SettingChanged redraws it, with or without a window) | `the_tray_picture_follows_the_path_and_the_scheme` (crates/unisic-shell/src/tray.rs:529); manual: tray-only run on a private bus, SettingChanged 1, 2, 1 gave IconPixmap ink #ececec, #2b2b2b, #ececec |
| Red dot on the tray icon while recording or buffering | src/AppContext.cpp:7562-7587 | crates/unisic-shell/src/tray.rs:52, crates/unisic-shell/src/tray.rs:635, crates/page-record/src/lib.rs:44 | done (gone, with do not disturb, when the file starts encoding; Stop stays) | `the_recording_dot_sits_in_the_bottom_right_corner` (crates/unisic-shell/src/tray.rs:543), `the_red_dot_goes_when_the_file_starts_encoding_and_stop_stays` (crates/unisic-shell/src/tray.rs:755) |
| Tooltip | src/AppContext.cpp:7441 | crates/unisic-shell/src/tray.rs:184-186 | done | none |
| Tray notifications (update found, a problem while the window is hidden), click opens the window | src/AppContext.cpp:220-226, src/AppContext.cpp:1111-1121, src/AppContext.cpp:7447 | crates/unisic-shell/src/notify.rs:105-143, src/main.rs:733-738 (the update one waits for the updater) | done | manual: fake notification server on a private bus got the problem as a dialog-warning message |
| Tray on Windows | src/AppContext.cpp:7391 (QSystemTrayIcon) | crates/unisic-shell/src/tray.rs:102-112 (stub off Linux) | missing | none |

### Window lifetime and single instance

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Close hides to the tray when one exists (minimizeToTrayOnClose) | qml/Main.qml:191-197, src/Settings.h:553 | src/main.rs:687-698, crates/page-settings/src/lib.rs:2585-2591 | done | manual: needs a tray host |
| Close refused while recording or converting, with a toast | qml/Main.qml:204-206 | src/main.rs:529-584, src/main.rs:606 (the compositor's close), src/main.rs:150 (the drawn one) | done | `a_close_hides_or_waits_and_ctrl_q_never_leaves_work_behind` (src/main.rs:865) |
| Open editors keep the app alive, last one closed quits | qml/Main.qml:207-208, qml/Main.qml:220-227 | src/main.rs:529-584, src/main.rs:779-796 (not while a recording runs; a window parked with Ctrl+W stays in the tray when the last editor closes, where Main.qml:220-227 quits unless close to tray is on) | done | `a_close_hides_or_waits_and_ctrl_q_never_leaves_work_behind` (src/main.rs:865) |
| Ctrl+W hides to the tray, minimises with no tray | qml/Main.qml:130-139, qml/Main.qml:159 | src/main.rs:289-295, src/main.rs:774 | done | manual: no synthetic keys on a desktop here; the action is the drawn close's path |
| Ctrl+Q quits, refused with a toast while recording or with editors open | qml/Main.qml:141-152, qml/Main.qml:160 | src/main.rs:296-299, src/main.rs:775 | done | `a_close_hides_or_waits_and_ctrl_q_never_leaves_work_behind` (src/main.rs:865) |
| Ctrl+/ shortcuts list | qml/Main.qml:158, qml/Main.qml:179-188, unisic-kit/qml/components/UShortcutsHelp.qml | crates/unisic-shell/src/dialogs.rs:25-44, crates/unisic-shell/src/dialogs.rs:388-460, src/main.rs:776 | done (opened over another dialog it waits: one dialog at a time here, the original stacks them) | manual: `UNISIC_GPUI_DIALOG=shortcuts` on a virtual KWin matches UShortcutsHelp |
| Ctrl+1 to Ctrl+7, Ctrl+comma, Ctrl+K | qml/Main.qml:168-176 | src/main.rs:675-685 | done | none |
| One instance per user, a second launch hands over its command | src/main.cpp:197, src/main.cpp:484, src/main.cpp:997 | crates/unisic-shell/src/instance.rs:1-4, crates/unisic-shell/src/instance.rs:132-200, src/main.rs:580-583 | done | `commands_cross_the_wire` (crates/unisic-shell/src/instance.rs:240) |
| --tray-only start | src/main.cpp:75, qml/Main.qml:787 | src/cli.rs:165, src/main.rs:656-669 | done | `launches_parse_as_the_original_reads_them` (src/cli.rs:192) |
| SIGINT, SIGTERM, SIGHUP quit cleanly | src/main.cpp:157-192 | crates/unisic-shell/src/instance.rs:194-213 | done | none |
| Quit reason written to the log | src/AppContext.cpp:1090-1094, src/main.cpp:179 | crates/unisic-log/src/lib.rs:315-330, crates/unisic-shell/src/instance.rs:213, crates/unisic-shell/src/tray.rs:264, src/main.rs:703-707 | done | manual: a virtual KWin run ended by SIGTERM wrote `reason=signal 15 (SIGTERM)` |
| Toast when a window fails to load | src/AppContext.cpp:1124-1129 | none | not applicable (no UI is loaded at run time; views are compiled) | none |

### Start at login

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Switch writes an XDG autostart entry with --tray-only | src/platform/DesktopShell.cpp:151, src/platform/DesktopShell.cpp:179, src/platform/DesktopShell.cpp:321 | crates/unisic-shell/src/autostart.rs:13-60, crates/unisic-shell/src/lib.rs:429-433, crates/page-settings/src/lib.rs:2592-2598 | done (the original's lines, `%` doubled, an AppImage's outer file in Exec) | `entry_quotes_the_path_and_starts_in_the_tray` (crates/unisic-shell/src/autostart.rs:90), `set_writes_and_removes_the_file` (crates/unisic-shell/src/autostart.rs:98) |
| Switch shows the file's state, not a setting | src/platform/DesktopShell.cpp:188-196 | crates/unisic-shell/src/store.rs:33-34, crates/unisic-shell/src/autostart.rs:38-40 | done | `set_writes_and_removes_the_file` (crates/unisic-shell/src/autostart.rs:98) |
| Stale Exec line rewritten at start, legacy entry migrated | src/platform/DesktopShell.cpp:199-225 | crates/unisic-shell/src/autostart.rs:62-76, crates/unisic-shell/src/lib.rs:336-343 | done (not on a dev run or another settings file; the legacy `org.unisic.Unisic.desktop` is the original's pre-rename name, which the port never wrote and leaves to the original) | `a_stale_exec_is_written_again_and_an_off_switch_stays_off` (crates/unisic-shell/src/autostart.rs:110); manual: tray-only run with a scratch XDG_CONFIG_HOME on a private bus, an entry naming /gone/unisic-gpui was written again with this binary |
| Flatpak: Background portal instead of a file | src/platform/DesktopShell.cpp:140, src/platform/DesktopShell.cpp:233-234 | crates/unisic-shell/src/autostart.rs:39-70 (with `FLATPAK_ID` set: RequestBackground with `autostart`, `commandline` and `reason`; `portalAutostartGranted` is the switch's state), crates/unisic-shell/src/lib.rs:493-536 (the answer, not the request, sets the switch; a refusal or cancel snaps it back with the original's two toasts) | done | `only_a_granted_autostart_in_the_portals_answer_counts` (crates/unisic-shell/src/autostart.rs:138); manual: needs a Flatpak build, which the port does not ship |
| Windows: HKCU Run key | src/platform/DesktopShell_win.cpp:204-216 | crates/unisic-shell/src/autostart.rs:45-53 (switch disabled) | missing | none |

### First run and Welcome

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Welcome on a fresh config, 500 ms after the window | qml/Main.qml:785-791 | crates/unisic-shell/src/dialogs.rs:114-131 | done | none |
| System check after Welcome or alone, only if a tool is missing, latched | qml/Main.qml:771-776, qml/Main.qml:792-793, qml/components/USystemCheck.qml:30 | crates/unisic-shell/src/dialogs.rs:126-127, crates/unisic-shell/src/dialogs.rs:136-158 | done | none |
| Neither on a tray-only start | qml/Main.qml:787 | crates/unisic-shell/src/dialogs.rs:123 | done | none |
| "Did not shut down properly" toast after a crash | qml/Main.qml:794-802 | crates/unisic-shell/src/dialogs.rs:136-145 | done | manual: a virtual KWin run killed with SIGSEGV left `last-crash.log`, the next start showed the toast and stored the key, the third start stayed quiet |
| Step 1: greeting | qml/components/UWelcome.qml:272-289 | crates/unisic-shell/src/welcome.rs:131-139 | done | none |
| Step 2: theme picker with community themes | qml/components/UWelcome.qml:65-76, qml/components/UWelcome.qml:331-335 | crates/unisic-shell/src/welcome.rs:154-161, crates/unisic-shell/src/dialogs.rs:291-300 (the folder's themes, read again when it changes) | done | `the_settings_hold_what_the_shell_changes` (crates/unisic-shell/src/store.rs:130) |
| Step 2: language picker | qml/components/UWelcome.qml:360-371 | crates/unisic-shell/src/welcome.rs:146 | partial (stored, nothing is translated) | `the_settings_hold_what_the_shell_changes` (crates/unisic-shell/src/store.rs:130) |
| Step 2: system window decoration switch | qml/components/UWelcome.qml:377-380 | crates/unisic-shell/src/welcome.rs:147-153, src/main.rs:307-311 | done (the main window follows it at once) | manual: needs the compositor |
| Step 3: save, copy, open editor | qml/components/UWelcome.qml:411-426 | crates/unisic-shell/src/welcome.rs:155-175 | done | `the_settings_hold_what_the_shell_changes` (crates/unisic-shell/src/store.rs:130) |
| Step 4: ask where to save, close to tray, start at login | qml/components/UWelcome.qml:457-472 | crates/unisic-shell/src/welcome.rs:176-208 | done | `the_settings_hold_what_the_shell_changes` (crates/unisic-shell/src/store.rs:130) |
| Step 5: capture card switch, style, corner, live preview | qml/components/UWelcome.qml:488-578 | crates/unisic-shell/src/welcome.rs:224-260, crates/page-settings/src/notif.rs:117-130 (the pane's preview as a view, handed over as `welcome::CardPreview`) | done | `the_welcome_tour_holds_the_same_card_preview_at_its_own_width` (crates/page-settings/src/lib.rs:4197), `the_settings_hold_what_the_shell_changes` (crates/unisic-shell/src/store.rs:130) |
| Step 6: global shortcut recorders, no-hotkeys and no-recording notes | qml/components/UWelcome.qml:597-675 | crates/unisic-shell/src/welcome.rs:226-268 | done | manual: needs real keyboard |
| Step 7: send-off naming the region key | qml/components/UWelcome.qml:696-716 | crates/unisic-shell/src/welcome.rs:269-280 | done | none |
| Skip setup, Back, Next, step dots, Left/Right/Enter/Escape | qml/components/UWelcome.qml:162-165, qml/components/UWelcome.qml:196-224, qml/components/UWelcome.qml:753-759 | crates/unisic-shell/src/welcome.rs:285-358, crates/unisic-shell/src/dialogs.rs:214-217 | done | manual: needs real keyboard |
| Reopen from Settings without consuming the latch | qml/pages/SettingsPage.qml:1654, qml/Main.qml:808-810 | crates/page-settings/src/lib.rs:2069, crates/unisic-shell/src/dialogs.rs:97-99 | done | none |

### Updates and release notes

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Automatic update check, startup and daily (autoCheckUpdates) | src/update/UpdateChecker.h:79-82, src/Settings.h:844 | crates/page-settings/src/lib.rs:2610-2616 | partial (switch stored, no updater reads it) | none |
| Update channel stable or beta | src/Settings.h:847 | crates/page-settings/src/lib.rs:2617-2623 | partial (stored, nothing reads it) | none |
| Check now | qml/pages/SettingsPage.qml:1510-1513, src/update/UpdateChecker.h:84 | crates/page-settings/src/lib.rs:2624-2630 | partial (drawn disabled) | none |
| Status line and "Version x is available" card | qml/pages/SettingsPage.qml:1517-1531 | missing | missing | none |
| AppImage self-update with size and sha256 check | src/update/UpdateChecker.h:13-15, src/update/UpdateChecker.h:85, src/update/UpdateChecker.h:201-204 | missing | missing | none |
| Package installs: staged update and bootstrap | src/update/UpdateChecker.h:16-21, src/update/StagedUpdate.cpp | missing | missing | none |
| Windows portable zip update | src/update/UpdateChecker.h:22-24, src/update/StagedUpdate_win.cpp | missing | missing | none |
| Install now through install.sh in a terminal | src/update/UpdateChecker.h:90-95, qml/pages/SettingsPage.qml:1550-1553 | missing | missing | none |
| "Install now?" prompt once per version | qml/components/UUpdatePrompt.qml:76-147, src/AppContext.cpp:227-233 | missing | missing | none |
| Restart into the update when idle, retry every minute | src/AppContext.cpp:245-262, src/AppContext.cpp:2869-2911 | missing | missing | none |
| Flatpak and AUR: pane explains updates come from the package | qml/pages/SettingsPage.qml:53-57, qml/pages/SettingsPage.qml:1565-1576 | missing | missing | none |
| Current version row opens the release notes | qml/pages/SettingsPage.qml:1430-1441 | crates/page-settings/src/lib.rs:584-601, crates/page-settings/src/lib.rs:2163 | done | `tab_then_enter_or_space_on_the_version_marks_the_notes_seen` (crates/page-settings/src/lib.rs:4139) |
| Header version chip opens the release notes | qml/Main.qml:333-376 | src/main.rs:119-137 (the crate version; click, Tab and Enter or Space; "What's new" tip with the build number and date given at build time as `UNISIC_BUILD_NUMBER` and `UNISIC_BUILD_DATE`, else "dev"), crates/unisic-shell/src/notes.rs:23-43 | done (no date from git on a local build: the original reads the HEAD commit's date) | `the_notes_stay_unseen_until_this_version_is_marked` (crates/unisic-shell/src/notes.rs:398); manual: virtual KWin, the chip reads 0.1.0 |
| Unseen release notes nudge ("See patch notes" beside the chip, three pulses) | qml/Main.qml:378-432, src/AppContext.h:573 | src/main.rs:137, src/main.rs:209-237, crates/unisic-shell/src/notes.rs:23-26 | done | `the_patch_hint_pulses_three_times_then_rests_readable` (src/main.rs:905), `the_notes_stay_unseen_until_this_version_is_marked` (crates/unisic-shell/src/notes.rs:398); manual: virtual KWin on a fresh config, the hint shows beside the chip |
| What's new dialog with this version's section | qml/components/UPatchNotes.qml:170-187, src/AppContext.cpp:902-919 | crates/unisic-shell/src/notes.rs:18-21, crates/unisic-shell/src/notes.rs:24, crates/unisic-shell/src/notes.rs:205 | done | `the_changelog_gives_one_version_in_one_language` (crates/unisic-shell/src/notes.rs:365), `notes_parse_into_sections_and_items` (crates/unisic-shell/src/notes.rs:375) |
| EN/PL switch, start in the interface language | qml/components/UPatchNotes.qml:211-246 | crates/unisic-shell/src/notes.rs:164-170, crates/unisic-shell/src/notes.rs:233-234 | done | `the_changelog_gives_one_version_in_one_language` (crates/unisic-shell/src/notes.rs:365) |
| Full release history link | qml/components/UPatchNotes.qml:447 | crates/unisic-shell/src/notes.rs:319 | done | none |
| Opening marks the notes seen (lastSeenVersion) | src/AppContext.cpp:956-961 | crates/unisic-shell/src/notes.rs:28-32 (one call for the chip, the hint and the Settings row) | done | `the_notes_stay_unseen_until_this_version_is_marked` (crates/unisic-shell/src/notes.rs:398) |

### Themes and window decoration

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Core themes Unisic, Dark, Light and derived tokens | unisic-kit/qml/Theme.qml:23-46 | crates/unisic-settings/src/themes.rs:118-145, crates/unisic-settings/src/themes.rs:155-186 | done | `expand_derives_what_a_theme_leaves_out` (crates/unisic-settings/src/themes.rs:379) |
| Theme picker, the whole app repaints at once | qml/pages/SettingsPage.qml:4166-4168 | crates/page-settings/src/lib.rs:3369, crates/page-settings/src/lib.rs:1865-1867, crates/unisic-kit/src/settings.rs:82-90 | done | `the_theme_setting_repaints_the_tokens_at_once` (crates/page-settings/src/lib.rs:3881) |
| System theme follows the desktop scheme and KDE colours | unisic-kit/qml/Theme.qml:143-159, unisic-kit/src/theme/ThemeController.cpp:208, unisic-kit/src/theme/ThemeController.cpp:390-410 | crates/unisic-settings/src/themes.rs:464-540 (kdeglobals on Plasma only, as kdeGlobalsColor), crates/unisic-kit/src/settings.rs:68-80, crates/unisic-shell/src/lib.rs:332-366 (a write of kdeglobals, a new scheme or accent, is read again at once) | done | `system_follows_the_desktop_scheme` (crates/unisic-settings/src/themes.rs:672), `the_watch_wakes_for_theme_files_the_folder_and_kdeglobals` (crates/unisic-settings/src/themes.rs:614); not tried with a real Plasma scheme change |
| Bundled Catppuccin Latte/Mocha, Dracula, Gruvbox, Nord | resources/themes/catppuccin-latte.json, unisic-kit/src/theme/ThemeController.cpp:103 | assets/themes/, crates/unisic-settings/src/themes.rs:194-200, crates/unisic-settings/src/themes.rs:278-298, crates/unisic-kit/src/settings.rs:37-43 (seeded once per file as editable files, recorded in `themesSeededFiles`; a deleted one stays gone, a deleted folder gets them all back) | done | `bundled_themes_are_seeded_once_and_each_expands` (crates/unisic-settings/src/themes.rs:573); manual: a virtual KWin run on a scratch config wrote the five files and the record |
| Community .json themes from the themes folder, validated | unisic-kit/src/theme/ThemeController.h:26-37, unisic-kit/src/theme/ThemeJson.h:63-118 | crates/unisic-settings/src/themes.rs:239-336 (ThemeJson's order and reasons, sorted by name) | done | `theme_files_are_validated` (crates/unisic-settings/src/themes.rs:652) |
| Rejected theme files listed in the Appearance pane | qml/pages/SettingsPage.qml:4191-4193 | crates/unisic-settings/src/themes.rs:312-336, crates/page-settings/src/lib.rs:1183, crates/page-settings/src/lib.rs:1240, crates/page-settings/src/lib.rs:3491 | done | `rejected_theme_files_are_listed_and_a_new_read_of_the_folder_reaches_the_page` (crates/page-settings/src/lib.rs:4008); manual: virtual KWin, `bad.json: missing required color "primary"` under Custom themes in the danger colour |
| Open themes folder, with a commented example in an empty one | unisic-kit/src/theme/ThemeController.cpp:243-283 | crates/unisic-settings/src/themes.rs:204-229, crates/unisic-settings/src/themes.rs:300-309, crates/page-settings/src/lib.rs:2119-2130 | done | `the_folder_opens_with_an_example_only_when_it_has_no_theme` (crates/unisic-settings/src/themes.rs:599) |
| Theme files reload live while edited, Reload button | unisic-kit/src/theme/ThemeController.cpp:286-325, qml/pages/SettingsPage.qml:4186 | crates/unisic-settings/src/themes.rs:338-457 (inotify on the folder, and on its parent for a folder made again), crates/unisic-shell/src/lib.rs:332-366 (150 ms for an editor's burst), crates/unisic-kit/src/settings.rs:82-95, crates/page-settings/src/lib.rs:2105, crates/page-settings/src/lib.rs:2332-2335 | done (off Linux the Reload button only) | `the_watch_wakes_for_theme_files_the_folder_and_kdeglobals` (crates/unisic-settings/src/themes.rs:614); manual: virtual KWin on a scratch config, the active theme's `bg` edited 4 s in, the window went from #100E2C to #7A1020 with no restart |
| A theme whose file is gone falls back to Unisic | unisic-kit/qml/Theme.qml:191 | crates/unisic-settings/src/themes.rs:343-351 | done | `nine_themes_and_each_expands` (crates/unisic-settings/src/themes.rs:367) |
| Theme overrides for thumb, media, release-note, recording, capture-mode colours | unisic-kit/qml/Theme.qml:75-93 | crates/unisic-settings/src/themes.rs:17-61, crates/unisic-settings/src/themes.rs:174-192, crates/unisic-kit/src/theme.rs:160-170, crates/unisic-kit/src/theme.rs:259-277 | done | `expand_derives_what_a_theme_leaves_out` (crates/unisic-settings/src/themes.rs:687), `theme_files_are_validated` (crates/unisic-settings/src/themes.rs:707), `tokens_follow_the_theme_in_use` (crates/unisic-kit/src/theme.rs:372) |
| Theme `swatches` override (the editor's seven colours) | unisic-kit/qml/Theme.qml:90-91, qml/components/ToolPropsBar.qml:768-805 | crates/unisic-settings/src/themes.rs:79, crates/unisic-settings/src/themes.rs:202-203, crates/unisic-settings/src/themes.rs:314-317, crates/unisic-kit/src/theme.rs:86-95, crates/unisic-tools/src/props.rs:496-546 | partial (the colour popup shows the swatches that fit its 240 px, the original widens it for a longer list) | `a_theme_may_give_its_own_swatches` (crates/unisic-settings/src/themes.rs:661), `tokens_follow_the_theme_in_use` (crates/unisic-kit/src/theme.rs:385) |
| Use system window decoration | src/Settings.h:828, qml/pages/SettingsPage.qml:4211 | crates/page-settings/src/lib.rs:3386-3392, src/main.rs:307-311, src/main.rs:633-648 | done (server decorations through gpui's request_decorations, the drawn window buttons, drag and resize edges off; the header stays, as in Main.qml; a change while the window is open goes to the compositor as an xdg-decoration mode, without the original's KWin re-map) | manual: needs the compositor (verified at start under virtual KWin; the change while open is not checked) |

### Languages

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Language picker: System plus 8 languages | src/Settings.h:825, qml/pages/SettingsPage.qml:1395-1396 | crates/page-settings/src/lib.rs:2584, crates/unisic-shell/src/store.rs:22 | partial (stored, only the release notes read it) | `the_settings_hold_what_the_shell_changes` (crates/unisic-shell/src/store.rs:130) |
| Translated interface: de, en, es, fr, it, pl, ru, zh_CN | i18n/unisic_de.ts, src/AppContext.cpp:1063-1070 | missing (every string is an English literal) | missing | none |
| System language resolved, Qt dialog strings for the locale | src/AppContext.cpp:1023-1044, src/AppContext.cpp:1071-1079 | missing | missing | none |
| Live retranslation including the tray menu | src/AppContext.cpp:1081-1087 | missing | missing | none |

### Accessibility

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Roles and names on controls for screen readers | unisic-kit/qml/components/UButton.qml:106-114, unisic-kit/qml/components/SidebarItem.qml:63-70 | crates/unisic-kit/src/kit.rs (button, switch, chips, tiles; the rail as ListItem with its selected state; the "?" badge as a button named "More about ..."), crates/unisic-shell/src/welcome.rs:111 (AccessKit through the gpui fork) | done | `every_dialog_has_a_name_and_the_tour_says_where_it_is` (crates/unisic-shell/src/dialogs.rs:491); not heard with a screen reader |
| Dialog identity and "Setup step x of y" for Welcome, System check, Activity log, What's new | qml/components/UWelcome.qml:40-49, qml/components/USystemCheck.qml:70-71, qml/components/ULogViewer.qml:79-80, qml/components/UPatchNotes.qml:143-144 | crates/unisic-shell/src/dialogs.rs:303-309, crates/unisic-shell/src/dialogs.rs:322-334 (the Ctrl+/ list is named too) | done | `every_dialog_has_a_name_and_the_tour_says_where_it_is` (crates/unisic-shell/src/dialogs.rs:491) |
| Tab moves focus through buttons and switches | unisic-kit/qml/components/UButton.qml:101, unisic-kit/qml/components/UButton.qml:114 | crates/unisic-kit/src/anim.rs:203-227 (`tab_stop`: a stop while enabled, Enter and Space press, a press takes no focus but leaves a text field), crates/unisic-kit/src/kit.rs (every kit control and tile), src/main.rs:311-316 (Tab and Shift+Tab walk the window), crates/unisic-shell/src/dialogs.rs:260-262 (a dialog keeps Tab inside, as a modal Popup) | done | `tab_reaches_buttons_and_switches_but_not_a_disabled_one` (crates/unisic-kit/src/kit.rs:1730); manual: virtual KWin, focus moved 1 to 27 stops on Capture and Settings, the ring walked the window buttons, rail, header buttons, tiles, links and switches in order |
| Focus ring | unisic-kit/qml/Theme.qml:270-271, unisic-kit/qml/components/UFocusRing.qml | crates/unisic-kit/src/anim.rs:229-232 (2 px accent, faded in animFast, each control's inset and radius from its QML UFocusRing) | done | manual: virtual KWin screenshots of the ring on a header button (outset 4), a source tile, an action tile, a switch (on its edge), the rail and the Settings nav |

### Settings files

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Settings file load, delayed write, write on quit | src/Settings.h:235-237 | crates/unisic-settings/src/lib.rs:18-24, crates/unisic-kit/src/settings.rs:26-60 | done | `every_setting_survives_a_reopen` (crates/unisic-settings/src/tests.rs:60) |
| Unreadable file kept aside, unwritable folder reported | none | crates/unisic-settings/src/lib.rs:21-24, crates/page-settings/src/lib.rs:2230-2261 | not applicable (port-only addition) | `a_corrupt_file_is_kept_aside_and_reported` (crates/unisic-settings/src/tests.rs:111) |
| Export settings (header button, file dialog) | src/AppContext.cpp:6395, src/AppContext.cpp:6504, qml/pages/SettingsPage.qml:1076 | crates/page-settings/src/lib.rs:800-816, crates/unisic-settings/src/lib.rs:367-387 (the upload servers too, the top one named as `activeDestination`) | done | `import_and_export_round_trip_and_report` (crates/page-settings/src/lib.rs:4443), `export_carries_defaults_and_import_takes_them_back` (crates/unisic-settings/src/tests.rs:168) |
| Import settings, external action switched off when changed | src/AppContext.cpp:6410, src/AppContext.cpp:6557-6610, qml/pages/SettingsPage.qml:1069 | crates/page-settings/src/lib.rs:916-945, crates/unisic-settings/src/lib.rs:389-430, crates/unisic-upload/src/lib.rs:477-489 (the file's servers replace the list, the named one on top, built-ins kept) | done | `import_and_export_round_trip_and_report` (crates/page-settings/src/lib.rs:4443), `a_settings_import_replaces_the_servers` (crates/unisic-upload/src/tests.rs:142) |
| Old exports: QSettings keys, general/ group, video/quality | src/AppContext.cpp:6557-6597 | crates/unisic-settings/src/lib.rs:390-416 | done | `import_reads_the_originals_file_and_its_old_keys` (crates/unisic-settings/src/tests.rs:174) |
| Export file owner-only (0600), no truncated file left | src/AppContext.cpp:6540-6549 | crates/unisic-settings/src/lib.rs:452-473 | done | none |
| --export-settings and --import-settings without the UI | src/main.cpp:72-73, src/main.cpp:877-883 | src/main.rs:722, crates/unisic-upload/src/lib.rs:520-556 | done | `settings_cli_answers_before_any_store_is_touched` (crates/unisic-upload/src/tests.rs:151) |

### Diagnostics and activity log

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| System check dialog: tool rows, docs link, Got it | qml/components/USystemCheck.qml:71-180, src/AppContext.cpp:2709-2760 | crates/unisic-shell/src/dialogs.rs:268-343 | done | `report_names_what_is_missing` (crates/unisic-shell/src/dialogs.rs:350) |
| System check Copy diagnostics with a toast | qml/components/USystemCheck.qml:174-177 | crates/unisic-shell/src/dialogs.rs:543-546 | done | none (the toast sits below the dialog, as the original's toast sits below its popup; not clicked: no input reaches the virtual KWin) |
| Run system check from Settings | qml/pages/SettingsPage.qml:1641 | crates/page-settings/src/lib.rs:2068 | done | none |
| Copy diagnostics: build, desktop, capabilities, tools, log state | qml/pages/SettingsPage.qml:1667, src/AppContext.cpp:2544-2636 | crates/unisic-shell/src/dialogs.rs:100-200 (version and build, app id and settings file, KWin on the bus, the capabilities the Developer pane probes, the hotkey backend, ffmpeg's version line, Tesseract packs and osd, [Log]), crates/unisic-shell/src/dialogs.rs:296-358 (the probes, moved here from the Developer pane) | partial (no Qt line, which has no counterpart; no "Force blur" line, the port has no KWin blur rule; no "Screenshot cursor" or "Cursor metadata" line, whose probes belong to the capture and recording crates; the build date only from `UNISIC_BUILD_DATE`) | `report_names_what_is_missing` (crates/unisic-shell/src/dialogs.rs:648) |
| Activity log: 500-line ring, 2 MB file, rotation, redaction | src/diag/DiagLog.h:23-62 | crates/unisic-log/src/lib.rs:23-25, crates/unisic-log/src/lib.rs:97-115, crates/unisic-log/src/lib.rs:120, crates/unisic-shell/src/lib.rs:346 | done | `secrets_and_the_home_folder_are_taken_out` (crates/unisic-log/src/lib.rs:271), `the_ring_keeps_the_newest_lines_and_counts_repeats` (crates/unisic-log/src/lib.rs:289), `the_file_takes_earlier_lines_rotates_and_stays_under_its_cap` (crates/unisic-log/src/lib.rs:312) |
| Log viewer: filter, warnings only, count, live or paused, copy shown, show file, close | qml/components/ULogViewer.qml:80-227, qml/pages/SettingsPage.qml:1685-1686 | crates/unisic-shell/src/logview.rs:106-192, crates/page-settings/src/lib.rs:2077 | done | `the_filter_keeps_matching_lines_and_problems` (crates/unisic-shell/src/logview.rs:247) |
| Copy with log | qml/pages/SettingsPage.qml:1691-1692, src/AppContext.cpp:2641-2650 | crates/page-settings/src/lib.rs:2078-2081, crates/unisic-shell/src/logview.rs:33-39 | done | none |
| Show log file in the file manager | src/AppContext.cpp:2687, qml/pages/SettingsPage.qml:1698 | crates/unisic-shell/src/logview.rs:38-43, crates/page-settings/src/lib.rs:2082 | done | none |
| Crash handler writing a report on SIGSEGV/SIGABRT/SIGBUS | src/diag/CrashHandler.h:20-27, src/diag/CrashHandler_win.cpp | crates/unisic-log/src/crash.rs:26-147 (to stderr, the log and `last-crash.log`, then the signal again for a core), crates/unisic-log/src/lib.rs:232-273 (a panic that unwinds out of `main` writes the same block) | partial (Linux only: CrashHandler_win.cpp waits with the rest of Windows) | `the_previous_run_is_told_by_its_crash_report_or_its_last_line` (crates/unisic-log/src/lib.rs:450), manual: a virtual KWin run killed with SIGSEGV wrote the report with its frames |
| Previous run outcome (clean, crashed, killed) in diagnostics | src/AppContext.cpp:2631-2636, src/AppContext.cpp:2670-2681, src/diag/DiagLog.h:76-85 | crates/unisic-log/src/lib.rs:268-298, crates/unisic-shell/src/dialogs.rs:88-95 | done | `the_previous_run_is_told_by_its_crash_report_or_its_last_line` (crates/unisic-log/src/lib.rs:450), `report_names_what_is_missing` (crates/unisic-shell/src/dialogs.rs:367) |
| A problem toast goes out as a system notification while the window is hidden | src/AppContext.cpp:1096-1121 | crates/unisic-kit/src/feedback.rs:20-41, crates/unisic-shell/src/notify.rs:105-143 | done | manual: fake notification server on a private bus got the problem as a dialog-warning message |
| Statistics group (captures today, month, year, total) | qml/pages/SettingsPage.qml:1598-1614 | crates/page-settings/src/lib.rs:2633 (comment: not in this build) | missing | none |

### Notes

- **Updater (missing, L):** auto check, channel, Check now, AppImage swap, staged package update with bootstrap, Windows zip, install.sh in a terminal, the prompt, idle restart, tray entry and the Flatpak/AUR hint. Needs a user decision on whether the port ships its own update channel (GitHub release assets for the gpui build) before any of it is worth porting. The Updates pane today shows a working-looking switch and channel combo that do nothing.
- **Translations (missing, L):** every string is an English literal. Needs a string catalogue (fluent or gettext), a decision on whether to reuse the original's `.ts` files, and live retranslation of views and the tray menu. The picker already stores `uiLanguage`.
- **Crash handler and previous-run report (done on Linux):** `crates/unisic-log/src/crash.rs` is the signal-safe handler; a panic on the main thread that unwinds out of `main` (`unisic_log::PanicGuard`) leaves the same block, since a Rust crash is more often a panic than a signal. As in the original the crash file stays for the user to attach, so every later start reads it again and only the key keeps the toast to once per crash. Windows (CrashHandler_win.cpp) waits with the rest of Windows.
- **Header version chip (done):** the crate version, a tab stop, the release notes on a click and the "See patch notes" nudge while `lastSeenVersion` is older. The build number and date come from `UNISIC_BUILD_NUMBER` and `UNISIC_BUILD_DATE` at build time; a local build has no date (the original reads the HEAD commit's).
- **Close while recording and the window keys (done):** `src/main.rs` `leave` decides a close and Ctrl+Q as Main.qml does; the compositor's close goes through `on_window_should_close`. Ctrl+/ opens the list as a shell dialog.
- **Tray and autostart on Windows (missing, M):** Shell_NotifyIcon and the HKCU Run key; depends on the port targeting Windows at all.
- **Autostart upkeep:** the stale Exec is rewritten at start (done); the Flatpak Background portal (missing, M) is worth it only if the port ships as a Flatpak, since `$XDG_CONFIG_HOME` inside a sandbox is not the host's.
- **Themes:** the bundled five are seeded as files, the folder and Plasma's kdeglobals are watched (inotify, Linux only), rejected files are listed and an empty folder gets the commented example; a theme file can set every colour key the original reads. Left: `swatches`, which needs the editor's stroke colours read at run time (editor part).
- **Export and import of upload destinations (done):** the export holds the servers and their secrets, written owner-only; the import replaces the list. The batch modes moved to `unisic-upload`, the crate that sees both stores.
- **Diagnostics text (partial):** the original's sections and lines, but for the Qt line, the KWin blur rule, and the screenshot cursor and cursor metadata probes, which wait for the capture and recording crates to offer them. The System check copy button toasts.
- **Settings write delay:** the port writes 500 ms after the last change (`crates/unisic-kit/src/settings.rs:27`), the original 800 ms (`src/Settings.h:236`); not user-visible, listed as done.
- **Statistics (missing, S to M):** needs a capture counter (`unisic.stats`) in the save path first.
- **Undetermined:** whether the original's tray-only start also opens the window when no tray host appears (the port does after 30 s, `src/main.rs:741-749`); whether gpui's AccessKit names a kit button from its text child (no explicit label at `crates/unisic-kit/src/kit.rs:266`); the original has no reduced-motion setting, so none is listed; the log file is opened 0600, as the original's.

## Developer pane and smoke tests

The original's Settings > Developer pane (dev builds only), its F8 smoke test, the runtime tool report and every `devTest*` action, against the port's Developer pane (`crates/page-settings/src/dev.rs`, `DEVELOPER` in `crates/page-settings/src/lib.rs`). Original paths are relative to `unisic/`, port paths to the worktree. A dev action row is `done` when the port's button runs an equivalent check, `partial` when the button is drawn but disabled or runs a weaker check, `missing` when the port has no button. The Test column names a port test of the same behaviour even when the button is disabled.

### Pane and smoke test runner

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Developer tab exists only in a dev build | qml/pages/SettingsPage.qml:5008-5016 | crates/page-settings/src/lib.rs:52-53, crates/page-settings/src/dev.rs:11 | done | none |
| Pane note ("Dev build. Compositor capabilities…") | qml/pages/SettingsPage.qml:5047 | crates/page-settings/src/lib.rs:3427 | done | none |
| Capability row: Native notifications | qml/pages/SettingsPage.qml:5052, src/AppContext.cpp:2521 | crates/page-settings/src/lib.rs:3428, crates/page-settings/src/dev.rs:23 | done | manual: needs a notification server |
| Capability row: Custom card (layer-shell) | qml/pages/SettingsPage.qml:5059, src/AppContext.cpp:3464, src/AppContext.cpp:3437 | crates/page-settings/src/lib.rs:3429, crates/page-settings/src/dev.rs:19 | partial (layer-shell only; the original also counts its notification helper) | manual: needs the compositor |
| Capability row: Recording border | qml/pages/SettingsPage.qml:5066, src/AppContext.cpp:3592 | crates/page-settings/src/lib.rs:3430, crates/page-settings/src/dev.rs:20-21 | done | manual: needs the compositor |
| Capability row: KWin native recording | qml/pages/SettingsPage.qml:5073, src/AppContext.cpp:1281 | crates/page-settings/src/lib.rs:3431, crates/page-settings/src/dev.rs:26-27 | partial (sees the global offered, not whether KWin grants it) | manual: needs the compositor |
| Capability row: ScreenCast portal | qml/pages/SettingsPage.qml:5080, src/AppContext.cpp:725 | crates/page-settings/src/lib.rs:3432, crates/page-settings/src/dev.rs:28, crates/unisic-shell/src/dialogs.rs:166 | done | manual: needs the portal |
| Capability row: Direct screen capture | qml/pages/SettingsPage.qml:5087, src/AppContext.cpp:709 | crates/page-settings/src/lib.rs:3462-3466, crates/page-settings/src/dev.rs:37-38 | partial (true on an X11 session; Windows has no DXGI frame source) | none |
| Capability row: Video preview | qml/pages/SettingsPage.qml:5094, src/AppContext.cpp:3607 | crates/page-settings/src/lib.rs:3439, crates/page-settings/src/dev.rs:37-39 | partial (always "-", though the trim window has an ffmpeg preview, crates/page-record/src/trim.rs:25) | none |
| "Run full smoke test (F8)" button | qml/pages/SettingsPage.qml:5103-5107, src/diag/SmokeTests.cpp:6801 | crates/page-settings/src/lib.rs:3819, crates/page-settings/src/dev.rs:298-442, crates/page-settings/src/dev.rs:835-869 | partial (the original's 140 steps in its order, one at a time, each line logged as it comes, a second press ignored while one runs, the cleanup and the tally last; 34 steps are checked here and 11 are skipped with the reason (updater, QML pages, statistics, translations); the 95 that capture, record, open windows or go to the network ask a probe the app registers in `Probes`, and no build registers one yet, so they print "SKIP (needs the app)") | `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:883), `a_run_logs_every_step_in_order_and_hands_the_clipboard_back` (crates/page-settings/src/dev.rs:913) |
| F8 runs the smoke test (dev build, fixed key) | src/AppContext.cpp:6917-6919, src/AppContext.cpp:7052-7053 | src/main.rs:599-602, crates/unisic-shell/src/hotkeys.rs:475-485, src/cli.rs:172, src/main.rs:881 | partial (a global F8 through KGlobalAccel and `--hotkey smoke-test`; on the portal and X11 backends F8 works only in the main window) | `launches_parse_as_the_original_reads_them` (src/cli.rs:227-228) |
| "Copy log" button (shown once a log exists) | qml/pages/SettingsPage.qml:5109-5113 | crates/page-settings/src/lib.rs:3465-3470 | done | none |
| Scrolling monospace log of the last run | qml/pages/SettingsPage.qml:5116-5143 | crates/page-settings/src/lib.rs:3472-3486, crates/page-settings/src/dev.rs:304 | done | none |
| Clipboard saved before the run, put back after, Klipper warning in the log | src/diag/SmokeTests.cpp:6817-6822, src/diag/SmokeTests.cpp:8092 | crates/page-settings/src/dev.rs:784-831, crates/page-settings/src/dev.rs:846-848 | done (kept up to 16 MB, put back through the same backends the captures copy with, the Klipper note in the log) | `a_run_logs_every_step_in_order_and_hands_the_clipboard_back` (crates/page-settings/src/dev.rs:913) |
| "Run a single action" list and its note | qml/pages/SettingsPage.qml:5154-5165 | crates/page-settings/src/lib.rs:3555, crates/page-settings/src/dev.rs:36-189 | done (all 152 live buttons in the original's order; those without a port check are drawn disabled and have their own rows below) | manual: compared label by label with qml/pages/SettingsPage.qml:5166-5318 |

### Runtime tools and probes

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Required tool groups: ffmpeg/ffprobe, wl-clipboard, curl, zip, grim, PipeWire tools | src/diag/RuntimeTools.cpp:3-14 | crates/unisic-shell/src/dialogs.rs:22-29 | done | `report_names_what_is_missing` (crates/unisic-shell/src/dialogs.rs:350) |
| Qt Multimedia row in the dependency report | src/diag/RuntimeTools.cpp:16, src/AppContext.cpp:2730-2745 | crates/unisic-shell/src/dialogs.rs:21 (left out on purpose) | not applicable (no Qt in the port; its preview decodes with ffmpeg) | none |
| OCR language pack row | src/AppContext.cpp:2742 | crates/unisic-shell/src/dialogs.rs:46 | done | none |
| OCR auto-language (osd) row, only with a pack | src/AppContext.cpp:2747 | crates/unisic-shell/src/dialogs.rs:53 | done | none |
| Windows tool list (ffmpeg/ffprobe and curl only, no video row) | src/diag/RuntimeTools_win.cpp:8-19 | crates/unisic-shell/src/dialogs.rs:47-60 (a list per OS, `.exe` looked up on Windows; no video row on any OS) | done | `report_names_what_is_missing` (crates/unisic-shell/src/dialogs.rs:651, Linux list only) |
| Diagnostics text: [Desktop], [Capabilities], [External tools], [Log] | src/AppContext.cpp:2544-2640 | crates/unisic-shell/src/dialogs.rs:100-192 | done | `report_names_what_is_missing` (crates/unisic-shell/src/dialogs.rs:644) |
| screenshotBackend: the backend in use, shown on the Capture page | src/AppContext.cpp:2754, qml/pages/CapturePage.qml:712 | crates/page-capture/src/lib.rs:996-1040, crates/unisic-capture/src/lib.rs:82 (`next_backend`), crates/unisic-capture/src/linux/mod.rs:99-118 | done | `the_status_line_names_the_first_backend_and_whether_it_draws_the_pointer` (crates/unisic-capture/src/linux/mod.rs:288) |
| checkOcrEngines: probe the engines when the OCR row opens | src/AppContext.cpp:742, qml/pages/SettingsPage.qml:2103 | crates/unisic-ocr/src/lib.rs (`effective_engine`), crates/page-settings/src/lib.rs (`ocr_engine`) | partial (PaddleOCR and Tesseract are probed and the stored `ocrEngine` is read; no Windows OCR, Windows is out of scope) | `missing_runtime_means_tesseract` (crates/unisic-ocr/tests/e2e.rs), `the_ocr_rows_follow_the_engine_that_runs` |
| audioApplicationNodes (pw-dump, synchronous) | src/AppContext.cpp:806 | crates/page-settings/src/audio.rs:40, crates/page-settings/src/audio.rs:76, crates/unisic-record/src/audio.rs:117 | done | `microphones_and_applications_come_out_of_a_dump` (crates/page-settings/src/audio.rs:143) |
| audioInputDevices (pw-dump, synchronous) | src/AppContext.cpp:829 | crates/page-settings/src/audio.rs:95, crates/unisic-record/src/audio.rs:129 | done | `microphones_and_applications_come_out_of_a_dump` (crates/page-settings/src/audio.rs:143) |

### Dev actions: capture and overlay

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Capture fullscreen | qml/pages/SettingsPage.qml:5166, src/AppContext.cpp:1446 | crates/page-settings/src/dev.rs:83, crates/page-capture/src/lib.rs:378-379 | done | manual: needs the compositor |
| Capture region | qml/pages/SettingsPage.qml:5167, src/AppContext.cpp:1492 | crates/page-settings/src/dev.rs:84, crates/page-capture/src/lib.rs:387 | done | `drag_in_any_direction_gives_the_same_rectangle` (crates/page-capture/src/selection.rs:192), `a_region_is_cropped_in_the_screens_logical_pixels` (crates/page-capture/src/lib.rs:1133) |
| Capture window | qml/pages/SettingsPage.qml:5168, src/AppContext.cpp:1806 | crates/page-settings/src/dev.rs:85, crates/page-capture/src/lib.rs:380 | done | manual: needs the compositor |
| Capture screen at cursor | qml/pages/SettingsPage.qml:5169, src/AppContext.cpp:1640 | crates/page-settings/src/dev.rs:86, crates/page-capture/src/lib.rs:381 | done | manual: needs the compositor |
| Capture first monitor by name | qml/pages/SettingsPage.qml:5170, src/AppContext.cpp:1645 | crates/page-settings/src/dev.rs:87, crates/page-capture/src/lib.rs:383-386 | partial (no name is passed: without a tray pick it shoots the screen at the cursor) | `one_screen_is_cut_from_the_workspace` (crates/unisic-capture/src/linux/mod.rs:304) |
| Re-capture last region | qml/pages/SettingsPage.qml:5171, src/AppContext.cpp:1706 | crates/page-settings/src/dev.rs:88, crates/page-capture/src/lib.rs:388 | done | none |
| Tool shortcuts (overlay): opens a region capture | qml/pages/SettingsPage.qml:5197, src/AppContext.cpp:1492 | crates/page-settings/src/dev.rs:114 | done | none |
| OCR region | qml/pages/SettingsPage.qml:5235, src/AppContext.cpp:1785 | crates/page-settings/src/dev.rs:107, src/main.rs:1104-1107 (the action is among those the shell runs) | done | `reads_rendered_text` (crates/unisic-ocr/tests/e2e.rs:61, skips without the runtime) |
| Capture delay (1.1 s, passes at 1 s or more) | qml/pages/SettingsPage.qml:5244, src/diag/SmokeTests.cpp:760 | crates/page-settings/src/dev.rs:159 | partial (drawn, disabled) | none |
| Do not disturb while capturing | qml/pages/SettingsPage.qml:5265, src/diag/SmokeTests.cpp:1259 | crates/page-settings/src/dev.rs:135, crates/page-settings/src/dev.rs:231, crates/unisic-shell/src/notify.rs:192 | done | manual: needs a KDE notification server |
| Hide while capturing | qml/pages/SettingsPage.qml:5266, src/diag/SmokeTests.cpp:1276 | crates/page-settings/src/dev.rs:181 | partial (drawn, disabled) | none |
| Capture page layout (tiles inside, Recent in whole rows) | qml/pages/SettingsPage.qml:5194, src/diag/SmokeTests.cpp:5005 | crates/page-settings/src/dev.rs:111 | partial (drawn, disabled) | `recent_grid_follows_gridview` (crates/unisic-kit/src/kit.rs:1651) |
| Scrolling stitch (byte-exact, floating bar once) | qml/pages/SettingsPage.qml:5271, src/diag/SmokeTests.cpp:8277 | crates/page-settings/src/dev.rs:186 | partial (drawn, disabled) | `scroll_down_is_byte_exact` (crates/unisic-capture/src/stitch.rs:949) |
| Scrolling hand-off (one callback, guard released) | qml/pages/SettingsPage.qml:5272, src/diag/SmokeTests.cpp:8270 | crates/page-settings/src/dev.rs:187 | partial (drawn, disabled) | none |
| Screenshot cursor capability | qml/pages/SettingsPage.qml:5286, src/diag/SmokeTests.cpp:1930 | crates/page-settings/src/dev.rs:156 | partial (drawn, disabled) | none |
| Pixel loupe (hover, scroll 5-16, C copies hex) | qml/pages/SettingsPage.qml:5294, src/diag/SmokeTests.cpp:2652 | crates/page-settings/src/dev.rs:164 | partial (drawn, disabled) | none |
| Capture on release | qml/pages/SettingsPage.qml:5295, src/diag/SmokeTests.cpp:2090 | crates/page-settings/src/dev.rs:165 | partial (drawn, disabled) | none |
| Overlay mode badge | qml/pages/SettingsPage.qml:5296, src/diag/SmokeTests.cpp:2132 | crates/page-settings/src/dev.rs:166 | partial (drawn, disabled) | none |
| Overlay preview (modes, toolbar positions, icon sizes) | qml/pages/SettingsPage.qml:5297, src/diag/SmokeTests.cpp:2303 | crates/page-settings/src/dev.rs:167 | partial (drawn, disabled) | `the_mock_toolbar_sits_where_the_setting_says` (crates/page-settings/src/previews.rs:388) |
| Active window geometry (raw KWin answer) | qml/pages/SettingsPage.qml:5313, src/diag/SmokeTests.cpp:3304 | crates/page-settings/src/dev.rs:183 | partial (drawn, disabled) | none |
| Filename + save routing (next file name) | qml/pages/SettingsPage.qml:5311, src/diag/SmokeTests.cpp:3222 | crates/page-settings/src/dev.rs:181 | partial (drawn, disabled) | `a_template_becomes_a_safe_file_name` (crates/unisic-settings/src/filename.rs:182), `auto_save_follows_the_options_and_never_overwrites` (crates/unisic-after/src/save.rs:392) |
| Save-as dialog | qml/pages/SettingsPage.qml:5312, src/diag/SmokeTests.cpp:3201 | crates/page-settings/src/dev.rs:182 | partial (drawn, disabled) | manual: needs a file dialog |

### Dev actions: recording

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Rec GIF (screen) | qml/pages/SettingsPage.qml:5172, src/AppContext.cpp:1854 | crates/page-settings/src/dev.rs:46, src/main.rs:1104-1107 (the action is among those the shell runs) | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976, skips without ffmpeg) |
| Rec GIF (region) | qml/pages/SettingsPage.qml:5173, src/AppContext.cpp:1841 | crates/page-settings/src/dev.rs:47, src/main.rs:1104-1107 (the action is among those the shell runs) | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Rec MP4 (screen) | qml/pages/SettingsPage.qml:5174, src/AppContext.cpp:1870 | crates/page-settings/src/dev.rs:48, src/main.rs:1104-1107 (the action is among those the shell runs) | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Rec MP4 (region) | qml/pages/SettingsPage.qml:5175, src/AppContext.cpp:1880 | crates/page-settings/src/dev.rs:49, src/main.rs:1104-1107 (the action is among those the shell runs) | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Rec MP4 (window) | qml/pages/SettingsPage.qml:5176, src/AppContext.cpp:1893 | crates/page-settings/src/dev.rs:50, src/main.rs:1104-1107 (the action is among those the shell runs) | done | manual: needs the portal |
| Stop recording | qml/pages/SettingsPage.qml:5177, src/AppContext.cpp:1972 | crates/page-settings/src/dev.rs:51, src/main.rs:1104-1107 (the action is among those the shell runs) | done | `records_pauses_limits_aborts_and_cleans_up` (crates/unisic-record/src/lib.rs:976) |
| Record border (4 s around a centred region) | qml/pages/SettingsPage.qml:5178, src/diag/SmokeTests.cpp:5245 | crates/page-settings/src/dev.rs:95 | partial (drawn, disabled) | manual: needs the compositor |
| KWin native record probe (one output stream) | qml/pages/SettingsPage.qml:5179, src/diag/SmokeTests.cpp:5218 | crates/page-settings/src/dev.rs:96 | partial (drawn, disabled) | manual: needs the compositor |
| X11 record grab (one XShm/DXGI frame) | qml/pages/SettingsPage.qml:5180, src/diag/SmokeTests.cpp:6785 | crates/page-settings/src/dev.rs:97 | partial (drawn, disabled; the grabber is `unisic_record::x11::Grab`, the button is not wired) | none |
| Record page mode round-trip | qml/pages/SettingsPage.qml:5210, src/diag/SmokeTests.cpp:6605 | crates/page-settings/src/dev.rs:127 | partial (drawn, disabled) | none |
| Copy recording file (file, path text, GTK list) | qml/pages/SettingsPage.qml:5213, src/diag/SmokeTests.cpp:5126 | crates/page-settings/src/dev.rs:130 | partial (drawn, disabled) | `file_uri_escapes_what_a_uri_list_cannot_carry` (crates/unisic-after/src/clipboard.rs:237) |
| Keystroke badge (chord, repeat, paint, expiry, input access) | qml/pages/SettingsPage.qml:5241, src/diag/SmokeTests.cpp:730 | crates/page-settings/src/dev.rs:156 | partial (drawn, disabled) | `chords_repeat_fade_and_fall_back_to_held_modifiers` (crates/unisic-record/src/overlay.rs:580), `the_badge_is_a_pill_at_the_bottom_centre` (crates/unisic-record/src/overlay.rs:603) |
| Hardware encoder (working probe, auto resolves) | qml/pages/SettingsPage.qml:5274, src/diag/SmokeTests.cpp:1335 | crates/page-settings/src/dev.rs:189 | partial (drawn, disabled) | `encoder_choice_and_fallback` (crates/unisic-record/src/ffmpeg.rs:327) |
| Freeze recorder (SIGSTOP, stop watchdog salvages) | qml/pages/SettingsPage.qml:5275, src/diag/SmokeTests.cpp:1355 | crates/page-settings/src/dev.rs:190 | partial (drawn, disabled) | none |
| Per-app audio (application count) | qml/pages/SettingsPage.qml:5276, src/diag/SmokeTests.cpp:1367 | crates/page-settings/src/dev.rs:146 | partial (drawn, disabled) | `microphones_and_applications_come_out_of_a_dump` (crates/page-settings/src/audio.rs:143) |
| Instant replay (start, or save if running) | qml/pages/SettingsPage.qml:5277, src/diag/SmokeTests.cpp:1376 | crates/page-settings/src/dev.rs:147 | partial (drawn, disabled) | `ring_sizes_and_names` (crates/unisic-record/src/replay.rs:284) |
| Trim recording (ffmpeg cut of a test clip) | qml/pages/SettingsPage.qml:5278, src/diag/SmokeTests.cpp:1408 | crates/page-settings/src/dev.rs:148 | partial (drawn, disabled) | `a_recording_is_probed_cut_cropped_and_joined` (crates/unisic-record/src/trim.rs:589, skips without ffmpeg) |
| Trim cut (exact + lossless) | qml/pages/SettingsPage.qml:5279, src/diag/SmokeTests.cpp:1445 | crates/page-settings/src/dev.rs:149 | partial (drawn, disabled) | `keyframes_are_relative_to_the_start_and_snap_backwards` (crates/unisic-record/src/trim.rs:511) |
| Recording pause excise | qml/pages/SettingsPage.qml:5280, src/diag/SmokeTests.cpp:1527 | crates/page-settings/src/dev.rs:150 | partial (drawn, disabled) | `pauses_are_cut_from_both_streams` (crates/unisic-record/src/ffmpeg.rs:355) |
| Video quality scale (percent to CRF) | qml/pages/SettingsPage.qml:5281, src/diag/SmokeTests.cpp:1607 | crates/page-settings/src/dev.rs:151 | partial (drawn, disabled) | `crf_scale_matches_the_original` (crates/unisic-record/src/ffmpeg.rs:350) |
| Separate audio tracks | qml/pages/SettingsPage.qml:5282, src/diag/SmokeTests.cpp:1613 | crates/page-settings/src/dev.rs:152 | partial (drawn, disabled) | `plans_the_tracks` (crates/unisic-record/src/audio.rs:288) |
| Audio input devices | qml/pages/SettingsPage.qml:5283, src/diag/SmokeTests.cpp:1711 | crates/page-settings/src/dev.rs:153 | partial (drawn, disabled) | `microphones_and_applications_come_out_of_a_dump` (crates/page-settings/src/audio.rs:143) |
| Live audio capture | qml/pages/SettingsPage.qml:5284, src/diag/SmokeTests.cpp:1728 | crates/page-settings/src/dev.rs:154 | partial (drawn, disabled) | manual: needs real audio |
| Trim audio edit | qml/pages/SettingsPage.qml:5285, src/diag/SmokeTests.cpp:1830 | crates/page-settings/src/dev.rs:155 | partial (drawn, disabled) | `audio_edits_map_only_kept_tracks` (crates/unisic-record/src/trim.rs:554) |
| Cursor overlay (pointer, halo, click ripple) | qml/pages/SettingsPage.qml:5302, src/diag/SmokeTests.cpp:2992 | crates/page-settings/src/dev.rs:172 | partial (drawn, disabled) | `halo_ripple_and_pointer_land_in_either_byte_order` (crates/unisic-record/src/overlay.rs:536) |
| Game picture (SteamGridDB) | qml/pages/SettingsPage.qml:5314, src/diag/SmokeTests.cpp:3237 | missing (no lookup yet, crates/page-record/src/game.rs:7) | missing | none |
| Game picture (Wikipedia) | qml/pages/SettingsPage.qml:5315, src/diag/SmokeTests.cpp:3273 | missing (no lookup yet, crates/page-record/src/game.rs:7) | missing | none |
| Record countdown (in the region frame) | qml/pages/SettingsPage.qml:5316, src/diag/SmokeTests.cpp:3142 | crates/page-settings/src/dev.rs:186 | partial (drawn, disabled) | none |
| Full-screen countdown | qml/pages/SettingsPage.qml:5317, src/diag/SmokeTests.cpp:3174 | crates/page-settings/src/dev.rs:187 | partial (drawn, disabled) | none |

### Dev actions: notifications, preview and sounds

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Test notification (notifications, cards, DND state) | qml/pages/SettingsPage.qml:5182, src/diag/SmokeTests.cpp:3356 | crates/page-settings/src/dev.rs:56, crates/page-capture/src/card.rs:257-279 | done | manual: needs a notification server |
| Card preview (3 s) | qml/pages/SettingsPage.qml:5183, src/diag/SmokeTests.cpp:3338 | crates/page-settings/src/dev.rs:57, crates/page-capture/src/card.rs:280-305 | done | manual: a virtual KWin run (scratch config) showed the card and withdrew it after 3 s; with "order" the actions came folder, upload, copy, edit and the card left after 6 s |
| Notification action order | qml/pages/SettingsPage.qml:5184, src/diag/SmokeTests.cpp:3378 | crates/page-settings/src/dev.rs:58, crates/page-capture/src/card.rs:283-289 | done | manual: a virtual KWin run (scratch config) showed the card and withdrew it after 3 s; with "order" the actions came folder, upload, copy, edit and the card left after 6 s, `action_order_takes_known_ids_once_and_appends_the_rest` (crates/page-capture/src/card.rs:614), `order_slots_and_sizes_follow_the_original` (crates/page-settings/src/notif.rs:342) |
| Notification drag payload | qml/pages/SettingsPage.qml:5234, src/diag/SmokeTests.cpp:5067 | crates/page-settings/src/dev.rs:106, crates/page-capture/src/card.rs:314-332 | done | `the_drag_payload_check_passes_and_leaves_nothing_behind` (crates/page-capture/src/card.rs:840) |
| Open preview window | qml/pages/SettingsPage.qml:5216, src/diag/SmokeTests.cpp:5196 | crates/page-settings/src/dev.rs:133 | partial (drawn, disabled) | `the_card_fits_the_picture_or_seven_tenths_of_the_screen` (crates/page-capture/src/preview.rs:624) |
| Pin preview from history | qml/pages/SettingsPage.qml:5217, src/diag/SmokeTests.cpp:5271 | crates/page-settings/src/dev.rs:134 | partial (drawn, disabled) | none |
| Move preview to the next screen | qml/pages/SettingsPage.qml:5218, src/diag/SmokeTests.cpp:5312 | crates/page-settings/src/dev.rs:135 | partial (drawn, disabled) | none |
| Capture sound | qml/pages/SettingsPage.qml:5236, src/diag/SmokeTests.cpp:3110 | crates/page-settings/src/dev.rs:106, crates/page-settings/src/dev.rs:217 | done | manual: needs real audio |
| Recording sound | qml/pages/SettingsPage.qml:5237, src/diag/SmokeTests.cpp:3118 | crates/page-settings/src/dev.rs:107, crates/page-settings/src/dev.rs:217 | done | manual: needs real audio |
| Record start sound | qml/pages/SettingsPage.qml:5238, src/diag/SmokeTests.cpp:3126 | crates/page-settings/src/dev.rs:108, crates/page-settings/src/dev.rs:217 | done | manual: needs real audio |
| Trash sound | qml/pages/SettingsPage.qml:5239, src/diag/SmokeTests.cpp:3134 | crates/page-settings/src/dev.rs:109, crates/page-settings/src/dev.rs:217 | done | manual: needs real audio |

### Dev actions: editor and annotation

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Open editor on a test image | qml/pages/SettingsPage.qml:5185, src/diag/SmokeTests.cpp:5013 | crates/page-settings/src/dev.rs:102 | partial (drawn, disabled; `UNISIC_GPUI_EDITOR` does this from the shell, crates/page-edit/src/editor/dev.rs:3) | none |
| Editor zoom (fit, 100%, +, -, Ctrl+wheel) | qml/pages/SettingsPage.qml:5186, src/diag/SmokeTests.cpp:3529 | crates/page-settings/src/dev.rs:103 | partial (drawn, disabled) | `zoom_holds_the_pixel_under_the_anchor_and_stops_at_the_caps` (crates/page-edit/src/editor/view.rs:171) |
| Editor layouts (panels, top, bottom, floating) | qml/pages/SettingsPage.qml:5187, src/diag/SmokeTests.cpp:3761 | crates/page-settings/src/dev.rs:104 | partial (drawn, disabled) | `panels_top_and_bottom_put_the_bars_where_the_original_has_them` (crates/page-edit/src/editor/layout.rs:294) |
| Editor chrome (shape list, Fit, 1:1, group chips) | qml/pages/SettingsPage.qml:5188, src/diag/SmokeTests.cpp:3912 | crates/page-settings/src/dev.rs:105 | partial (drawn, disabled) | `shape_rows_are_named_after_what_they_are` (crates/page-edit/src/editor/parts.rs:907) |
| Shape groups (Ctrl+A, Ctrl+D, arrange, undo) | qml/pages/SettingsPage.qml:5189, src/diag/SmokeTests.cpp:4619 | crates/page-settings/src/dev.rs:106 | partial (drawn, disabled) | `marks_are_arranged_and_duplicated_as_a_block` (crates/unisic-annotate/src/lib.rs:1279) |
| Shape menu (right click, keeps a group, Duplicate) | qml/pages/SettingsPage.qml:5190, src/diag/SmokeTests.cpp:4600 | crates/page-settings/src/dev.rs:107 | partial (drawn, disabled) | `the_menus_row_by_row` (crates/page-edit/src/editor/menus.rs:404) |
| Sticker library (keys, search, skin tone, quick row) | qml/pages/SettingsPage.qml:5191, src/diag/SmokeTests.cpp:4581 | crates/page-settings/src/dev.rs:108 | partial (drawn, disabled) | `the_library_opens_on_the_stickers_group_and_walks_it` (crates/page-edit/src/editor/stickers.rs:531) |
| Auto-redact review window | qml/pages/SettingsPage.qml:5192, src/diag/SmokeTests.cpp:4558 | crates/page-settings/src/dev.rs:109 | partial (drawn, disabled) | `kinds_keep_their_order_and_findings_follow_their_kind` (crates/page-edit/src/editor/review.rs:275) |
| Tool shortcuts (editor): opens the editor | qml/pages/SettingsPage.qml:5196, src/diag/SmokeTests.cpp:5013 | crates/page-settings/src/dev.rs:113 | partial (drawn, disabled) | `shortcuts_are_unique_letters` (crates/unisic-tools/src/tools.rs:325) |
| Edit from history (overwrite editor) | qml/pages/SettingsPage.qml:5198, src/diag/SmokeTests.cpp:5037 | crates/page-settings/src/dev.rs:115 | partial (drawn, disabled) | none |
| Open a file… | qml/pages/SettingsPage.qml:5199, src/AppContext.cpp:4411 | crates/page-settings/src/dev.rs:73, src/main.rs:1104-1107 (the action is among those the shell runs) | done | `the_router_goes_by_the_name_and_says_why_not` (crates/page-edit/src/open.rs:330) |
| Drop import routing (file, pixels, multi-drop) | qml/pages/SettingsPage.qml:5200, src/diag/SmokeTests.cpp:6426 | crates/page-settings/src/dev.rs:117 | partial (drawn, disabled) | `a_drop_opens_its_first_file_and_says_where_the_rest_went` (crates/page-edit/src/open.rs:361) |
| Paste import (Ctrl+V: image, copied file, multi-file) | qml/pages/SettingsPage.qml:5201, src/diag/SmokeTests.cpp:6509 | crates/page-settings/src/dev.rs:118 | partial (drawn, disabled) | none |
| Text render (multi-line, outline, background) | qml/pages/SettingsPage.qml:5240, src/diag/SmokeTests.cpp:723 | crates/page-settings/src/dev.rs:155 | partial (drawn, disabled) | `a_text_has_a_face_a_plate_and_an_outline` (crates/unisic-annotate/src/raster.rs:629) |
| Paste clipboard (text and image annotations) | qml/pages/SettingsPage.qml:5243, src/diag/SmokeTests.cpp:753 | crates/page-settings/src/dev.rs:158 | partial (drawn, disabled) | `a_large_insert_is_scaled_to_the_picture` (crates/page-edit/src/editor/ops.rs:239) |
| Callout (bubble, tail, live text, click to place) | qml/pages/SettingsPage.qml:5248, src/diag/SmokeTests.cpp:843 | crates/page-settings/src/dev.rs:163 | partial (drawn, disabled) | `callout_grows_around_its_words_and_a_click_places_one` (crates/unisic-annotate/src/raster.rs:551) |
| Shift snap (45 degrees and grid) | qml/pages/SettingsPage.qml:5249, src/diag/SmokeTests.cpp:850 | crates/page-settings/src/dev.rs:164 | partial (drawn, disabled) | `shift_constrains_and_alt_draws_from_the_centre` (crates/unisic-annotate/src/lib.rs:1148) |
| Pen line click (Shift/Ctrl + click) | qml/pages/SettingsPage.qml:5250, src/diag/SmokeTests.cpp:857 | crates/page-settings/src/dev.rs:165 | partial (drawn, disabled) | none |
| Print layout (page size, shrink to fit) | qml/pages/SettingsPage.qml:5255, src/diag/SmokeTests.cpp:1016 | crates/page-settings/src/dev.rs:170 | partial (drawn, disabled) | none |
| Measure (ruler, formats) | qml/pages/SettingsPage.qml:5273, src/diag/SmokeTests.cpp:1329 | crates/page-settings/src/dev.rs:188 | partial (drawn, disabled) | `measures_are_listed_in_three_formats` (crates/unisic-annotate/src/lib.rs:1345) |
| Still GIF (one-frame GIF89a) | qml/pages/SettingsPage.qml:5232, src/diag/SmokeTests.cpp:6019 | crates/page-settings/src/dev.rs:147 | partial (drawn, disabled) | `files_round_trip_by_extension_and_open_by_content` (crates/page-edit/src/editor/ops.rs:249) |
| Shape edit (restyle, move, rotate, resize, crop, undo) | qml/pages/SettingsPage.qml:5287, src/diag/SmokeTests.cpp:2047 | crates/page-settings/src/dev.rs:157 | partial (drawn, disabled) | `resizing_honours_shift_alt_and_ctrl` (crates/unisic-annotate/src/lib.rs:1233) |
| Magnifier (2x loupe) | qml/pages/SettingsPage.qml:5288, src/diag/SmokeTests.cpp:2352 | crates/page-settings/src/dev.rs:158 | partial (drawn, disabled) | `magnifier_drag_becomes_a_loupe_twice_its_source` (crates/unisic-annotate/src/lib.rs:1174) |
| Spotlight | qml/pages/SettingsPage.qml:5289, src/diag/SmokeTests.cpp:2394 | crates/page-settings/src/dev.rs:159 | partial (drawn, disabled) | `spotlights_share_one_dim` (crates/unisic-annotate/src/raster.rs:470) |
| Rotate and resize | qml/pages/SettingsPage.qml:5290, src/diag/SmokeTests.cpp:2433 | crates/page-settings/src/dev.rs:160 | partial (drawn, disabled) | `turns_move_the_pixels_and_burn_the_marks_in` (crates/page-edit/src/editor/ops.rs:211) |
| Cut out a strip | qml/pages/SettingsPage.qml:5291, src/diag/SmokeTests.cpp:2479 | crates/page-settings/src/dev.rs:161 | partial (drawn, disabled) | `cut_out_closes_the_gap_and_burns_the_marks_in` (crates/page-edit/src/editor/ops.rs:197) |
| Stickers (pointer, emoji, picture file) | qml/pages/SettingsPage.qml:5292, src/diag/SmokeTests.cpp:2549 | crates/page-settings/src/dev.rs:162 | partial (drawn, disabled) | `stickers_are_cropped_to_their_ink_and_kept` (crates/page-edit/src/editor/stickers.rs:552) |
| Eyedropper | qml/pages/SettingsPage.qml:5293, src/diag/SmokeTests.cpp:2584 | crates/page-settings/src/dev.rs:163 | partial (drawn, disabled) | `the_popups_eyedropper_takes_a_pixel_and_reopens_the_popup` (crates/unisic-tools/src/draw.rs:1679) |
| Style presets (JSON survives storage) | qml/pages/SettingsPage.qml:5301, src/diag/SmokeTests.cpp:2999 | crates/page-settings/src/dev.rs:171 | partial (drawn, disabled) | `a_preset_has_the_sixteen_keys_and_round_trips_as_json` (crates/unisic-tools/src/presets.rs:189) |

### Dev actions: OCR

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| OCR boxes (glyph geometry) | qml/pages/SettingsPage.qml:5298, src/diag/SmokeTests.cpp:2967 | crates/page-settings/src/dev.rs:168 | partial (drawn, disabled) | `glyph_boxes` (crates/unisic-ocr/src/paddle.rs:696) |
| OCR highlight + redact | qml/pages/SettingsPage.qml:5299, src/diag/SmokeTests.cpp:2981 | crates/page-settings/src/dev.rs:169 | partial (drawn, disabled) | `a_selection_becomes_bands_or_grown_black_bars` (crates/unisic-annotate/src/ocr.rs:464) |
| Auto-redact (IP and e-mail found and covered) | qml/pages/SettingsPage.qml:5300, src/diag/SmokeTests.cpp:3006 | crates/page-settings/src/dev.rs:170 | partial (drawn, disabled) | `auto_redact_covers_an_address_end_to_end` (crates/page-edit/src/editor/session.rs:777, skips without the runtime) |
| OCR auto language (osd per script) | qml/pages/SettingsPage.qml:5303, src/diag/SmokeTests.cpp:3017 | crates/page-settings/src/dev.rs:173 | partial (drawn, disabled) | none |
| OCR engine (engines listed, the one in use) | qml/pages/SettingsPage.qml:5304, src/diag/SmokeTests.cpp:3074 | crates/page-settings/src/dev.rs:174 | partial (drawn, disabled) | `missing_runtime_means_tesseract` (crates/unisic-ocr/tests/e2e.rs:129) |

### Dev actions: history and clipboard

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Add history entry | qml/pages/SettingsPage.qml:5219, src/diag/SmokeTests.cpp:5020 | crates/page-settings/src/dev.rs:136 | partial (drawn, disabled) | `add_puts_the_newest_first_with_a_thumbnail` (crates/unisic-history/src/lib.rs:690) |
| Add starred history entry | qml/pages/SettingsPage.qml:5220, src/diag/SmokeTests.cpp:5028 | crates/page-settings/src/dev.rs:137 | partial (drawn, disabled) | `the_check_box_and_the_star_act_without_opening_the_capture` (crates/page-history/src/lib.rs:1448) |
| History drag payload (file URI with a space) | qml/pages/SettingsPage.qml:5221, src/diag/SmokeTests.cpp:5052 | crates/page-settings/src/dev.rs:138 | partial (drawn, disabled) | none |
| History search + filters, batch delete | qml/pages/SettingsPage.qml:5222, src/diag/SmokeTests.cpp:6109 | crates/page-settings/src/dev.rs:139 | partial (drawn, disabled) | `filters` (crates/unisic-history/src/filter.rs:71) |
| Screenshot statistics | qml/pages/SettingsPage.qml:5223, src/diag/SmokeTests.cpp:6116 | crates/page-settings/src/dev.rs:140 | partial (drawn, disabled) | none |
| Export ZIP | qml/pages/SettingsPage.qml:5224, src/diag/SmokeTests.cpp:3082 | crates/page-settings/src/dev.rs:141 | partial (drawn, disabled) | `zip_members_never_share_a_name` (crates/page-history/src/actions.rs:161) |
| Copy last capture | qml/pages/SettingsPage.qml:5212, src/diag/SmokeTests.cpp:5094 | crates/page-settings/src/dev.rs:129 | partial (drawn, disabled) | none |
| Copy as (path, Markdown, HTML) | qml/pages/SettingsPage.qml:5245, src/diag/SmokeTests.cpp:774 | crates/page-settings/src/dev.rs:160 | partial (drawn, disabled) | `copy_as_prefers_the_link_and_escapes_the_rest` (crates/page-history/src/actions.rs:152) |
| Image conversion | qml/pages/SettingsPage.qml:5233, src/diag/SmokeTests.cpp:6102 | crates/page-settings/src/dev.rs:148 | partial (drawn, disabled) | `convert_writes_beside_the_original_and_refuses_its_own_format` (crates/page-history/src/actions.rs:168) |
| Show capture in folder (file selected) | qml/pages/SettingsPage.qml:5215, src/diag/SmokeTests.cpp:5203 | crates/page-settings/src/dev.rs:132 | partial (drawn, disabled) | manual: needs a file manager |
| Klipper clipboard history hint | qml/pages/SettingsPage.qml:5214, src/diag/SmokeTests.cpp:5135 | crates/page-settings/src/dev.rs:131 (the hint itself: crates/unisic-after/src/clipboard.rs:15) | partial (drawn, disabled) | none |

### Dev actions: uploads, sharing and after-capture

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Upload test image to the active server | qml/pages/SettingsPage.qml:5205, src/diag/SmokeTests.cpp:6194 | crates/page-settings/src/dev.rs:122 | partial (drawn, disabled) | `file_upload_and_test_image` (crates/unisic-upload/src/tests.rs:296) |
| Server test upload | qml/pages/SettingsPage.qml:5206, src/diag/SmokeTests.cpp:6247 | crates/page-settings/src/dev.rs:123 | partial (drawn, disabled) | `what_stops_save_and_test` (crates/page-servers/src/draft.rs:202) |
| S3 signing | qml/pages/SettingsPage.qml:5207, src/diag/SmokeTests.cpp:6329 | crates/page-settings/src/dev.rs:124 | partial (drawn, disabled) | `curl_destinations` (crates/unisic-upload/src/tests.rs:355) |
| Imgur Client-ID guard | qml/pages/SettingsPage.qml:5225, src/diag/SmokeTests.cpp:6123 | crates/page-settings/src/dev.rs:142 | partial (drawn, disabled) | `imgur_and_vgy_me_own_their_key` (crates/page-servers/src/draft.rs:236), `old_config_is_cleaned` (crates/unisic-upload/src/tests.rs:207) |
| vgy.me support | qml/pages/SettingsPage.qml:5226, src/diag/SmokeTests.cpp:6130 | crates/page-settings/src/dev.rs:143 | partial (drawn, disabled) | `imgur_and_vgy_me_own_their_key` (crates/page-servers/src/draft.rs:236) |
| GitHub Pages support | qml/pages/SettingsPage.qml:5227-5228 (commented out), src/diag/SmokeTests.cpp:6138 | none | not applicable (parked in the original) | none |
| Failure Chain (order, off, fall-through) | qml/pages/SettingsPage.qml:5229, src/diag/SmokeTests.cpp:6146 | crates/page-settings/src/dev.rs:99, crates/page-settings/src/dev.rs:382 | partial (order, fall-through, off and empty, as the original; not its live chain over two scratch servers, which would add them to the user's list) | `failure_chain_and_links` (crates/unisic-upload/src/tests.rs:461), `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:571) |
| curl destination | qml/pages/SettingsPage.qml:5230, src/diag/SmokeTests.cpp:5853 | crates/page-settings/src/dev.rs:145 | partial (drawn, disabled) | `curl_destinations` (crates/unisic-upload/src/tests.rs:355) |
| Template variables | qml/pages/SettingsPage.qml:5231, src/diag/SmokeTests.cpp:5968 | crates/page-settings/src/dev.rs:146, crates/page-settings/src/dev.rs:263 | partial (the port expands one filename template; the original checks every offered upload variable resolves) | `offered_tokens_expand` (crates/unisic-after/src/template.rs:216) |
| QR preview (of a link) | qml/pages/SettingsPage.qml:5251, src/diag/SmokeTests.cpp:865 | crates/page-settings/src/dev.rs:166 | partial (drawn, disabled) | `qr_code_or_the_reason` (crates/page-servers/src/sources.rs:346) |
| QR of text | qml/pages/SettingsPage.qml:5252, src/diag/SmokeTests.cpp:874 | crates/page-settings/src/dev.rs:167 | partial (drawn, disabled) | `qr_code_or_the_reason` (crates/page-servers/src/sources.rs:346) |
| Share sources (file, clipboard, QR cap) | qml/pages/SettingsPage.qml:5253, src/diag/SmokeTests.cpp:923 | crates/page-settings/src/dev.rs:168 | partial (drawn, disabled) | `clipboard_kinds` (crates/page-servers/src/sources.rs:400) |
| Link shortener replies | qml/pages/SettingsPage.qml:5254, src/diag/SmokeTests.cpp:962 | crates/page-settings/src/dev.rs:169 | partial (drawn, disabled) | `shortener` (crates/unisic-upload/src/tests.rs:507) |
| Trash after upload | qml/pages/SettingsPage.qml:5256, src/diag/SmokeTests.cpp:1090 | crates/page-settings/src/dev.rs:171 | partial (drawn, disabled) | none |
| Background removal | qml/pages/SettingsPage.qml:5257, src/diag/SmokeTests.cpp:1163 | crates/page-settings/src/dev.rs:172 | partial (drawn, disabled) | none |
| Watched folder | qml/pages/SettingsPage.qml:5258, src/diag/SmokeTests.cpp:1221 | crates/page-settings/src/dev.rs:173 | partial (drawn, disabled) | `hands_over_new_files_once_they_hold_still` (crates/unisic-upload/src/watch.rs:116) |
| Watermark (patterns, sizes, text + logo) | qml/pages/SettingsPage.qml:5246, src/diag/SmokeTests.cpp:792 | crates/page-settings/src/dev.rs:161 | partial (drawn, disabled) | `a_text_is_stamped_white_with_a_shadow_and_cut_to_fit` (crates/page-settings/src/watermark.rs:411), `a_logo_is_stamped_where_the_pattern_says` (crates/page-settings/src/watermark.rs:386) |
| Watermark preview | qml/pages/SettingsPage.qml:5247, src/diag/SmokeTests.cpp:830 | crates/page-settings/src/dev.rs:162 | partial (drawn, disabled) | `the_mock_capture_has_a_light_and_a_dark_half` (crates/page-settings/src/watermark.rs:423) |
| External action (direct argv + tokens) | qml/pages/SettingsPage.qml:5267, src/diag/SmokeTests.cpp:1285 | crates/page-settings/src/dev.rs:182 | partial (drawn, disabled) | none |
| External action timeout | qml/pages/SettingsPage.qml:5268, src/diag/SmokeTests.cpp:1291 | crates/page-settings/src/dev.rs:183 | partial (drawn, disabled) | none |
| Task preset (copy, all, default) | qml/pages/SettingsPage.qml:5269, src/diag/SmokeTests.cpp:1300 | crates/page-settings/src/dev.rs:184 | partial (drawn, disabled) | `a_task_destination_waits_for_a_preset_that_uploads` (crates/page-settings/src/lib.rs:3915) |
| CLI output (writes a real PNG) | qml/pages/SettingsPage.qml:5270, src/diag/SmokeTests.cpp:1314 | crates/page-settings/src/dev.rs:185 | partial (drawn, disabled) | `exact_save_keeps_the_name_it_was_given` (crates/unisic-after/src/save.rs:295) |

### Dev actions: shell, hotkeys, settings and diagnostics

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Welcome screen | qml/pages/SettingsPage.qml:5165, src/diag/SmokeTests.cpp:1252 | crates/page-settings/src/dev.rs:82, crates/page-settings/src/dev.rs:204 | done | none |
| Native hotkeys probe (XGrabKey scratch combo) | qml/pages/SettingsPage.qml:5181, src/diag/SmokeTests.cpp:6771 | crates/page-settings/src/dev.rs:55, crates/page-settings/src/dev.rs:378 | done (SKIP off X11, PASS on X11 naming the active backend, as the original; the scratch Ctrl+Alt+Shift+F12 grab is not repeated, the original ignores its result) | `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:582) |
| Verify hotkey binds (status and conflicts) | qml/pages/SettingsPage.qml:5202, src/diag/SmokeTests.cpp:6652 | crates/page-settings/src/dev.rs:74, crates/page-settings/src/dev.rs:351 | partial (counts the conflicts the backend reported; does not query the desktop again per action, list each binding or heal one) | `the_desktops_answer_replaces_the_binding_and_the_conflict` (crates/unisic-shell/src/hotkeys.rs:541) |
| Alternate hotkeys (both alternates live) | qml/pages/SettingsPage.qml:5203, src/diag/SmokeTests.cpp:6645 | crates/page-settings/src/dev.rs:120 | partial (drawn, disabled) | `chord_lists_edit` (crates/unisic-shell/src/hotkeys.rs:531) |
| Desktop shortcuts (install and remove round-trip) | qml/pages/SettingsPage.qml:5204, src/diag/SmokeTests.cpp:8119 | crates/page-settings/src/dev.rs:76, crates/unisic-shell/src/binder.rs:775 | done (the same round trip; ours are put back when the user had added them) | `desktops_are_detected_and_manual_text_lists_every_command` (crates/unisic-shell/src/binder.rs:1283), `labwc_remove_clears_ours_and_keeps_the_rest` (crates/unisic-shell/src/binder.rs:1118) |
| Tray menu entries (glyphs, hide list, locked rows) | qml/pages/SettingsPage.qml:5211, src/diag/SmokeTests.cpp:6597 | crates/page-settings/src/dev.rs:83, crates/unisic-shell/src/tray.rs:110 | done | `the_menu_check_passes_for_one_screen_and_for_three` (crates/unisic-shell/src/tray.rs:727) |
| Header search (Ctrl+K: action, category, Settings routes) | qml/pages/SettingsPage.qml:5195, src/diag/SmokeTests.cpp:4997 | crates/page-settings/src/dev.rs:112 (Ctrl+K itself: src/main.rs:684) | partial (drawn, disabled) | `search_lists_rows_and_a_result_opens_its_pane` (crates/page-settings/src/lib.rs:3895), the Settings route only |
| Leave filename field (Escape, Enter, click beside) | qml/pages/SettingsPage.qml:5193, src/diag/SmokeTests.cpp:4776 | crates/page-settings/src/dev.rs:110 | partial (drawn, disabled) | none |
| Settings round-trip | qml/pages/SettingsPage.qml:5208, src/diag/SmokeTests.cpp:6153 | crates/page-settings/src/dev.rs:80, crates/page-settings/src/dev.rs:439 | done (settings and the upload servers, through a scratch file and a scratch settings store; a test run leaves the servers out) | `export_carries_defaults_and_import_takes_them_back` (crates/unisic-settings/src/tests.rs:168), `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:571), manual: a scratch run said "186 settings + 7 destinations" |
| Custom theme | qml/pages/SettingsPage.qml:5242, src/diag/SmokeTests.cpp:746 | crates/page-settings/src/dev.rs:157, crates/page-settings/src/dev.rs:272 | partial (rejects an empty theme and counts 9 or more; the original also writes, watches and deletes a theme file in the live folder) | `theme_files_are_validated` (crates/unisic-settings/src/themes.rs:395), `nine_themes_and_each_expands` (crates/unisic-settings/src/themes.rs:367) |
| Install channel | qml/pages/SettingsPage.qml:5209, src/diag/SmokeTests.cpp:6187 | crates/page-settings/src/dev.rs:126 | partial (drawn, disabled) | none |
| Copy diagnostics | qml/pages/SettingsPage.qml:5259, src/diag/SmokeTests.cpp:1229 | crates/page-settings/src/dev.rs:174, crates/page-settings/src/dev.rs:207-210 | done | none |
| Diagnostic log (a secret is redacted) | qml/pages/SettingsPage.qml:5260, src/diag/SmokeTests.cpp:5147 | crates/page-settings/src/dev.rs:175, crates/page-settings/src/dev.rs:283 | done | `secrets_and_the_home_folder_are_taken_out` (crates/unisic-log/src/lib.rs:271), `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:326) |
| Log viewer | qml/pages/SettingsPage.qml:5261, qml/pages/SettingsPage.qml:99 | crates/page-settings/src/dev.rs:176, crates/page-settings/src/dev.rs:205 | done | `the_filter_keeps_matching_lines_and_problems` (crates/unisic-shell/src/logview.rs:247) |
| Crash report (synthetic report via the real writer) | qml/pages/SettingsPage.qml:5262, src/diag/SmokeTests.cpp:5169 | crates/page-settings/src/dev.rs:132, crates/page-settings/src/dev.rs:196, crates/unisic-log/src/lib.rs:282 | done (Linux; disabled where there is no signal handler) | `the_previous_run_is_told_by_its_crash_report_or_its_last_line` (crates/unisic-log/src/lib.rs:470), `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:571) |
| Dependency report (checks and missing count) | qml/pages/SettingsPage.qml:5263, src/diag/SmokeTests.cpp:1238 | crates/page-settings/src/dev.rs:133, crates/page-settings/src/dev.rs:406 | done | `report_names_what_is_missing` (crates/unisic-shell/src/dialogs.rs:644), `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:571) |
| System check dialog | qml/pages/SettingsPage.qml:5264, qml/pages/SettingsPage.qml:94 | crates/page-settings/src/dev.rs:179, crates/page-settings/src/dev.rs:206 | done | none |
| Language (every bundled .qm translates "Quit") | qml/pages/SettingsPage.qml:5305, src/diag/SmokeTests.cpp:2893 | crates/page-settings/src/dev.rs:175 | partial (drawn, disabled) | none |
| Toggle autostart | qml/pages/SettingsPage.qml:5318, src/platform/DesktopShell.cpp:321 | crates/page-settings/src/dev.rs:188, crates/page-settings/src/dev.rs:197 | done | `set_writes_and_removes_the_file` (crates/unisic-shell/src/autostart.rs:98) |

### Dev actions: updates

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Update check (network, latest version) | qml/pages/SettingsPage.qml:5306, src/diag/SmokeTests.cpp:2900 | crates/page-settings/src/dev.rs:176 | partial (drawn, disabled) | none |
| Simulate update (99.0 available) | qml/pages/SettingsPage.qml:5307, src/diag/SmokeTests.cpp:2917 | crates/page-settings/src/dev.rs:177 | partial (drawn, disabled) | none |
| Auto-restart gate | qml/pages/SettingsPage.qml:5308, src/diag/SmokeTests.cpp:2928 | crates/page-settings/src/dev.rs:178 | partial (drawn, disabled) | none |
| Installer update (dry-run) | qml/pages/SettingsPage.qml:5309, src/diag/SmokeTests.cpp:2937 | crates/page-settings/src/dev.rs:179 | partial (drawn, disabled) | none |
| Staged update (dry-run) | qml/pages/SettingsPage.qml:5310, src/diag/SmokeTests.cpp:2953 | crates/page-settings/src/dev.rs:180 | partial (drawn, disabled) | none |

### Smoke test steps with no button of their own

Steps that share a check function with a button (for example "callout", "watermark", "custom themes") are covered by that button's row.

| Feature | Original | Port | Status | Test |
|---|---|---|---|---|
| Build and identity lines (dev/release, app, desktop, hotkeys, config) | src/diag/SmokeTests.cpp:6828-6829 | crates/page-settings/src/dev.rs:320 | done (build is always "dev": the pane exists in dev builds only) | `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:571) |
| Capture backend present | src/diag/SmokeTests.cpp:6834 | missing | missing | none |
| Recording available (portal or direct grab) | src/diag/SmokeTests.cpp:6838 | crates/page-settings/src/dev.rs:325 | done (the port has no direct grab, so only the portal can pass) | `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:571) |
| Window record source | src/diag/SmokeTests.cpp:6844 | missing | missing | none |
| Open own file | src/diag/SmokeTests.cpp:6884 | missing | missing | none |
| Tray available | src/diag/SmokeTests.cpp:6896 | crates/page-settings/src/dev.rs:339 | done | `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:571) |
| Hotkey backend, binds and conflict marks | src/diag/SmokeTests.cpp:6897, src/diag/SmokeTests.cpp:6906, src/diag/SmokeTests.cpp:6933 | crates/page-settings/src/dev.rs:344, crates/page-settings/src/dev.rs:351 | partial (backend and conflict count; no per-action "bind" lines and no separate check of the row marks, which in the port are the same map) | `the_desktops_answer_replaces_the_binding_and_the_conflict` (crates/unisic-shell/src/hotkeys.rs:541) |
| OCR language data | src/diag/SmokeTests.cpp:6949 | crates/page-settings/src/dev.rs:375 | done (reads the tessdata folders, not the engine) | `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:571) |
| Tool letter shortcuts | src/diag/SmokeTests.cpp:6953, src/diag/SmokeTests.cpp:5362 | missing | missing | `shortcuts_are_unique_letters` (crates/unisic-tools/src/tools.rs:325) |
| Log viewer feed | src/diag/SmokeTests.cpp:7019 | crates/page-settings/src/dev.rs:502 | done | `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:571) |
| Log file | src/diag/SmokeTests.cpp:7039 | crates/page-settings/src/dev.rs:416 | done | `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:571) |
| Welcome screen step | src/diag/SmokeTests.cpp:7072 | crates/page-settings/src/dev.rs:526 | done (round-trips the latch through a scratch settings file, so the user's value is never touched) | `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:571) |
| Live captures: fullscreen, save + history, screen under cursor, re-capture | src/diag/SmokeTests.cpp:7229, src/diag/SmokeTests.cpp:7240, src/diag/SmokeTests.cpp:7249, src/diag/SmokeTests.cpp:7282 | missing | missing | manual: needs the compositor |
| Input access fix hint | src/diag/SmokeTests.cpp:7327 | missing | missing | none |
| Editor opens a window | src/diag/SmokeTests.cpp:7369 | missing | missing | none |
| Version compare | src/diag/SmokeTests.cpp:7986 | missing | missing | none |
| Notifications and KWin native record lines | src/diag/SmokeTests.cpp:6846-6855 | crates/page-settings/src/dev.rs:333, crates/page-settings/src/dev.rs:329 | done | manual: a scratch run in a virtual KWin said "native=n custom=y -> PASS" |
| Card preview and notification action order lines | src/diag/SmokeTests.cpp:6856-6876, src/diag/SmokeTests.cpp:6888-6892 | crates/page-capture/src/card.rs:247 (the Developer pane's buttons run the same preview) | missing (the smoke test's checks take `&App` and cannot open the card) | none |
| Show in folder line | src/diag/SmokeTests.cpp:6895, src/platform/DesktopShell.cpp:56-66 | crates/page-settings/src/dev.rs:362 | done (asks for the OpenURI portal gpui's reveal uses, where the original asks for FileManager1) | manual: a scratch run said SKIP without a portal |
| Sound lines (capture, recording, trash) | src/diag/SmokeTests.cpp:7678-7716 | crates/unisic-shell/src/sound.rs:75 | done | manual: a scratch run with no audio server said PASS for all three, as the original would |
| Filename, record countdown and update channel lines | src/diag/SmokeTests.cpp:8057-8073 | crates/page-settings/src/dev.rs:313, crates/page-settings/src/dev.rs:294, crates/page-settings/src/dev.rs:298 | done | `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:571) |
| Tally line ("=== smoke test done: N PASS, N FAIL, N SKIP ===") and `[smoke]` lines in the log | src/AppContext.cpp:3419-3429, src/diag/SmokeTests.cpp:242-247 | crates/page-settings/src/dev.rs:560 | done | `the_checks_pass_and_every_named_check_exists` (crates/page-settings/src/dev.rs:571) |

### Notes

- Disabled buttons (114 `Run::Off` rows, crates/page-settings/src/dev.rs:36-189): each needs a `Run::Check` function in `CHECKS` (crates/page-settings/src/dev.rs:265) that calls the port code the matching unit test already exercises. Most are S each (a wrapper over an existing function plus a toast); the window-driving ones (editor zoom, layouts, chrome, shape menu, sticker library, leave field, capture page, header search) need a way to drive a live window from the app, M in total. `crates/page-edit/src/editor/dev.rs` already scripts the editor from the environment and could back them. Most belong to the capture, recording, overlay and editor parts and are left to them.
- Features the port lacks behind a dev action: pixel loupe, capture on release, overlay mode badge, screenshot cursor, countdowns, game art lookups, trash after upload, background removal, translations, updater (check, staged, installer, auto-restart), install channel, stop watchdog, the X11 grab button (the grabber exists), a DXGI grabber, alternate hotkeys through the daemon. Each is its own part of the audit; the updater and the X11 paths are L, translations L and needs a decision on a translation system.
- Smoke test breadth: the port runs 30 steps, the original's offline and desktop-reading ones. The rest (live captures, recordings, editor windows, uploads, portal and update checks) are asynchronous steps that need those parts' seams, M to L; the original also saves and restores the clipboard around the run, which the port will need once a step copies.
- Capability rows: "Video preview" is stale (S: report true where ffmpeg is found, the trim window has a preview); "Direct screen capture" is true on an X11 session and waits on a DXGI grabber on Windows; "Custom card" should also count the notification helper if the port gets one.
- Backend label: show the real backend from the capture chain on the Capture page instead of the fixed string (S), and give Windows its own tool list (S).
- F8 is a key on the main window, not a global shortcut as in the original (S to M, through the hotkey backend).
- Undetermined: whether "manual" capture rows count as tested (no port test drives a real compositor); whether the port's ffmpeg preview should make "Video preview" read true (the original checks QtMultimedia); I did not run any test, so tests that skip without ffmpeg or ONNX Runtime may never run in CI; tests named here were opened and read, but whether each covers every branch the original check covers was judged from their first lines.
