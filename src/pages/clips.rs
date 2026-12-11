// Clips: instant replay i to, co z niego wychodzi. Uklad 1:1 z unisic/qml/pages/ClipsPage.qml.
// Prymitywy na dole pliku sa pub(super), bo uzywa ich tez edit.rs; docelowo ida do kit.rs.
use crate::kit::icon;
use crate::theme::*;
use gpui::{
    ClickEvent, Context, Div, ElementId, FontWeight, Rgba, Role, SharedString, Stateful, TextRun,
    Toggled, Window, div, linear_color_stop, linear_gradient, prelude::*, px, relative, rgb, rgba,
    transparent_black,
};

// Przykladowe wartosci w miejscu App i App.settings (domyslne z unisic/src/Settings.h).
const RECORDING_AVAILABLE: bool = true;
const REPLAY_ACTIVE: bool = false;
const REPLAY_SECONDS: u32 = 30;
const REPLAY_AUTO: &str = "off";
const CURRENT_GAME: &str = "";
const HOTKEY_INSTANT_REPLAY: &[&str] = &["Meta", "Shift", "I"];
// clips/recentGames, najnowsze pierwsze: nazwa i "Last played".
const GAMES: [(&str, &str); 4] = [
    ("Hades II", "11/28/26, 9:42 PM"),
    ("Baldur's Gate 3", "11/27/26, 8:15 PM"),
    ("Cyberpunk 2077", "11/25/26, 10:03 PM"),
    ("Stardew Valley", "11/22/26, 6:30 PM"),
];

pub struct ClipsPage {
    system_audio: bool,
    microphone: bool,
    indicator: bool,
    keep_session: bool,
    open_replay: bool,
    game_filter: Option<&'static str>,
    // y obu RecentStrip wzgledem kolumny, z poprzedniej klatki (sessionSection.y w QML)
    strip_tops: [f32; 2],
}

impl ClipsPage {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self {
            system_audio: true,
            microphone: false,
            indicator: true,
            keep_session: false,
            open_replay: false,
            game_filter: None,
            strip_tops: [0.; 2],
        }
    }

    fn aside(&self, window: &Window, cx: &Context<Self>, compact: bool) -> Stateful<Div> {
        let combo_w = |entries: &[&'static str], least: f32| {
            let m = entries
                .iter()
                .map(|e| text_width(window, e, 14., FontWeight::NORMAL, None))
                .fold(0., f32::max);
            (m.ceil() + 50.).max(least)
        };
        let switch = |id: &'static str, label: &'static str, on: bool, flip: fn(&mut Self)| {
            inspector_row(
                label,
                true,
                mini_switch(id, label, on).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    flip(this);
                    cx.notify();
                })),
            )
        };

        inspector("clipsAside", "Clip options")
            .child(
                inspector_section(compact, true)
                    .child(section_label("Instant replay").id("replayHeading").role(Role::Heading))
                    .child(inspector_row(
                        "Replay length",
                        true,
                        combo("length", "Replay length", length_label(REPLAY_SECONDS), Some(104.), true),
                    ))
                    .child(inspector_row(
                        "What to record",
                        true,
                        combo(
                            "source",
                            "What to record",
                            "Whole screen",
                            Some(combo_w(&["Whole screen", "Game window"], 150.)),
                            true,
                        ),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .child("Start automatically"),
                            )
                            .child(combo("auto", "Start automatically", "Off", None, true)),
                    )
                    .child(switch("systemAudio", "Record system audio", self.system_audio, |p| {
                        p.system_audio = !p.system_audio
                    }))
                    .child(switch("mic", "Record microphone", self.microphone, |p| {
                        p.microphone = !p.microphone
                    }))
                    .child(switch("osd", "On-screen indicator", self.indicator, |p| {
                        p.indicator = !p.indicator
                    }))
                    .child(inspector_row(
                        "Indicator style",
                        self.indicator,
                        combo(
                            "style",
                            "Indicator style",
                            "Pill",
                            Some(combo_w(&["Pill", "Compact", "Dot", "Tinted"], 104.)),
                            self.indicator,
                        ),
                    ))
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
                    .child(inspector_row(
                        "Default frame",
                        true,
                        combo(
                            "frame",
                            "Default frame",
                            "As recorded",
                            Some(combo_w(&["As recorded", "16:9", "9:16", "1:1"], 130.)),
                            true,
                        ),
                    ))
                    .child(inspector_row(
                        "Default clip size",
                        true,
                        combo(
                            "size",
                            "Default clip size",
                            "As recorded",
                            Some(combo_w(&["As recorded", "1080p", "720p", "480p"], 130.)),
                            true,
                        ),
                    ))
                    .child(tonal_button("allClipSettings", "All clip settings")),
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
        let len = length_label(REPLAY_SECONDS);

        let lede: SharedString = if !RECORDING_AVAILABLE {
            "Instant replay is unavailable: this desktop has no ScreenCast portal backend, so nothing can hand Unisic the screen.".into()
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
            ),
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
            ),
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
            ),
        ];

        let played_note = if CURRENT_GAME != "" {
            Some(format!("Playing now: {CURRENT_GAME}. Clips and sessions are named after it."))
        } else if GAMES.is_empty() {
            Some(if REPLAY_AUTO == "game" || REPLAY_ACTIVE {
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
                        rgba(TEXT_SECONDARY)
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
                        div().text_size(px(13.)).text_color(rgba(TEXT_SECONDARY)).child(t)
                    }))
                    .when(!GAMES.is_empty(), |d| d.child(div().flex().gap(px(10.)).children(cards))),
            )
            .child(recent_strip(
                "clipsSessionGrid",
                "Recordings",
                "Session recordings",
                sessions_empty,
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
                w,
                page_h - 2. * col_y - top2,
                lh,
            ));

        // Slot strony w main.rs nie ma min_w_0, wiec niezawiniety tekst poszerzalby strone poza okno.
        div()
            .w(px(page_w))
            .h(px(page_h))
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
                            linear_color_stop(alpha(REC_BADGE_BG, 0.88), 1.),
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

