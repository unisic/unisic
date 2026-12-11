# Kit migration (phase B)

Phase A put every shared control, theme token and text/size helper into
`crates/unisic-kit`. The page crates still compile with their private copies; phase B
deletes those copies and calls the kit. Import everything with

```rust
use unisic_kit::{kit::*, theme::*};
```

Kit controls take an explicit `id` (never derived from the label), set their own
accessibility role, change colour only on hover, and can be resized after the fact:
a later `.w(..)`, `.h(..)` or `.size(..)` on the returned element wins over the kit
default. Disable any control with `disabled(el, opacity)`, which dims it and lays an
occluding overlay on it, so hover and clicks stop.

To look at one page, start the binary with `UNISIC_GPUI_PAGE=capture|record|clips|edit|history|servers|settings`.
The shell does not read `UNISIC_GPUI_PANE`; the settings page may read it to pick a pane.

## Everywhere

| Delete | Use |
|---|---|
| Private `const` colours (`SURFACE: u32 = 0x1E1B4AFF`, `TEXT_SECONDARY: u32 = 0xF3F0FA9E`, ...) | `theme::*`. Opaque colours are `u32` RGB: `rgb(SURFACE)`, never `rgba(SURFACE)`. Translucent ones are ready `Rgba`: `TEXT_SECONDARY`, `TEXT_TERTIARY`, `DIVIDER`, `ACCENT_10..ACCENT_55`, `ACCENT_FULL`, `TEXT_25`, `TEXT_65`, `REC_BADGE_BG`, `SHADOW`, `MODAL_SCRIM`: pass them as they are |
| `alpha(c, a)` (capture, clips, history, servers) | `theme::alpha`, same result, now `const fn` |
| `lighter(c, f)` (capture) | `theme::lighter`, Qt's HSV algorithm (tested), or the ready `ACCENT_LIGHTER`, `TERTIARY_LIGHTER`, `DANGER_LIGHTER` |
| `SANS`, `MONO` | `FONT_FAMILY`, `FONT_MONO`. The shell already sets `FONT_FAMILY` on the window root |
| `txt`, `qt_line`, `text_width`, `watch_tops`, `page_size` | same names in `kit` |
| `f32::from(viewport.width) - 76.`, `height - 44.` | `page_size(window)` |
| Size workarounds for the old unbounded page slot (see below) | nothing: `main.rs` now gives the page a `flex_1 min_w_0 min_h_0 overflow_hidden` slot |
| `Variant` enums | `kit::Variant { Filled, Tonal, Outline, Ghost, Danger }` |
| Hand-rolled tile hover (`.hover(bg SURFACE_TOP, border ACCENT 0.32)` plus opacity 0.5 when off) | `interactive(el, enabled)` |

Size workarounds to delete: capture's absolute `inset_0` wrapper in `page()`, clips'
fixed `.w(page_w).h(page_h)` root (comment at "Slot strony w main.rs nie ma min_w_0"),
and the `- 76.` / `- 44.` arithmetic in edit, history (`render`), servers (`page_h`)
and settings (`compact`).

## Control map

