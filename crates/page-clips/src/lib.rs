// Clips: instant replay i to, co z niego wychodzi. Uklad 1:1 z unisic/qml/pages/ClipsPage.qml.
use unisic_kit::{kit::*, theme::*};
use page_capture::recent_item;
use page_edit::open::show_toast;
use page_record::replay;
use gpui::{
    ClickEvent, Context, Div, Entity, FontWeight, PathPromptOptions, Rgba, Role, SharedString, Stateful, Toggled, Window, div,
    linear_color_stop, linear_gradient, prelude::*, px, relative, rgb, transparent_black,
};

// Przykladowe wartosci w miejscu App i App.settings (domyslne z unisic/src/Settings.h).
const RECORDING_AVAILABLE: bool = true;
// Listy combo z ClipsPage.qml.
const LENGTHS: &[&str] = &["10 s", "15 s", "30 s", "60 s", "120 s", "300 s", "600 s", "1800 s", "3600 s"];
const SOURCES: &[&str] = &["Whole screen", "Game window"];
const AUTO: &[&str] = &["Off", "When Unisic starts", "While a game is running"];
const STYLES: &[&str] = &["Pill", "Compact", "Dot", "Tinted"];
const FRAMES: &[&str] = &["As recorded", "16:9", "9:16", "1:1"];
const SIZES: &[&str] = &["As recorded", "1080p", "720p", "480p"];
const CURRENT_GAME: &str = "";
const HOTKEY_INSTANT_REPLAY: &[&str] = &["Meta", "Shift", "I"];
// clips/recentGames, newest first: name and "Last played".
// shortcut: empty, because GameDetector is not ported; fill it from game detection.
const GAMES: [(&str, &str); 0] = [];

pub struct ClipsPage {
    // The capture history; the Clips strip shows its saved clips.
    history: Entity<Vec<unisic_history::Entry>>,
    indicator: bool,
    keep_session: bool,
    open_replay: bool,
    game_filter: Option<&'static str>,
    source: usize,
    auto: usize,
    style: usize,
    frame: usize,
    size: usize,
    // y obu RecentStrip wzgledem kolumny, z poprzedniej klatki (sessionSection.y w QML)
    strip_tops: [f32; 2],
}

impl ClipsPage {
    pub fn new(history: Entity<Vec<unisic_history::Entry>>, cx: &mut Context<Self>) -> Self {
        cx.observe(&history, |_, _, cx| cx.notify()).detach();
        let replay = replay::replay(cx);
        cx.observe(&replay, |_, _, cx| cx.notify()).detach();
        Self {
            history,
            indicator: true,
            keep_session: false,
            open_replay: false,
            game_filter: None,
            source: 0,
            auto: 0,
            style: 0,
            frame: 0,
            size: 0,
            strip_tops: [0.; 2],
        }
    }