// UButton, wariant tonal, compact.
fn tonal_button(id: &'static str, text: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .h(px(34.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(17.))
        .bg(rgb(TERTIARY))
        .border_1()
        .border_color(rgba(DIVIDER))
        .hover(|s| s.bg(rgb(TERTIARY_LIGHTER)))
        .cursor_pointer()
        .role(Role::Button)
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(TEXT_PRIMARY))
        .child(text)
}

// Tokeny Theme.qml (paleta "unisic") brakujace w src/theme.rs.
pub(super) const BACKGROUND: u32 = 0x100E2C;
pub(super) const BACKGROUND_DEEP: u32 = 0x0B0921;
pub(super) const SURFACE: u32 = 0x1E1B4A;
pub(super) const SURFACE_TOP: u32 = 0x252158;
pub(super) const SURFACE_HI: u32 = 0x221F52;
pub(super) const TEXT_PRIMARY: u32 = 0xF3F0FA;
// textSecondary, textTertiary i divider to textPrimary z alfa 0.62, 0.40 i 0.12 (RGBA)
pub(super) const TEXT_SECONDARY: u32 = 0xF3F0FA9E;
pub(super) const TEXT_TERTIARY: u32 = 0xF3F0FA66;
pub(super) const DIVIDER: u32 = 0xF3F0FA1F;
pub(super) const TEXT_ON_ACCENT: u32 = 0x1B1834;
const DANGER: u32 = 0xFF6B81;
const REC_DOT: u32 = 0xFF4D4D;
// recBadgeBg ma alfa 0.78, ale GameCard i tak podmienia ja przez Theme.alpha
const REC_BADGE_BG: u32 = 0x000000;
const REC_BADGE_TEXT: u32 = 0xFFFFFF;
pub(super) const SWATCHES: [u32; 7] =
    [0xFF4757, 0xFFD84D, 0x2ED573, 0x1E90FF, 0xC8ACD6, 0xFFFFFF, 0x17153B];