| Private item | Kit item |
|---|---|
| `page_title(text)` | `page_title(text)`: `Stateful`, Role::Heading, id is the text |
| `section_label(text)` | `section_label(text)` |
| `section(label, body)` | `section(label, body)` |
| `field_label(text)` | `field_label(text)` |
| `labeled(label, body)` (capture) | `labeled(label, body)` |
| `link(id, text)` | `link(id, text)`, Role::Link |
| `kbd(text)` | `kbd(text)` |
| `button(...)` (history, servers, settings), `tonal_button` (clips) | `button(id, label, icon_name, variant, compact)`. `icon_name` "" for none. Clips: `button(id, text, "", Variant::Tonal, true).w_full()` |
| `icon_button(...)` (history, servers, settings) | `icon_button(id, icon_name, icon_size, active)`, 38 px; other sizes via `.size(px(n))` |
| `header_button` / `head_button` (capture, edit, history, servers, settings) | `header_button(id, label, icon_name, kbd_text)`, `kbd_text` "" for none; edit adds `.aria_description(..)` |
| `help_badge(key)` | `help_badge(id)` |
| `switch(key, checked)` | `switch(id, checked)`, Role::Switch |
| `mini_switch(...)` (capture, clips, servers) | `mini_switch(id, checked)`; name with `.aria_label`, act with `.on_click`, disable with `disabled(..)` |
| `combo(...)` (capture, clips, servers, settings) | `combo_box(id, text)`, 220 wide; `.w(px(w))` or `.w_full()` to resize; clips' `label: value` name via `.aria_label` |
| `slider(ratio, w)` (settings) | `slider(id, ratio).w(px(w))` |
| `text_field(...)` (history, servers, settings) | `text_field(value, placeholder, icon_name)`, 260 wide; `.w(..)` / `.w_full()` to resize |
| servers' `text_field(.., pills: true)` | `token_field(var_runs(text), placeholder, "")`; `var_runs` stays in servers |
| `segmented(...)` (capture, history) | `segmented(id, labels, current: Option<usize>, on_pick)`. Pass `cx.listener(\|this, ix: &usize, _, cx\| ..)`. History keeps its width: `.w(px(8. + 6. * seg_w + 5. * 2.))` |
| history's `seg_width` shaping by hand | `text_width(window, label, FONT_S, FontWeight::SEMIBOLD, None)` |
| `color_dot(...)` (edit, settings) | `color_dot(id, color, active)`, with QML's 1.12 scale on the active dot |
| `shortcut_list(key, list)` (settings) | `shortcut_list(id, list, name)`; `name` is the setting's accessible name |
| `page(main, aside)`, `main_column(id, children)` (capture) | same names |
| `inspector(...)` (capture, clips) | `inspector(id)`, then `.aria_label(..)` and `.child(..)`; it scrolls itself |
| `aside_section(top, gap)` (capture) | `inspector_section(compact, first)`; capture's first section keeps `.gap(px(12.))` |
| `inspector_section(compact, first)` (clips) | same |
| `divider()` (capture), `inspector_divider()` (clips) | `inspector_divider()` |
| `inspector_row(label, sub: Option, control)` (capture), `inspector_row(label, enabled, control)` (clips) | `inspector_row(label, sub, control)`, `sub` "" for none; disabled rows: `disabled(row, 0.5)` |
| `action_tile(...)` (capture, clips) | `action_tile(id, Tile { .. }, width, compact, window)`. Capture now passes a width (QML's `cardW`) instead of `flex_1`, and gets the hotkey cap back when it fits |
| `source_tile(...)` (capture, edit), capture's `SourceTile` | `source_tile(id, SourceTile { title, sub, hotkey, bindable, sub_lines, enabled }, art, width, compact)`. `art` is `FnOnce(f32) -> Div` given scale k. Capture: `sub_lines: 2` in compact, pass `width`, and its `hotkey: "A+B"` strings become key slices `&["A", "B"]` (so `keys_of` goes) |
| `recent_strip(...)` (capture, clips), capture's `Recent` | `recent_strip(id, title, list_name, empty, items, width, available, lh)`; `Recent` fields are `SharedString`. Capture and record gain QML's row count and empty text |
| settings' `section_title(text)` | `section_label(text).pb(px(12. - SPACING_S))` |

## Per crate

- **page-capture**: delete `SANS`, `MONO`, `alpha`, `lighter`, `txt`, `page`, `main_column`,
  `section`, `page_title`, `section_label`, `field_label`, `labeled`, `kbd`, `link`,
  `mini_switch`, `segmented`, `combo`, `inspector`, `aside_section`, `divider`,
  `inspector_row`, `interactive`, `SourceTile`, `source_tile`, `action_tile`, `keys_of`,
  `Recent`, `recent_strip`, `head_button`. Keep `Art`, `tile_art`, `region_dashes`,
  `step_marker`. `tile_art` becomes the `art` closure of `source_tile`:
  `|_k| div().size_full().child(tile_art(art, rec).size_full())`, since the canvas fills
  its box rather than scaling by k.
- **page-record**: its `use page_capture::{..}` becomes `use unisic_kit::{kit::*, theme::*}`
  plus `page_capture::{Art, tile_art}` (make `tile_art` pub) or a copy; then drop the
  `page-capture` dependency if nothing else is left.
- **page-clips**: delete every token const except `REPLAY_*`, `CURRENT_GAME`; delete
  `alpha`, `MONO`, `INSPECTOR_W`, `page_size`, `qt_line`, `text_width`, `watch_tops`,
  `page_title`, `section_label`, `link`, `kbd`, `Tile`, `action_tile`, `inspector`,
  `inspector_section`, `inspector_divider`, `inspector_row`, `mini_switch`, `combo`,
  `recent_strip`, `tonal_button`. Keep `game_card`, `length_label`.
- **page-edit**: its `use page_clips::{..}` becomes the kit import; drop the
  `page-clips` dependency. Delete `header_button`, `source_tile`, `color_dot`. Keep the
  tile art (`bx`, `framed`, `strokes`, `art_label`, `art_canvas`, `edit_image_art`,
  `trim_video_art`).
- **page-history**: delete the token block, `alpha`, `page_title`, `section_label`,
  `header_button`, `text_field`, `segmented`, `segment`, `icon_button`, `button`,
  `Variant`, `seg_width`'s shaping. Keep `entry`, `filter_toggle` (FilterToggle, history
  only; its checked icon should be `ACCENT`, the port leaves it default), `menu_button`
  (flat 30 px UMenuButton, history only), the history tiles.
