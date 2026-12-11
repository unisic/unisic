// Strona ustawien wg unisic/qml/pages/SettingsPage.qml: naglowek, lista kategorii
// z grupami otwartej kategorii, po prawej przewijany panel kart. Kazdy wiersz to
// dane (Row), rysowane przez jeden pomocnik jak SettingRow w QML.
use crate::kit::icon;
use crate::theme::*;
use gpui::{
    AnyElement, Context, Div, FontWeight, ScrollHandle, SharedString, Stateful, Window, div,
    linear_color_stop, linear_gradient, prelude::*, px, relative, rgb, rgba,
};
use std::collections::HashSet;

// Tokeny Theme.qml (paleta "unisic") spoza theme.rs, jako 0xRRGGBBAA dla rgba().
const SURFACE: u32 = 0x1E1B4AFF;
const SURFACE_TOP: u32 = 0x252158FF;
const SURFACE_HI: u32 = 0x221F52FF;
const TEXT_PRIMARY: u32 = 0xF3F0FAFF;
const TEXT_SECONDARY: u32 = 0xF3F0FA9E;
const TEXT_TERTIARY: u32 = 0xF3F0FA66;
const TEXT_ON_ACCENT: u32 = 0x1B1834FF;
const DIVIDER: u32 = 0xF3F0FA1F;
const DANGER: u32 = 0xFF6B81FF;
const THUMB_TOP: u32 = 0xFFFFFFFF;
const THUMB_BOTTOM: u32 = 0xDDD6ECFF;
// Theme.alpha(Theme.accent, a) dla a = 0.10, 0.14, 0.32.
const ACCENT_10: u32 = 0xC8ACD61A;
const ACCENT_14: u32 = 0xC8ACD624;
const ACCENT_32: u32 = 0xC8ACD652;

const RADIUS_S: f32 = 8.;
const RADIUS_M: f32 = 12.;
const SPACING_S: f32 = 6.;
const SPACING_M: f32 = 12.;
const SPACING_L: f32 = 20.;
const SPACING_XL: f32 = 32.;
const FONT_S: f32 = 12.;
const FONT_M: f32 = 14.;

const TABS: [(&str, &str); 9] = [
    ("General", "line-sliders"),
    ("Capture", "line-camera"),
    ("Recording", "line-record"),
    ("Clips", "line-film"),
    ("Editor", "line-pencil"),
    ("After capture", "line-send"),
    ("Notifications", "line-bell"),
    ("Appearance", "line-palette"),
    ("Hotkeys", "line-keyboard"),
];

const PANES: [&[Group]; 9] = [&[], &[], &[], &[], &[], &[], &[], &[], &[]];

#[derive(Clone, Copy)]
enum Ctl {
    None,
    Switch(bool),
    // Tekst, szerokosc (UComboBox: 220 domyslnie).
    Combo(&'static str, f32),
}

#[derive(Clone, Copy)]
struct Row {
    icon: &'static str,
    label: &'static str,
    help: &'static str,
    // Jest helpDetail: plakietka "?" przy etykiecie.
    more: bool,
    // Niepusty: wiersz niedostepny, wyszarzony, z tym powodem pod etykieta.
    off: &'static str,
    ctl: Ctl,
}

struct Group {
    title: &'static str,
    rows: &'static [Row],
}

const fn row(icon: &'static str, label: &'static str, help: &'static str, ctl: Ctl) -> Row {
    Row { icon, label, help, more: false, off: "", ctl }
}

impl Row {
    const fn more(mut self) -> Self {
        self.more = true;
        self
    }
    const fn off(mut self, hint: &'static str) -> Self {
        self.off = hint;
        self
    }
}

pub struct SettingsPage {
    tab: usize,
    // Kazdy panel trzyma swoje przewiniecie, jak Loader trzymany przy zyciu w QML.
    scroll: [ScrollHandle; 9],
    // Grupa kliknieta w liscie, dopoki panel stoi tam, gdzie ja przewinal.
    pick: Option<(usize, f32)>,
    // Przelaczniki odwrocone wzgledem domyslnych.
    flipped: HashSet<usize>,
}

impl SettingsPage {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self { tab: 0, scroll: Default::default(), pick: None, flipped: HashSet::new() }
    }