// Qt.lighter(accent, 1.12) i Qt.lighter(tertiary, 1.12): hover Link i UButton tonal
const ACCENT_LIGHTER: u32 = 0xDFC0EF;
const TERTIARY_LIGHTER: u32 = 0x4B449B;

// shortcut: "monospace" z QML; gpui na Linuksie dopasowuje rodzine dokladnie po nazwie
// i nie zna aliasu, wiec to jest to, na co fontconfig go tu rozwiazuje. Do wymiany,
// gdy kit dostanie wlasny font mono.
pub(super) const MONO: &str = "Noto Sans Mono";

pub(super) const INSPECTOR_W: f32 = 300.;

/// Theme.alpha(c, a).
pub(super) fn alpha(c: u32, a: f32) -> Rgba {
    Rgba { a, ..rgb(c) }
}

/// Rozmiar strony: okno minus naglowek 44 px i szyna 76 px z main.rs.
pub(super) fn page_size(window: &Window) -> (f32, f32) {
    let v = window.viewport_size();
    (f32::from(v.width) - 76., f32::from(v.height) - 44.)
}

/// Wysokosc linii jak w Qt Text (ascent + descent fontu), jako ulamek rozmiaru.
/// gpui trzyma descent jako liczbe ujemna, stad odejmowanie.
/// Domyslne phi() z gpui wypycha obie strony ponizej linii zgiecia przy 1060x700.
pub(super) fn qt_line(window: &Window) -> f32 {
    let ts = window.text_system();
    let id = ts.resolve_font(&window.text_style().font());
    f32::from(ts.ascent(id, px(100.)) - ts.descent(id, px(100.))) / 100.
}

/// Szerokosc tekstu w jednej linii (FontMetrics.advanceWidth).
pub(super) fn text_width(
    window: &Window,
    text: &str,
    size: f32,
    weight: FontWeight,
    family: Option<&'static str>,
) -> f32 {
    let mut font = window.text_style().font();
    font.weight = weight;
    if let Some(f) = family {
        font.family = f.into();
    }
    let run = TextRun {
        len: text.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let text = SharedString::from(text.to_string());
    f32::from(window.text_system().layout_line(text, px(size), &[run], None).width)
}

/// Zapisuje y wskazanych dzieci kolumny (wzgledem pierwszego) do pola strony
/// i odswieza ja, gdy sie zmienily. Uklad gpui znamy dopiero po klatce, wiec
/// pierwsza klatka rysuje RecentStrip z poprzednia wartoscia.
pub(super) fn watch_tops<T: 'static, const N: usize>(
    col: Div,
    cx: &Context<T>,
    children: [usize; N],
    field: fn(&mut T) -> &mut [f32; N],
) -> Div {
    let page = cx.entity().downgrade();
    col.on_children_prepainted(move |bounds, _, cx| {
        let tops = children.map(|i| f32::from(bounds[i].origin.y - bounds[0].origin.y));
        let page = page.clone();
        // notify w trakcie rysowania nie planuje nowej klatki, stad defer
        cx.defer(move |cx| {
            page.update(cx, |p, cx| {
                let old = field(p);
                if old.iter().zip(&tops).any(|(a, b)| (a - b).abs() > 0.5) {
                    *old = tops;
                    cx.notify();
                }
            })
            .ok();
        });
    })
}

/// PageTitle.qml.
pub(super) fn page_title(text: &'static str) -> Stateful<Div> {
    div()
        .id(text)
        .role(Role::Heading)
        .truncate()
        .text_size(px(26.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(TEXT_PRIMARY))
        .child(text)
}

/// SectionLabel.qml.
pub(super) fn section_label(text: &'static str) -> Div {
    div()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgba(TEXT_SECONDARY))
        .child(text.to_uppercase())
}

