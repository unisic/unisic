// Clips: instant replay i to, co z niego wychodzi. Uklad 1:1 z unisic/qml/pages/ClipsPage.qml.
use unisic_kit::{kit::*, settings, theme::*};
use page_capture::recent_item;
use unisic_i18n::{arg, tr, trc};
use page_record::{game_tag, replay};
use gpui::{
    AnyElement, ClickEvent, Context, Div, Entity, FontWeight, ObjectFit, Rgba, Role, SharedString, Stateful, Toggled,
    Window, div, img, linear_color_stop, linear_gradient, prelude::*, px, relative, retain_all, transparent_black,
};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use unisic_history::filter::{Filter, game_thumbnail};

// Listy combo z ClipsPage.qml.
const LENGTHS: &[&str] = &["10 s", "15 s", "30 s", "60 s", "120 s", "300 s", "600 s", "1800 s", "3600 s"];
const SOURCES: &[&str] = &["Whole screen", "Game window"];
const AUTO: &[&str] = &["Off", "When Unisic starts", "While a game is running"];
const STYLES: &[&str] = &["Pill", "Compact", "Dot", "Colored", "Card", "At the top edge"];
const FRAMES: &[&str] = &["As recorded", "16:9", "9:16", "1:1"];
const SIZES: &[&str] = &["As recorded", "1080p", "720p", "480p"];
// The value each combo entry stores, in the order of the lists above.
const SOURCE_IDS: &[&str] = &["screen", "window"];
const AUTO_IDS: &[&str] = &["off", "launch", "game"];
const STYLE_IDS: &[&str] = &["pill", "compact", "dot", "tinted", "card", "edge"];
const FRAME_IDS: &[&str] = &["original", "16:9", "9:16", "1:1"];
const SIZE_IDS: [i32; 4] = [0, 1080, 720, 480];

// A combo's entry as ClipsPage.qml's qsTr gives it; the lengths and sizes are not translated there.
fn option(source: &'static str) -> &'static str {
    trc("ClipsPage", source)
}

pub struct ClipsPage {
    // The capture history; the Clips strip shows its saved clips.
    history: Entity<Vec<unisic_history::Entry>>,
    /// A game's file tag: Recordings and Clips show its files only; "" for all.
    game_filter: String,
    // y obu RecentStrip wzgledem kolumny, z poprzedniej klatki (sessionSection.y w QML)
    strip_tops: [f32; 2],
    // RecentStrip's minute timer, stopped with the page.
    _ages: gpui::Task<()>,
}

impl ClipsPage {
    pub fn new(history: Entity<Vec<unisic_history::Entry>>, cx: &mut Context<Self>) -> Self {
        cx.observe(&history, |_, _, cx| cx.notify()).detach();
        let replay = replay::replay(cx);
        cx.observe(&replay, |_, _, cx| cx.notify()).detach();
        let games = page_record::game::games(cx);
        cx.observe(&games, |_, _, cx| cx.notify()).detach();
        Self { history, game_filter: String::new(), strip_tops: [0.; 2], _ages: minute_redraw(cx) }
    }

    fn aside(&self, window: &Window, cx: &mut Context<Self>, compact: bool) -> Stateful<Div> {
        let combo_w = |entries: &[&'static str], least: f32| {
            let m = entries
                .iter()
                .map(|e| text_width(window, option(e), 14., FontWeight::NORMAL, None))
                .fold(0., f32::max);
            (m.ceil() + 50.).max(least)
        };
        // A combo over a setting that stores one of `ids`.
        let combo = |id: &'static str, label: &'static str, options: &'static [&'static str], name: &'static str, ids: &'static [&'static str]| {
            let at = settings::word_at(ids, &settings::text(cx, name));
            combo_box(id, options, at)
                .label(|_, o| option(o))
                .inert(id == "style" && !settings::flag(cx, "clipIndicator"))
                .on_select(move |&ix: &usize, _, cx| settings::set(cx, name, ids[ix]))
                .aria_label(arg(tr("%1: %2"), &[&label, &option(options[at])]))
        };
        let combo_row = |id, label, options, name, ids, w: f32| inspector_row(label, "", combo(id, label, options, name, ids).w(px(w)));
        let switch = |id: &'static str, label: &'static str, name: &'static str| {
            inspector_row(
                label,
                "",
                mini_switch(id, settings::flag(cx, name)).aria_label(label).on_click(|_: &ClickEvent, _, cx| settings::toggle(cx, name)),
            )
        };
        let size = SIZE_IDS.iter().position(|&v| v == settings::int(cx, "clipShortSide")).unwrap_or(0);

        inspector("clipsAside")
            .aria_label(tr("Clip options"))
            .child(
                inspector_section(compact, true)
                    .child(section_label(tr("Instant replay")).id("replayHeading").role(Role::Heading))
                    .child(inspector_row(
                        tr("Clip length"),
                        "",
                        settings::value_combo("length", cx, "instantReplaySeconds", LENGTHS).w(px(104.)),
                    ))
                    .child(combo_row(
                        "source",
                        tr("What to record"),
                        SOURCES,
                        "clipSource",
                        SOURCE_IDS,
                        combo_w(SOURCES, 150.),
                    ))
                    .child(labeled(tr("Start instant replay automatically"), combo("auto", tr("Start instant replay automatically"), AUTO, "instantReplayAuto", AUTO_IDS).w_full()))
                    .child(switch("systemAudio", tr("System audio in clips"), "clipSystemAudio"))
                    .child(switch("mic", tr("Microphone in clips"), "clipMicrophone"))
                    .child(switch("tracks", tr("Separate audio tracks"), "separateAudioTracks"))
                    .child(switch("osd", tr("Instant replay messages"), "clipIndicator"))
                    .child(
                        combo_row(
                            "style",
                            tr("Indicator style"),
                            STYLES,
                            "clipIndicatorStyle",
                            STYLE_IDS,
                            combo_w(STYLES, 104.),
                        )
                        .map(|r| if settings::flag(cx, "clipIndicator") { r } else { disabled(r, 0.5) }),
                    )
                    .child(switch("session", tr("Keep the whole session"), "clipKeepSession")),
            )
            .child(inspector_divider())
            .child(
                inspector_section(compact, false)
                    .child(section_label(tr("Clip editor")))
                    .child(switch("openReplay", tr("Open saved clips in the editor"), "clipOpenReplay"))
                    .child(combo_row(
                        "frame",
                        tr("Default aspect ratio"),
                        FRAMES,
                        "clipAspect",
                        FRAME_IDS,
                        combo_w(FRAMES, 130.),
                    ))
                    .child(inspector_row(
                        tr("Default clip size"),
                        "",
                        combo_box("size", SIZES, size)
                            .label(|_, o| option(o))
                            .on_select(|&ix: &usize, _, cx| settings::set(cx, "clipShortSide", SIZE_IDS[ix]))
                            .aria_label(arg(tr("%1: %2"), &[&tr("Default clip size"), &option(SIZES[size])]))
                            .w(px(combo_w(SIZES, 130.))),
                    ))
                    .child(button("allClipSettings", tr("All clip settings"), "", Variant::Tonal, true).w_full().on_click(|_, window, cx| open_settings("Clips", "", window, cx))),
            )
    }
}