    fn aside(&self, window: &Window, cx: &mut Context<Self>, compact: bool) -> Stateful<Div> {
        // instantReplaySeconds, clipSystemAudio and clipMicrophone live with the ring, which the Record page starts too.
        let (length, system_audio, microphone) = {
            let r = replay::replay(cx);
            let r = r.read(cx);
            (replay::LENGTHS.iter().position(|s| *s == r.seconds).unwrap_or(2), r.system_audio, r.microphone)
        };
        let ring = |change: fn(&mut replay::Replay, usize)| {
            cx.listener(move |_, ix: &usize, _, cx| {
                replay::replay(cx).update(cx, |r, cx| {
                    change(r, *ix);
                    cx.notify();
                });
            })
        };
        let ring_switch = |id: &'static str, label: &'static str, on: bool, flip: fn(&mut replay::Replay)| {
            inspector_row(
                label,
                "",
                mini_switch(id, on).aria_label(label).on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    replay::replay(cx).update(cx, |r, cx| {
                        flip(r);
                        cx.notify();
                    });
                })),
            )
        };
        let length_row = inspector_row(
            "Replay length",
            "",
            combo_box("length", LENGTHS, length).on_select(ring(|r, ix| r.seconds = replay::LENGTHS[ix])).aria_label(format!("Replay length: {}", LENGTHS[length])).w(px(104.)),
        );
        let audio_rows = [
            ring_switch("systemAudio", "Record system audio", system_audio, |r| r.system_audio = !r.system_audio),
            ring_switch("mic", "Record microphone", microphone, |r| r.microphone = !r.microphone),
        ];
        let combo_w = |entries: &[&'static str], least: f32| {
            let m = entries
                .iter()
                .map(|e| text_width(window, e, 14., FontWeight::NORMAL, None))
                .fold(0., f32::max);
            (m.ceil() + 50.).max(least)
        };
        let combo = |id: &'static str, label: &'static str, options: &'static [&'static str], at: usize, field| {
            combo_box(id, options, at).on_select(assign(cx, field)).aria_label(format!("{label}: {}", options[at]))
        };
        let combo_row = |id, label, options, at, field, w: f32| inspector_row(label, "", combo(id, label, options, at, field).w(px(w)));
        let switch = |id: &'static str, label: &'static str, on: bool, flip: fn(&mut Self)| {
            inspector_row(
                label,
                "",
                mini_switch(id, on).aria_label(label).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    flip(this);
                    cx.notify();
                })),
            )
        };

        inspector("clipsAside")
            .aria_label("Clip options")
            .child(
                inspector_section(compact, true)
                    .child(section_label("Instant replay").id("replayHeading").role(Role::Heading))
                    .child(length_row)
                    .child(combo_row(
                        "source",
                        "What to record",
                        SOURCES,
                        self.source,
                        |p| &mut p.source,
                        combo_w(SOURCES, 150.),
                    ))
                    .child(labeled("Start automatically", combo("auto", "Start automatically", AUTO, self.auto, |p| &mut p.auto).w_full()))
                    .children(audio_rows)
                    .child(switch("osd", "On-screen indicator", self.indicator, |p| {
                        p.indicator = !p.indicator
                    }))
                    .child(
                        combo_row(
                            "style",
                            "Indicator style",
                            STYLES,
                            self.style,
                            |p| &mut p.style,
                            combo_w(STYLES, 104.),
                        )
                        .map(|r| if self.indicator { r } else { disabled(r, 0.5) }),
                    )
                    .child(switch("session", "Keep the whole session", self.keep_session, |p| {
                        p.keep_session = !p.keep_session
                    })),
            )
            .child(inspector_divider())
            .child(
                inspector_section(compact, false)
                    .child(section_label("Clip editor"))
                    .child(switch("openReplay", "Open saved clips in the editor", self.open_replay, |p| {
                        p.open_replay = !p.open_replay
                    }))
                    .child(combo_row(
                        "frame",
                        "Default frame",
                        FRAMES,
                        self.frame,
                        |p| &mut p.frame,
                        combo_w(FRAMES, 130.),
                    ))
                    .child(combo_row(
                        "size",
                        "Default clip size",
                        SIZES,
                        self.size,
                        |p| &mut p.size,
                        combo_w(SIZES, 130.),
                    ))
                    .child(button("allClipSettings", "All clip settings", "", Variant::Tonal, true).w_full()),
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
        let (active, clip_secs, pending, chosen_secs) = {
            let r = replay::replay(cx);
            let r = r.read(cx);
            (r.active(), r.clip_seconds(), r.length_pending(), r.seconds)
        };
        #[allow(non_snake_case)]
        let REPLAY_ACTIVE = active;
        let len = length_label(clip_secs);

        let lede: SharedString = if !RECORDING_AVAILABLE {
            "Instant replay is unavailable: this desktop has no ScreenCast portal backend, so nothing can hand Unisic the screen.".into()
        } else if REPLAY_ACTIVE && pending {
            format!(
                "Instant replay is running and keeps the last {len} ({} from its next start). Save a clip when something worth keeping happens.",
                length_label(chosen_secs)
            )
            .into()
        } else if REPLAY_ACTIVE {
            format!("Instant replay is running and keeps the last {len}. Save a clip when something worth keeping happens.").into()
        } else {
            "Instant replay keeps the last moments of the screen in the background. Start it, then save a clip after the moment happened.".into()
        };

        let cell_w = ((w - 2. * 14.) / 3.).floor();
        let tiles = [
            action_tile(
                "replayToggle",
                Tile {
                    icon: if REPLAY_ACTIVE { "stop" } else { "media-record" },
                    icon_color: rgb(if REPLAY_ACTIVE { DANGER } else { REC_DOT }),
                    title: if REPLAY_ACTIVE { "Stop replay" } else { "Start replay" },
                    sub: (if REPLAY_ACTIVE { "Running" } else { "Off" }).into(),
                    hotkey: &[],
                    enabled: REPLAY_ACTIVE || RECORDING_AVAILABLE,
                },
                cell_w,
                compact,
                window,
            )
            .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| if active { replay::stop(cx) } else { replay::start(cx) })),
            action_tile(
                "saveClip",
                Tile {
                    icon: "document-save",
                    icon_color: rgb(ACCENT),
                    title: "Save clip",
                    sub: format!("The last {len}").into(),
                    hotkey: HOTKEY_INSTANT_REPLAY,
                    enabled: REPLAY_ACTIVE,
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
                    title: "Edit a clip",
                    sub: "Cut any recording".into(),
                    hotkey: &[],
                    enabled: true,
                },
                cell_w,
                compact,
                window,
            )
            // AppContext::openFileForEditing("video"): the file dialog, then the trim window.
            .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                let chosen = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Open".into()) });
                cx.spawn(async move |_, cx| {
                    if let Ok(Ok(Some(paths))) = chosen.await
                        && let Some(path) = paths.into_iter().next()
                    {
                        cx.update(|cx| page_record::trim::open(path, cx, |e, cx| show_toast(e, cx)));
                    }
                })
                .detach();
            })),
        ];
        // shortcut: a tile of the strip does nothing yet; kit's recent_strip takes no click, and
        // the original opens the trim window from it.
        let now = unisic_history::label::Zoned::now();
        let clips: Vec<Recent> = self.history.read(cx).iter().filter(|e| replay::is_clip(e)).map(|e| recent_item(e, &now)).collect();

        let played_note = if CURRENT_GAME != "" {
            Some(format!("Playing now: {CURRENT_GAME}. Clips and sessions are named after it."))
        } else if GAMES.is_empty() {
            Some(if self.auto == 2 || REPLAY_ACTIVE {
                "No game seen yet. Games from Steam, Proton launchers, GameMode and cloud gaming apps show up here.".into()
            } else {
                "Games are looked for while instant replay runs, or all the time with Start automatically set to While a game is running.".into()
            })
        } else {
            None
        };
        let per_row = ((w + 10.) / 160.).floor().max(1.);
        let card_w = ((w - (per_row - 1.) * 10.) / per_row).floor();
        let cards = GAMES.iter().take(per_row as usize).enumerate().map(|(i, &(name, when))| {
            let checked = self.game_filter == Some(name);
            game_card(i, name, when, card_w, checked, lh).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.game_filter = if checked { None } else { Some(name) };
                    cx.notify();
                },
            ))
        });

        let [top1, top2] = self.strip_tops;
        let sessions_empty = if self.keep_session {
            "Every instant replay session is saved here when it stops. Click one to cut clips from it."
        } else {
            "Turn on Keep the whole session to save every instant replay session here and cut clips from it later."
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
                    .child(page_title("Clips"))
                    .child(div().text_size(px(13.)).text_color(if RECORDING_AVAILABLE {
                        TEXT_SECONDARY
                    } else {
                        rgb(DANGER)
                    }).child(lede)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(section_label("Instant replay"))
                    .child(div().flex().gap(px(14.)).children(tiles)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(section_label("Recently played"))
                    .children(played_note.map(|t| {
                        div().text_size(px(13.)).text_color(TEXT_SECONDARY).child(t)
                    }))
                    .when(!GAMES.is_empty(), |d| d.child(div().flex().gap(px(10.)).children(cards))),
            )
            .child(recent_strip(
                "clipsSessionGrid",
                "Recordings",
                "Session recordings",
                sessions_empty,
                &[],
                w,
                // pol tego, co zostaje; klipy ponizej biora reszte
                (page_h - 2. * col_y - top1 - spacing) / 2.,
                lh,
            ))
            .child(recent_strip(
                "clipsRecentGrid",
                "Clips",
                "Recent clips",
                "Saved clips show up here. Click one to cut it.",
                &clips,
                w,
                page_h - 2. * col_y - top2,
                lh,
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
                    .child(watch_tops(col, cx, [3, 4], |p: &mut Self| &mut p.strip_tops)),
            )
            .child(self.aside(window, cx, compact))
    }
}

fn length_label(s: u32) -> String {
    if s < 60 {
        format!("{s} s")
    } else {
        format!("{} min", (s as f32 / 60.).round())
    }
}

// GameCard.qml bez obrazka: odcien palety i pierwsza litera nazwy.
fn game_card(
    ix: usize,
    name: &'static str,
    when: &'static str,
    width: f32,
    checked: bool,
    lh: f32,
) -> Stateful<Div> {
    // Naglowek Steama ma 460x215.
    let h = (width * 215. / 460.).round();
    let name_h = 12. * lh;
    let letter: String = name.chars().next().into_iter().flat_map(char::to_uppercase).collect();
    div()
        .id(("game", ix))
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(h))
        .cursor_pointer()
        .role(Role::CheckBox)
        .aria_label(name)
        .aria_description(format!("Last played {when}"))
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
                        .child(letter),
                )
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
                            linear_color_stop(Rgba { a: 0.88, ..REC_BADGE_BG }, 1.),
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
                        .child(name),
                ),
        )
        .child(
            div()
                .absolute()
                .size_full()
                .rounded(px(10.))
                .when(checked, |d| d.border_2().border_color(rgb(ACCENT)))
                .when(!checked, |d| {
                    d.border_1().border_color(alpha(ACCENT, 0.14)).hover(|s| {
                        s.bg(alpha(TEXT_PRIMARY, 0.06)).border_color(alpha(ACCENT, 0.40))
                    })
                }),
        )
}