/// Link.qml. Padding z ujemnym marginesem powieksza pole klikniecia o 4 px jak MouseArea.
pub(super) fn link(id: &'static str, text: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .p(px(4.))
        .m(px(-4.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(ACCENT))
        .hover(|s| s.text_color(rgb(ACCENT_LIGHTER)))
        .cursor_pointer()
        .role(Role::Link)
        .child(text)
}

/// Kbd.qml: jeden klawisz skrotu.
pub(super) fn kbd(text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .h(px(22.))
        .min_w(px(22.))
        .px(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .bg(rgb(PRIMARY))
        .border_1()
        .border_color(alpha(ACCENT, 0.18))
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .font_family(MONO)
        .text_color(alpha(TEXT_PRIMARY, 0.85))
        .child(text.into())
}

pub(super) struct Tile {
    pub icon: &'static str,
    pub icon_color: Rgba,
    pub title: &'static str,
    pub sub: SharedString,
    pub hotkey: &'static [&'static str],
    pub enabled: bool,
}

/// ActionTile.qml. Ramka 1 px siedzi w gpui wewnatrz pudelka, stad paddingi o 1 mniejsze.
pub(super) fn action_tile(
    id: &'static str,
    t: Tile,
    width: f32,
    compact: bool,
    window: &Window,
) -> Stateful<Div> {
    let icon_x = if compact { 8. } else { 10. };
    let icon_w = if compact { 28. } else { 34. };
    let gap = if compact { 8. } else { 12. };
    let keys = t.hotkey.join(" ");
    let key_w = (text_width(window, &keys, 11., FontWeight::MEDIUM, Some(MONO)) + 12.).max(22.);
    // Klawisz ustepuje, zanim tytul zostalby uciety; skrot zostaje w nazwie dostepnej.
    let show_key = !keys.is_empty()
        && width - icon_x - icon_w - gap - 32. - key_w
            >= text_width(window, t.title, 13., FontWeight::SEMIBOLD, None);
    let name = if t.hotkey.is_empty() {
        format!("{}, {}", t.title, t.sub)
    } else {
        format!("{}, {}, shortcut {}", t.title, t.sub, t.hotkey.join("+"))
    };
    div()
        .id(id)
        .flex_none()
        .w(px(width))
        .h(px(56.))
        .flex()
        .items_center()
        .pl(px(icon_x - 1.))
        .pr(px(9.))
        .rounded(px(10.))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(alpha(ACCENT, 0.10))
        .role(Role::Button)
        .aria_label(name)
        .when(t.enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(rgb(SURFACE_TOP)).border_color(alpha(ACCENT, 0.32)))
        })
        .when(!t.enabled, |d| d.opacity(0.5))
        .child(
            div()
                .flex_none()
                .size(px(icon_w))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .bg(rgb(SECONDARY))
                .child(icon(t.icon, 18.).text_color(t.icon_color)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .ml(px(gap))
                .when(show_key, |d| d.mr(px(12.)))
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .child(t.title),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(rgba(TEXT_SECONDARY))
                        .child(t.sub),
                ),
        )
        .when(show_key, |d| d.child(kbd(keys)))
}

/// Inspector.qml: kolumna ustawien 300 px z wlosowa linia po lewej, przewijana osobno.
pub(super) fn inspector(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .w(px(INSPECTOR_W))
        .h_full()
        .flex()
        .flex_col()
        .bg(rgb(SURFACE))
        .border_l_1()
        .border_color(alpha(ACCENT, 0.10))
        .overflow_y_scroll()
        .role(Role::Pane)
        .aria_label(label)
}

/// Jedna sekcja inspektora (Column x: 20); pierwsza ma wiekszy gorny margines.
pub(super) fn inspector_section(compact: bool, first: bool) -> Div {
    let top = match (first, compact) {
        (true, true) => 14.,
        (true, false) => 22.,
        (false, true) => 12.,
        (false, false) => 18.,
    };
    div()
        .flex_none()
        .flex()
        .flex_col()
        .px(px(20.))
        .pt(px(top))
        .pb(px(if compact { 12. } else { 18. }))
        .gap(px(if compact { 10. } else { 14. }))
}

pub(super) fn inspector_divider() -> Div {
    div().flex_none().h(px(1.)).bg(alpha(ACCENT, 0.10))
}

/// InspectorRow.qml, uklad obok siebie: etykieta po lewej, kontrolka po prawej.
pub(super) fn inspector_row(label: &'static str, enabled: bool, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .when(!enabled, |d| d.opacity(0.5))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(TEXT_PRIMARY))
                .child(label),
        )
        .child(div().flex_none().child(control))
}