impl Render for ClipsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lh = qt_line(window);
        let (page_w, page_h) = page_size(window);
        let w = (page_w - INSPECTOR_W - 2. * 40.).max(0.);
        let compact = page_h < 760. || w < 3. * 200. + 2. * 14.;
        let col_y = if compact { 20. } else { 28. };
        let spacing = if compact { 18. } else { 30. };
        let (active, clip_secs, pending) = {
            let r = replay::replay(cx);
            let r = r.read(cx);
            (r.active(), r.clip_seconds(cx), r.length_pending(cx))
        };
        let pending = pending && replay::waits_for_window(cx);
        let chosen_secs = settings::int(cx, "instantReplaySeconds").max(0) as u32;
        let len = length_label(clip_secs);
        let available = page_record::available(cx);

        let lede: SharedString = if !available {
            tr("Instant replay is unavailable: this desktop has no ScreenCast portal backend, so nothing can hand Unisic the screen.").into()
        } else if active && pending {
            arg(tr("Instant replay is running and keeps the last %1 (%2 once another window is in front). Save a clip when something worth keeping happens."), &[&len, &length_label(chosen_secs)])
            .into()
        } else if active {
            arg(tr("Instant replay is running and keeps the last %1. Save a clip when something worth keeping happens."), &[&len]).into()
        } else {
            tr("Instant replay keeps the last moments of the screen in the background. Start it, then save a clip after the moment happened.").into()
        };

        let cell_w = ((w - 2. * 14.) / 3.).floor();
        let tiles = [
            action_tile(
                "replayToggle",
                Tile {
                    icon: if active { "stop" } else { "media-record" },
                    icon_color: rgb(if active { DANGER } else { REC_DOT }),
                    title: if active { tr("Stop replay") } else { trc("ClipsPage", "Start replay") },
                    sub: (if active { tr("Running") } else { trc("ClipsPage", "Off") }).into(),
                    hotkey: settings::keys(cx, "hotkeyReplayToggle"),
                    enabled: active || available,
                },
                cell_w,
                compact,
                window,
            )
            .when(active || available, |tile| {
                tile.on_click(cx.listener(move |_, _: &ClickEvent, _, cx| if active { replay::stop(cx) } else { replay::start(cx) }))
            }),
            action_tile(
                "saveClip",
                Tile {
                    icon: "document-save",
                    icon_color: rgb(ACCENT),
                    title: tr("Save clip"),
                    sub: arg(tr("The last %1"), &[&len]).into(),
                    hotkey: settings::keys(cx, "hotkeyInstantReplay"),
                    enabled: active,
                },
                cell_w,
                compact,
                window,
            )
            .when(active, |tile| tile.on_click(cx.listener(|_, _: &ClickEvent, _, cx| replay::save(cx)))),
            action_tile(
                "editClip",
                Tile {
                    icon: "line-film",
                    icon_color: rgb(ACCENT),
                    title: tr("Edit a clip"),
                    sub: tr("Cut any recording").into(),
                    hotkey: settings::keys(cx, "hotkeyTrimVideo"),
                    enabled: true,
                },
                cell_w,
                compact,
                window,
            )
            // AppContext::openFileForEditing("video"): the file dialog, then openPath's router.
            .on_click(|_, _, cx| page_edit::open::open_dialog(page_edit::open::OpenKind::Video, cx)),
        ];
        let now = unisic_history::label::Zoned::now();
        let games = settings::get(cx).games();
        let playing = page_record::game::name(cx);
        let entries = self.history.clone();
        // Clips are deleted and shared from here, without looking them up in the History.
        let act: RecentAct = Rc::new(move |act, file, cx| match act {
            FileAct::Float => page_capture::preview::open(file, cx),
            FileAct::Copy => page_capture::files::copy_file(file.into(), cx),
            FileAct::Upload => page_capture::upload::upload_file(file, cx),
            FileAct::Delete => {
                let entry = entries.read(cx).iter().find(|e| e.file == file).cloned();
                page_capture::delete(entry.into_iter().collect(), entries.clone(), cx);
            }
        });
        let keep_sessions = settings::flag(cx, "clipKeepSession");
        let (sessions, clips, thumbs, no_sessions) = {
            let history = self.history.read(cx);
            let strip = |kind: &str| -> Vec<Recent> {
                let filter = Filter { kind: kind.into(), game: self.game_filter.clone(), ..Filter::default() };
                let tile = |e: &unisic_history::Entry| Recent { name: tile_name(&e.file).into(), act: Some(act.clone()), ..recent_item(e, &now) };
                history.iter().filter(|e| filter.accepts(e)).map(tile).collect()
            };
            let thumbs: Vec<Option<PathBuf>> = games.iter().map(|(name, ..)| game_thumbnail(history, &game_tag(name)).map(Path::to_path_buf)).collect();
            // Whatever game is picked: with one picked the section stays and says it is empty.
            let no_sessions = !keep_sessions && !history.iter().any(|e| e.category() == "session");
            (strip("session"), strip("replay"), thumbs, no_sessions)
        };
        // A tile to the trim window through openPath's router (openToEdit); the link to History.
        let open = |items: &[Recent]| {
            let files: Vec<_> = items.iter().map(|r| r.file.clone()).collect();
            move |item: Option<usize>, window: &mut Window, cx: &mut gpui::App| match item {
                Some(i) => {
                    if let Some(file) = &files[i] {
                        page_edit::open::open_path(file.to_path_buf(), cx);
                    }
                }
                None => page_record::open_history(window, cx),
            }
        };
        let (open_session, open_clip) = (open(&sessions), open(&clips));

        let played_note = if !playing.is_empty() {
            Some(arg(tr("Playing now: %1. Clips and sessions are named after it."), &[&playing]))
        } else if games.is_empty() {
            Some(if settings::text(cx, "instantReplayAuto") == "game" || active {
                tr("No game seen yet. Games from Steam, Proton launchers, GameMode and cloud gaming apps show up here.").into()
            } else {
                tr("Games are looked for while instant replay runs, or all the time with Start instant replay automatically set to While a game is running.").into()
            })
        } else {
            None
        };
        let per_row = ((w + 10.) / 160.).floor().max(1.);
        let card_w = ((w - (per_row - 1.) * 10.) / per_row).floor();
        let none = games.is_empty();
        let cards: Vec<_> = games
            .into_iter()
            .zip(thumbs)
            .take(per_row as usize)
            .enumerate()
            .map(|(i, ((name, when, cover), fallback))| {
                let tag = game_tag(&name);
                let checked = !self.game_filter.is_empty() && self.game_filter == tag;
                game_card(i, &name, when, &cover, fallback, card_w, checked, lh).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.game_filter = if checked { String::new() } else { tag.clone() };
                    cx.notify();
                }))
            })
            .collect();

        let [top1, top2] = self.strip_tops;
        let sessions_empty = if keep_sessions {
            tr("Every instant replay session is saved here when it stops. Click one to cut clips from it.")
        } else {
            tr("Turn on Keep the whole session to save every instant replay session here and cut clips from it later.")
        };

        let col = div()
            .flex()
            .flex_col()
            .px(px(40.))
            .pt(px(col_y))
            .pb(px(col_y))
            .gap(px(spacing))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(page_title(trc("ClipsPage", "Clips")))
                    .child(div().text_size(px(13.)).text_color(if available {
                        TEXT_SECONDARY.rgba()
                    } else {
                        rgb(DANGER)
                    }).child(lede)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(section_label(tr("Instant replay")))
                    .child(div().flex().gap(px(14.)).children(tiles)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(section_label(tr("Recently played")))
                    .children(played_note.map(|t| {
                        div().text_size(px(13.)).text_color(TEXT_SECONDARY).child(t)
                    }))
                    .when(!none, |d| d.child(div().image_cache(retain_all("covers")).flex().gap(px(10.)).children(cards))),
            )
            .children((!no_sessions).then(|| recent_strip_on(
                "clipsSessionGrid",
                tr("Recordings"),
                tr("Session recordings"),
                sessions_empty,
                &sessions,
                w,
                // pol tego, co zostaje; klipy ponizej biora reszte
                (page_h - 2. * col_y - top1 - spacing) / 2.,
                lh,
                open_session,
            )))
            .child(recent_strip_on(
                "clipsRecentGrid",
                trc("ClipsPage", "Clips"),
                tr("Recent clips"),
                tr("Saved clips show up here. Click one to cut it."),
                &clips,
                w,
                page_h - 2. * col_y - top2,
                lh,
                open_clip,
            ));

        div()
            .size_full()
            .flex()
            .line_height(relative(lh))
            .child(
                div()
                    .id("clipsPageFlick")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .child(watch_tops(col, cx, [3, if no_sessions { 3 } else { 4 }], |p: &mut Self| &mut p.strip_tops)),
            )
            .child(self.aside(window, cx, compact))
    }
}