- **page-servers**: delete `alpha`, `page_title`, `section_label`, `header_button`,
  `icon_button`, `mini_switch`, `text_field`, `combo`, `button`, `Variant`. Keep
  `var_runs`, `chip`, and its `labeled` (the edit sheet's caption/hint layout, not the
  kit's `labeled`).
- **page-settings**: delete the token block, `section_title`, `header_button`,
  `help_badge`, `switch`, `combo`, `button`, `Variant`, `icon_button`, `color_dot`,
  `shortcut_list`, `slider`, `text_field`. `Ctl::Combo(text, w)` renders
  `combo_box(id, text).w(px(w))`, `Ctl::Field(text, placeholder, w)` renders
  `text_field(text, placeholder, "")` with `.w(px(w))` or `.w_full()` for 0,
  `Ctl::Slider(r, w)` renders `slider(id, r).w(px(w))`. Keep `Ctl`, `Row`, `Group`, `key`,
  `ctl_width`, `STACK_AT`, `banner`, `tray_tiles` and the tray menu preview, `preview`,
  `small_text`. `ctl_width` still estimates buttons at 7 px per character;
  `text_width` can replace that.

## Values that disagreed

| Item | Pages had | Kit (Theme.qml) |
|---|---|---|
| `ACCENT_LIGHTER` | clips 0xDFC0EF | 0xE0C1F0, Qt.lighter(accent, 1.12) |
| `TERTIARY_LIGHTER` | clips 0x4B449B | 0x4B449C |
| `REC_BADGE_BG` | clips 0x000000 (GameCard re-alphas it), capture 0x000000C7 (same 0.78) | `alpha(0x000000, 0.78)`; GameCard: `Rgba { a, ..REC_BADGE_BG }` |
| Accent alphas | settings `0xC8ACD61A` style bytes | exact `alpha(ACCENT, 0.10)` etc. (under 0.2% apart) |
| Filled/Danger button shadow blur | history, servers 14 px | 16 px (both approximate MultiEffect blur 0.7) |
| Shortcut chip and add button | settings: padding 1 px over QML | `text + 36` and `label + 28` wide, as QML |
| ColorDot active | settings: no scale | 1.12 scale, 3.36 px border, as QML |
| Tiles | capture: no Role or name | Role::Button with "title, sub, shortcut A+B" |