    fn header(&self) -> Div {
        let title = div()
            .flex_1()
            .min_w(px(0.))
            .mr(px(24.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .truncate()
                    .text_size(px(26.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgba(TEXT_PRIMARY))
                    .child("Settings"),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(rgba(TEXT_SECONDARY))
                    .child("Browse by category, or search every option at once."),
            );
        let search = div()
            .w(px(240.))
            .h(px(36.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(7.))
            .pl(px(12.))
            .rounded(px(RADIUS_M))
            .bg(rgba(SURFACE_HI))
            .border_1()
            .border_color(rgba(DIVIDER))
            .child(icon("magnify", 15.))
            .child(div().text_size(px(FONT_M)).text_color(rgba(TEXT_TERTIARY)).child("Search settings…"));
        div()
            .flex()
            .items_end()
            .child(title)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(search)
                    .child(header_button("folder-open", "Import"))
                    .child(header_button("document-save", "Export")),
            )
    }

    fn nav_item(&self, tab: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let (label, icon_name) = TABS[tab];
        let active = self.tab == tab;
        div()
            .id(("nav", tab))
            .h(px(36.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .pl(px(12.))
            .rounded(px(RADIUS_S))
            .when(active, |d| d.bg(rgb(SECONDARY)))
            .when(!active, |d| d.hover(|d| d.bg(rgba(SURFACE_TOP))))
            .cursor_pointer()
            .child(icon(icon_name, 16.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .mr(px(10.))
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .text_color(rgba(if active { TEXT_PRIMARY } else { TEXT_SECONDARY }))
                    .child(label),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tab = tab;
                this.pick = None;
                cx.notify();
            }))
    }

    fn nav_section(&self, ix: usize, title: &'static str, active: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(("section", ix))
            .relative()
            .h(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .pl(px(38.))
            .rounded(px(RADIUS_S))
            .hover(|d| d.bg(rgba(SURFACE_TOP)))
            .cursor_pointer()
            .when(active, |d| {
                d.child(div().absolute().left(px(28.)).top(px(6.)).w(px(2.)).h(px(18.)).rounded(px(1.)).bg(rgb(ACCENT)))
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .mr(px(10.))
                    .truncate()
                    .text_size(px(FONT_S))
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .text_color(if active { rgb(ACCENT).into() } else { rgba(TEXT_SECONDARY) })
                    .child(title),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let s = &this.scroll[this.tab];
                let (Some(item), max) = (s.bounds_for_item(ix), s.max_offset().y) else { return };
                let y = (item.top() - s.bounds().top() - px(SPACING_S)).clamp(px(0.), max);
                s.set_offset(gpui::point(px(0.), -y));
                this.pick = Some((ix, f32::from(y)));
                cx.notify();
            }))
    }

    // SettingsPage.currentSection: ostatnia grupa, ktorej tytul minal gorna tercje.
    fn current_section(&self, count: usize) -> usize {
        let s = &self.scroll[self.tab];
        let y = -s.offset().y;
        if let Some((ix, at)) = self.pick
            && (f32::from(y) - at).abs() < 1.
        {
            return ix;
        }
        if y > px(0.) && y >= s.max_offset().y - px(1.) {
            return count - 1;
        }
        let top = s.bounds().top();
        let third = s.bounds().size.height / 3.;
        (0..count)
            .take_while(|&i| s.bounds_for_item(i).is_some_and(|b| b.top() - top <= y + third))
            .last()
            .unwrap_or(0)
    }

    fn rail(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let titles: Vec<&'static str> =
            PANES[self.tab].iter().map(|g| g.title).filter(|t| !t.is_empty()).collect();
        // Jedna grupa to nie lista: nie ma miedzy czym skakac.
        let sections = if titles.len() > 1 { titles } else { vec![] };
        let current = self.current_section(sections.len().max(1));
        let mut col = div()
            .id("settings-rail")
            .w(px(200.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.));
        for tab in 0..TABS.len() {
            col = col.child(self.nav_item(tab, cx));
            if tab == self.tab {
                for (i, t) in sections.iter().enumerate() {
                    col = col.child(self.nav_section(i, t, i == current, cx));
                }
            }
        }
        col
    }

    fn pane(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let tab = self.tab;
        div()
            .id(("pane", tab))
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .ml(px(24.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll[tab])
            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
            .flex()
            .flex_col()
            .gap(px(SPACING_L))
            .pb(px(SPACING_XL))
            .children(PANES[tab].iter().enumerate().map(|(g, grp)| self.group(tab, g, grp, cx)))
    }

    fn group(&self, tab: usize, g: usize, grp: &'static Group, cx: &mut Context<Self>) -> Div {
        div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(SPACING_S))
            .when(!grp.title.is_empty(), |d| d.child(section_title(grp.title)))
            .children(grp.rows.iter().enumerate().map(|(i, r)| self.row(key(tab, g, i), r, cx)))
    }

    // SettingRow: karta z kafelkiem ikony, etykieta, opisem i kontrolka po prawej.
    fn row(&self, key: usize, r: &'static Row, cx: &mut Context<Self>) -> AnyElement {
        let on = r.off.is_empty();
        let detail = if on { r.help } else { r.off };
        let label = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgba(TEXT_PRIMARY))
                            .when(!on, |d| d.opacity(0.5))
                            .child(r.label),
                    )
                    .when(r.more || !on, |d| d.child(help_badge(key))),
            )
            .when(!detail.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(FONT_S))
                        .text_color(rgba(if on { TEXT_SECONDARY } else { DANGER }))
                        .child(detail),
                )
            });
        let tile = (!r.icon.is_empty()).then(|| {
            div()
                .size(px(32.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_S))
                .bg(rgba(ACCENT_14))
                .when(!on, |d| d.opacity(0.5))
                .child(icon(r.icon, 18.))
        });
        let ctl = self.control(key, r.ctl, on, cx);
        div()
            .w_full()
            .p(px(SPACING_M))
            .rounded(px(RADIUS_M))
            .bg(rgba(SURFACE))
            .border_1()
            .border_color(rgba(ACCENT_10))
            .child(
                div()
                    .min_h(px(44.))
                    .flex()
                    .items_center()
                    .gap(px(SPACING_M))
                    .children(tile)
                    .child(label)
                    .children(ctl),
            )
            .into_any_element()
    }

    fn control(&self, key: usize, ctl: Ctl, on: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let el = match ctl {
            Ctl::None => return None,
            Ctl::Switch(default) => {
                let checked = default != self.flipped.contains(&key);
                switch(key, checked)
                    .when(on, |d| {
                        d.on_click(cx.listener(move |this, _, _, cx| {
                            if !this.flipped.remove(&key) {
                                this.flipped.insert(key);
                            }
                            cx.notify();
                        }))
                    })
                    .into_any_element()
            }
            Ctl::Combo(text, w) => combo(key, text, w).into_any_element(),
        };
        Some(div().flex_none().when(!on, |d| d.opacity(0.5)).child(el).into_any_element())
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // shortcut: page.compact liczony z okna minus naglowek 44 px z main.rs; zmierzyc strone, gdy naglowek sie zmieni.
        let compact = window.viewport_size().height - px(44.) < px(760.);
        div()
            .size_full()
            .flex()
            .flex_col()
            .pt(px(if compact { 20. } else { 28. }))
            .px(px(40.))
            .pb(px(SPACING_L))
            .line_height(relative(1.3))
            .child(self.header())
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .mt(px(if compact { 18. } else { 24. }))
                    .flex()
                    .child(self.rail(cx))
                    .child(self.pane(cx)),
            )
    }
}