/// In seconds, as the length control in the inspector says it.
fn length_label(s: u32) -> String {
    arg(tr("%1 s"), &[&s])
}

/// The game's part of a replay or session file name, "Hades II · 20:00"; any other name
/// (a renamed or cut clip) stays as it is. A trailing "-64" stays: it may be the game's own.
fn tile_name(file: &Path) -> String {
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let parsed = || {
        let rest = name.strip_prefix("Unisic_Replay_").or_else(|| name.strip_prefix("Unisic_Session_"))?;
        let (stem, ext) = rest.rsplit_once('.')?;
        // "2026-01-01_20-00-00", then "-<n>" on a clash, then "_<game>".
        let stamp = "dddd-dd-dd_dd-dd-dd";
        let stamped = stem.len() >= stamp.len() && stem.bytes().zip(stamp.bytes()).all(|(c, s)| if s == b'd' { c.is_ascii_digit() } else { c == s });
        if ext.is_empty() || !ext.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || !stamped {
            return None;
        }
        let mut tail = &stem[stamp.len()..];
        if let Some(after) = tail.strip_prefix('-') {
            let n = after.bytes().take_while(u8::is_ascii_digit).count();
            if n == 0 {
                return None;
            }
            tail = &after[n..];
        }
        let game = tail.strip_prefix('_').filter(|g| !g.is_empty())?;
        Some(format!("{game} · {}:{}", &stem[11..13], &stem[14..16]))
    };
    parsed().unwrap_or(name)
}