/// MiniSwitch.qml (36x20). Pole klikniecia wychodzi 6 px poza tor, jak MouseArea.
pub(super) fn mini_switch(id: &'static str, label: &'static str, checked: bool) -> Stateful<Div> {
    // Ramka 1 px zawsze (przezroczysta po wlaczeniu), wiec pozycje galki sa o 1 mniejsze niz w QML.
    let (knob, x, y) = if checked { (16., 17., 1.) } else { (14., 2., 2.) };
    div()
        .id(id)
        .flex_none()
        .p(px(6.))
        .m(px(-6.))
        .cursor_pointer()
        .role(Role::Switch)
        .aria_label(label)
        .aria_toggled(if checked { Toggled::True } else { Toggled::False })
        .child(
            div()
                .relative()
                .w(px(36.))
                .h(px(20.))
                .rounded(px(10.))
                .bg(rgb(if checked { ACCENT } else { SECONDARY }))
                .border_1()
                .border_color(if checked { alpha(ACCENT, 0.) } else { alpha(ACCENT, 0.24) })
                .child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .size(px(knob))
                        .rounded_full()
                        .bg(if checked { rgb(PRIMARY) } else { rgba(TEXT_SECONDARY) }),
                ),
        )
}

/// Zamkniete pole UComboBox / UValueCombo; lista sie nie otwiera.
pub(super) fn combo(
    id: impl Into<ElementId>,
    label: &'static str,
    value: impl Into<SharedString>,
    width: Option<f32>,
    enabled: bool,
) -> Stateful<Div> {
    let value = value.into();
    div()
        .id(id)
        .h(px(40.))
        .map(|d| match width {
            Some(w) => d.flex_none().w(px(w)),
            None => d.w_full(),
        })
        .flex()
        .items_center()
        .pl(px(13.))
        .pr(px(9.))
        .rounded(px(12.))
        .bg(rgb(SURFACE_HI))
        .border_1()
        .border_color(rgba(DIVIDER))
        .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(rgb(TERTIARY))))
        .role(Role::ComboBox)
        .aria_label(format!("{label}: {value}"))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(14.))
                .text_color(rgb(TEXT_PRIMARY))
                .child(value),
        )
        .child(icon("chevron-down", 16.).text_color(rgba(TEXT_SECONDARY)))
}

/// RecentStrip.qml bez historii: naglowek i jeden rzad pustego stanu. Wysokosc rzedu
/// liczy sie jak w QML z `available` (od gory paska do dolu widoku strony).
/// shortcut: brak backendu historii, wiec count = 0 i kafelki nie powstaja; do dopisania
/// razem z App.history.
pub(super) fn recent_strip(
    id: &'static str,
    title: &'static str,
    list_name: &'static str,
    empty: &'static str,
    width: f32,
    available: f32,
    lh: f32,
) -> Stateful<Div> {
    let spacing = 14.;
    // GridView jest szerszy o jedna przerwe: komorka to kafelek plus przerwa za nim.
    let view_w = width + spacing;
    let room = available - 12. * lh - 12.;
    let fit_cell_w = ((room - 8. - 40.) * 16. / 10.).floor();
    let mut per_row = (view_w / (150. + spacing)).floor().max(1.);
    if fit_cell_w > 80. {
        per_row = per_row.max((view_w / (fit_cell_w + spacing)).ceil().min(6.));
    }
    let cell_w = (view_w / per_row).floor() - spacing;
    let base_h = (cell_w * 10. / 16.).round() + 8. + 40.;
    div()
        .id(id)
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(section_label(title))
                .child(link("openHistory", "Open History")),
        )
        .child(
            div()
                .id("list")
                .role(Role::List)
                .aria_label(list_name)
                .h(px(base_h))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(px((width - 48.).max(0.)))
                        .text_center()
                        .text_size(px(14.))
                        .text_color(rgba(TEXT_TERTIARY))
                        .child(empty),
                ),
        )
}