fn key(tab: usize, g: usize, i: usize) -> usize {
    tab * 1_000_000 + g * 1_000 + i
}

// SectionLabel: 11 px, pogrubione, wersalikami; 12 px do pierwszej karty.
fn section_title(text: &'static str) -> Div {
    div()
        .pb(px(12. - SPACING_S))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgba(TEXT_SECONDARY))
        .child(text.to_uppercase())
}

// unisic/qml/components/HeaderButton.qml
fn header_button(icon_name: &'static str, text: &'static str) -> Stateful<Div> {
    div()
        .id(text)
        .h(px(36.))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(14.))
        .rounded(px(8.))
        .bg(rgba(SURFACE))
        .border_1()
        .border_color(rgba(ACCENT_14))
        .hover(|d| d.bg(rgba(SURFACE_TOP)).border_color(rgba(ACCENT_32)))
        .cursor_pointer()
        .child(icon(icon_name, 16.))
        .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(rgba(TEXT_PRIMARY)).child(text))
}

fn help_badge(key: usize) -> Stateful<Div> {
    div()
        .id(("help", key))
        .size(px(16.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(rgba(TEXT_TERTIARY))
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgba(TEXT_TERTIARY))
        .hover(|d| d.bg(rgb(ACCENT)).border_color(rgb(ACCENT)).text_color(rgba(TEXT_ON_ACCENT)))
        .cursor_pointer()
        .child("?")
}

// unisic-kit USwitch: 50x30, kciuk 24 px z gradientem.
fn switch(key: usize, checked: bool) -> Stateful<Div> {
    div()
        .id(("switch", key))
        .w(px(50.))
        .h(px(30.))
        .p(px(2.))
        .flex()
        .items_center()
        .when(checked, |d| d.justify_end())
        .rounded_full()
        .border_1()
        .bg(if checked { rgb(ACCENT).into() } else { rgba(SURFACE_HI) })
        .border_color(if checked { rgb(ACCENT).into() } else { rgba(DIVIDER) })
        .cursor_pointer()
        .child(div().size(px(24.)).rounded_full().bg(linear_gradient(
            180.,
            linear_color_stop(rgba(THUMB_TOP), 0.),
            linear_color_stop(rgba(THUMB_BOTTOM), 1.),
        )))
}

// unisic-kit UComboBox, zamkniety.
fn combo(key: usize, text: &'static str, w: f32) -> Stateful<Div> {
    div()
        .id(("combo", key))
        .w(px(w))
        .h(px(40.))
        .flex()
        .items_center()
        .pl(px(14.))
        .pr(px(10.))
        .rounded(px(RADIUS_M))
        .bg(rgba(SURFACE_HI))
        .border_1()
        .border_color(rgba(DIVIDER))
        .hover(|d| d.bg(rgb(TERTIARY)))
        .cursor_pointer()
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_size(px(FONT_M))
                .text_color(rgba(TEXT_PRIMARY))
                .child(SharedString::new_static(text)),
        )
        .child(icon("chevron-down", 16.))
}