/// GameCard.qml: the game's picture, else the newest clip's thumbnail, else a tint of
/// the palette with the name's first letter; a game's icon sits whole above the name.
#[allow(clippy::too_many_arguments)]
fn game_card(
    ix: usize,
    name: &str,
    when: String,
    cover: &str,
    fallback: Option<PathBuf>,
    width: f32,
    checked: bool,
    lh: f32,
) -> Animated<Stateful<Div>> {
    // Naglowek Steama ma 460x215.
    let h = (width * 215. / 460.).round();
    let name_h = 12. * lh;
    let letter: String = name.chars().next().into_iter().flat_map(char::to_uppercase).collect();
    // What shows when the picture is missing or will not load.
    let behind = move || -> AnyElement {
        div()
            .absolute()
            .size_full()
            .child(
                div()
                    .absolute()
                    .size_full()
                    .pb(px(name_h))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px((h * 0.42).round()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(alpha(TEXT_PRIMARY, 0.55))
                    .child(letter.clone()),
            )
            .children(fallback.clone().map(|f| img(f).absolute().size_full().rounded(px(10.)).object_fit(ObjectFit::Cover)))
            .into_any_element()
    };
    let picture = if cover.is_empty() {
        behind()
    } else if cover.ends_with("-icon.png") {
        let (top, bottom) = ((h * 0.12).round(), name_h + 14. + (h * 0.06).round());
        img(PathBuf::from(cover))
            .absolute()
            .top(px(top))
            .w(px(width))
            .h(px((h - top - bottom).max(0.)))
            .object_fit(ObjectFit::Contain)
            .with_fallback(behind)
            .into_any_element()
    } else {
        img(PathBuf::from(cover)).absolute().size_full().rounded(px(10.)).object_fit(ObjectFit::Cover).with_fallback(behind).into_any_element()
    };
    div()
        .id(("game", ix))
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(h))
        .cursor_pointer()
        .role(Role::CheckBox)
        .aria_label(name)
        .aria_description(arg(tr("Last played %1"), &[&when]))
        .aria_toggled(if checked { Toggled::True } else { Toggled::False })
        .child(
            div()
                .absolute()
                .size_full()
                .rounded(px(10.))
                .overflow_hidden()
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(alpha(ACCENT, 0.38), 0.),
                    linear_color_stop(alpha(TERTIARY, 0.55), 1.),
                ))
                .child(picture)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(name_h + 14.))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(transparent_black(), 0.),
                            linear_color_stop(Rgba { a: 0.88, ..REC_BADGE_BG.rgba() }, 1.),
                        )),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .right(px(8.))
                        .bottom(px(8.))
                        .truncate()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(REC_BADGE_TEXT))
                        .child(name.to_owned()),
                ),
        )
        .child(
            div()
                .id("edge")
                .absolute()
                .size_full()
                .rounded(px(10.))
                .when(checked, |d| d.border_2().border_color(rgb(ACCENT)))
                .when(!checked, |d| d.border_1().border_color(alpha(ACCENT, 0.14)))
                .hover_fade(move |s| if checked { s } else { s.bg(alpha(TEXT_PRIMARY, 0.06)).border_color(alpha(ACCENT, 0.40)) }),
        )
        // GameCard: activeFocusOnTab, Space / Enter toggle, UFocusRing inset -4 on a square Item.
        .ease_to(("game", ix), 0., ANIM_FAST, LINEAR, |d, _| d)
        .tab_stop(-4., 4.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tile_names_the_game_and_the_time() {
        let name = |f: &str| tile_name(Path::new(f));
        assert_eq!(name("/c/Unisic_Session_2026-01-01_20-00-00_Hades II.mp4"), "Hades II · 20:00");
        assert_eq!(name("Unisic_Replay_2026-01-01_20-05-09-2_Doom-64.mp4"), "Doom-64 · 20:05");
        assert_eq!(name("Unisic_Replay_2026-01-01_20-05-09_Celeste-trimmed.mp4"), "Celeste-trimmed · 20:05");
        for kept in ["Unisic_Replay_2026-01-01_20-05-09.mp4", "Unisic_Replay_2026-01-01_20-05-09-2.mp4", "my clip.mp4", "Unisic_Replay_2026-01-01_20-05_x.mp4", "Unisic_Replay_2026-01-01_20-05-09_.mp4"] {
            assert_eq!(name(kept), kept);
        }
    }

    struct Cards(Vec<usize>);

    impl Render for Cards {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().flex().children((0..2).map(|i| {
                game_card(i, "Hades II", String::new(), "", None, 150., false, 1.3).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.0.push(i);
                    cx.notify();
                }))
            }))
        }
    }

    // GameCard.qml: Tab reaches each card, Space and Enter toggle the focused one.
    #[gpui::test]
    fn tab_reaches_the_game_cards_and_enter_or_space_toggles(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, _| Cards(vec![]));
        for key in ["enter", "space"] {
            cx.update(|window, cx| window.focus_next(cx));
            cx.run_until_parked();
            cx.simulate_keystrokes(key);
            cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse(key).unwrap() });
        }
        assert_eq!(view.read_with(cx, |v, _| v.0.clone()), [0, 1]);
    }
}
