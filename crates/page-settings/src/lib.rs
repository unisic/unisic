// Strona ustawien wg unisic/qml/pages/SettingsPage.qml: naglowek, lista kategorii
// z grupami otwartej kategorii, po prawej przewijany panel kart. Kazdy wiersz to
// dane (Row), rysowane przez jeden pomocnik jak SettingRow w QML.
use unisic_kit::kit::icon;
use unisic_kit::theme::*;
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
const TEXT_25: u32 = 0xF3F0FA40;
const TEXT_65: u32 = 0xF3F0FAA6;
const TEXT_ON_ACCENT: u32 = 0x1B1834FF;
const DIVIDER: u32 = 0xF3F0FA1F;
const DANGER: u32 = 0xFF6B81FF;
const THUMB_TOP: u32 = 0xFFFFFFFF;
const THUMB_BOTTOM: u32 = 0xDDD6ECFF;
const MEDIA_BASE: u32 = 0x000000FF;
const BACKGROUND_DEEP: u32 = 0x0B0921FF;
// Theme.alpha(Theme.accent, a), nazwa = a w setnych.
const ACCENT_10: u32 = 0xC8ACD61A;
const ACCENT_12: u32 = 0xC8ACD61F;
const ACCENT_14: u32 = 0xC8ACD624;
const ACCENT_16: u32 = 0xC8ACD629;
const ACCENT_18: u32 = 0xC8ACD62E;
const ACCENT_32: u32 = 0xC8ACD652;
const ACCENT_45: u32 = 0xC8ACD673;
const ACCENT_55: u32 = 0xC8ACD68C;
const ACCENT_FULL: u32 = 0xC8ACD6FF;
// Qt.lighter(c, 1.12): hover przycisku UButton.
const ACCENT_LIGHTER: u32 = 0xE0C1F0FF;
const TERTIARY_LIGHTER: u32 = 0x4B449CFF;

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

const PANES: [&[Group]; 9] = [GENERAL, CAPTURE, RECORDING, CLIPS, EDITOR, AFTER_CAPTURE, NOTIFICATIONS, APPEARANCE, HOTKEYS];

#[derive(Clone, Copy)]
enum Ctl {
    None,
    Switch(bool),
    // Tekst, szerokosc (UComboBox: 220 domyslnie).
    Combo(&'static str, f32),
    // Wartosc tylko do odczytu, klikalna (wersja programu).
    Value(&'static str),
    // UButton compact: tekst, ikona, wariant, najmniejsza szerokosc.
    Button(&'static str, &'static str, Variant, f32),
    // Rzad UIconButton 34x34.
    Icons(&'static [&'static str]),
    // USlider: polozenie 0..1, szerokosc.
    Slider(f32, f32),
    // UTextField: tekst, podpowiedz, szerokosc.
    Field(&'static str, &'static str, f32),
    // Dwie kontrolki obok siebie, odstep 6 px.
    Pair(&'static Ctl, &'static Ctl),
    // Kontrolka z enabled: false, ktora QML rysuje bez zmian.
    Inert(&'static Ctl),
    // Kontrolka z enabled: false, ktora QML przygasza (UButton: 0.4).
    Off(&'static Ctl),
    // Bez karty: baner wsparcia (przycisk, ikona).
    Banner(&'static str, &'static str),
    // Bez karty: makieta podgladu; proporcja wysokosc/szerokosc albo stala wysokosc, tlo.
    Preview(f32, f32, u32),
    // Bez karty: pole sciezki na cala szerokosc i przycisk 110 px (tekst, podpowiedz, przycisk).
    PathRow(&'static str, &'static str, &'static str),
    // Bez karty: etykieta i combo w jednym rzedzie.
    Labeled(&'static str, f32),
    // Bez karty: objasnienie albo podpis pola (tekst w label, kolor).
    Note(u32),
    // Pod karta: UShortcutList z HotkeyRow (skroty po ", ").
    Keys(&'static str),
    // Bez karty: ikona 18, etykieta i kontrolka w rzedzie 40 px, albo sama kontrolka.
    Bare(&'static Ctl),
    // Jak Bare, ale kontrolka przy prawej krawedzi (anchors.right).
    End(&'static Ctl),
    // Rzad ColorDot 26 px; zaznaczony indeks.
    Dots(&'static [u32], usize),
    // Bez karty: wiersze w kolumnie z podanym odstepem.
    Stack(&'static [Row], f32),
    // Bez karty: kafle ikon zasobnika 62 px (pierwszy zaznaczony) i kafel "+".
    Tiles(usize),
    // Bez karty: podglad menu zasobnika z TRAY_MENU.
    TrayMenu,
}

#[derive(Clone, Copy, PartialEq)]
enum Variant {
    Filled,
    Tonal,
}

#[derive(Clone, Copy)]
struct Row {
    icon: &'static str,
    label: &'static str,
    help: &'static str,
    // Jest helpDetail: plakietka "?" przy etykiecie.
    more: bool,
    // available: false, wyszarzone etykieta i kontrolka.
    dim: bool,
    // Powod niedostepnosci, czerwony zamiast help.
    hint: &'static str,
    // Stopka karty pod etykieta i kontrolka (tekst objasnienia).
    foot: &'static str,
    ctl: Ctl,
}

struct Group {
    title: &'static str,
    rows: &'static [Row],
}

const fn row(icon: &'static str, label: &'static str, help: &'static str, ctl: Ctl) -> Row {
    Row { icon, label, help, more: false, dim: false, hint: "", foot: "", ctl }
}

const fn note(text: &'static str) -> Row {
    row("", text, "", Ctl::Note(TEXT_TERTIARY))
}

const fn caption(text: &'static str) -> Row {
    row("", text, "", Ctl::Note(TEXT_SECONDARY))
}

impl Row {
    const fn more(mut self) -> Self {
        self.more = true;
        self
    }
    const fn foot(mut self, text: &'static str) -> Self {
        self.foot = text;
        self
    }
    const fn dim(mut self) -> Self {
        self.dim = true;
        self
    }
    const fn off(mut self, hint: &'static str) -> Self {
        self.dim = true;
        self.hint = hint;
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
    fn current_section(&self, sections: &[(usize, &'static str)]) -> usize {
        let s = &self.scroll[self.tab];
        let y = -s.offset().y;
        if let Some((ix, at)) = self.pick
            && (f32::from(y) - at).abs() < 1.
        {
            return ix;
        }
        let first = sections.first().map_or(0, |s| s.0);
        if y > px(0.) && y >= s.max_offset().y - px(1.) {
            return sections.last().map_or(0, |s| s.0);
        }
        let top = s.bounds().top();
        let third = s.bounds().size.height / 3.;
        sections
            .iter()
            .map(|s| s.0)
            .take_while(|&c| s.bounds_for_item(c).is_some_and(|b| b.top() - top <= y + third))
            .last()
            .unwrap_or(first)
    }

    fn rail(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        // (child index in the pane, title): the untitled banner group is a pane child too.
        let titles: Vec<(usize, &'static str)> =
            PANES[self.tab].iter().enumerate().filter(|(_, g)| !g.title.is_empty()).map(|(c, g)| (c, g.title)).collect();
        // Jedna grupa to nie lista: nie ma miedzy czym skakac.
        let sections = if titles.len() > 1 { titles } else { vec![] };
        let current = self.current_section(&sections);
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
                for &(c, t) in &sections {
                    col = col.child(self.nav_section(c, t, c == current, cx));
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
        match r.ctl {
            Ctl::Banner(text, icon_name) => return banner(key, r, text, icon_name).into_any_element(),
            Ctl::Note(color) => return small_text(r.label, color).into_any_element(),
            Ctl::Preview(ratio, h, bg) => return preview(ratio, h, bg).into_any_element(),
            Ctl::PathRow(text, placeholder, label) => {
                return div()
                    .flex()
                    .items_center()
                    .gap(px(SPACING_M))
                    .child(text_field(text, placeholder, 0.).flex_1())
                    .child(button(key, label, "", Variant::Tonal, false).w(px(110.)))
                    .into_any_element();
            }
            Ctl::Bare(c) | Ctl::End(c) => {
                return div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .when(matches!(r.ctl, Ctl::End(_)), |d| d.justify_end())
                    .when(!r.label.is_empty(), |d| d.h(px(40.)))
                    .when(!r.icon.is_empty(), |d| d.child(icon(r.icon, 18.)))
                    .when(!r.label.is_empty(), |d| {
                        d.child(div().flex_1().text_size(px(FONT_M)).text_color(rgba(TEXT_PRIMARY)).child(r.label))
                    })
                    .children(self.control(key, *c, true, cx))
                    .into_any_element();
            }
            Ctl::Stack(rows, gap) => {
                return div()
                    .flex()
                    .flex_col()
                    .gap(px(gap))
                    .children(rows.iter().enumerate().map(|(i, r)| self.row(key * 8 + i, r, cx)))
                    .into_any_element();
            }
            Ctl::Tiles(n) => return tray_tiles(key, n).into_any_element(),
            Ctl::TrayMenu => return self.tray_menu(key, cx).into_any_element(),
            Ctl::Labeled(text, w) => {
                return div()
                    .flex()
                    .items_center()
                    .gap(px(SPACING_S))
                    .child(div().text_size(px(FONT_M)).text_color(rgba(TEXT_SECONDARY)).child(r.label))
                    .child(combo(key, text, w))
                    .into_any_element();
            }
            _ => {}
        }
        let on = !r.dim;
        let warn = r.dim && !r.hint.is_empty();
        let detail = if warn { r.hint } else { r.help };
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
                    .when(r.more || warn, |d| d.child(help_badge(key))),
            )
            .when(!detail.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(FONT_S))
                        .text_color(rgba(if warn { DANGER } else { TEXT_SECONDARY }))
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
        let ctl = self
            .control(key, r.ctl, on, cx)
            .map(|c| div().flex_none().when(!on, |d| d.opacity(0.5)).child(c));
        // Kontrolka szersza niz pol glowy schodzi pod etykiete, do prawej krawedzi.
        let stacked = ctl_width(r.ctl) > STACK_AT;
        let head = if stacked {
            div()
                .flex()
                .flex_col()
                .gap(px(SPACING_S))
                .child(div().flex().items_start().gap(px(SPACING_M)).children(tile).child(label))
                .child(div().flex().justify_end().children(ctl))
        } else {
            div()
                .min_h(px(44.))
                .flex()
                .items_center()
                .gap(px(SPACING_M))
                .children(tile)
                .child(label)
                .children(ctl)
        };
        div()
            .w_full()
            .p(px(SPACING_M))
            .flex()
            .flex_col()
            .gap(px(SPACING_S))
            .rounded(px(RADIUS_M))
            .bg(rgba(SURFACE))
            .border_1()
            .border_color(rgba(ACCENT_10))
            .child(head)
            .when(!r.foot.is_empty(), |d| d.child(small_text(r.foot, TEXT_TERTIARY)))
            .when_some(
                match r.ctl {
                    Ctl::Keys(list) => Some(shortcut_list(key, list)),
                    _ => None,
                },
                |d, l| d.child(l.when(!on, |d| d.opacity(0.45))),
            )
            .into_any_element()
    }

    fn tray_menu(&self, key: usize, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .max_w(px(360.))
            .p(px(SPACING_S))
            .rounded(px(RADIUS_M))
            .bg(rgba(SURFACE_HI))
            .border_1()
            .border_color(rgba(DIVIDER))
            .children(TRAY_MENU.iter().enumerate().map(|(i, &(icon_name, label, group, locked))| {
                let id = key * 32 + i;
                let shown = locked || !self.flipped.contains(&id);
                let starts = i > 0 && TRAY_MENU[i - 1].2 != group;
                div()
                    .when(starts, |d| d.child(div().mx(px(SPACING_S)).my(px(SPACING_S)).h(px(1.)).bg(rgba(DIVIDER))))
                    .child(
                        div()
                            .id(("tray", id))
                            .h(px(34.))
                            .px(px(SPACING_M))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .rounded(px(RADIUS_S))
                            .child(div().when(!shown, |d| d.opacity(0.35)).child(icon(icon_name, 18.)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(FONT_M))
                                    .text_color(rgba(TEXT_PRIMARY))
                                    .when(!shown, |d| d.line_through().opacity(0.4))
                                    .child(label),
                            )
                            .when(shown, |d| d.child(icon(if locked { "lock" } else { "checkmark" }, 16.)))
                            .when(!locked, |d| {
                                d.hover(|d| d.bg(rgba(ACCENT_18))).cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.flipped.remove(&id) {
                                        this.flipped.insert(id);
                                    }
                                    cx.notify();
                                }))
                            }),
                    )
            }))
    }

    fn control(&self, key: usize, ctl: Ctl, live: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        Some(match ctl {
            Ctl::None => return None,
            Ctl::Switch(default) => {
                let checked = default != self.flipped.contains(&key);
                switch(key, checked)
                    .when(live, |d| {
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
            Ctl::Value(text) => div()
                .id(("value", key))
                .h(px(44.))
                .flex()
                .items_center()
                .text_size(px(FONT_M))
                .text_color(rgba(TEXT_SECONDARY))
                .hover(|d| d.text_color(rgb(ACCENT)))
                .cursor_pointer()
                .child(text)
                .into_any_element(),
            Ctl::Button(text, icon_name, variant, w) => button(key, text, icon_name, variant, true).min_w(px(w)).into_any_element(),
            Ctl::Icons(names) => div()
                .flex()
                .gap(px(SPACING_S))
                .children(names.iter().enumerate().map(|(i, n)| icon_button(key * 10 + i, n, 34., 15.)))
                .into_any_element(),
            Ctl::Slider(ratio, w) => slider(ratio, w).into_any_element(),
            Ctl::Field(text, placeholder, w) => text_field(text, placeholder, w).into_any_element(),
            Ctl::Pair(a, b) => div()
                .flex()
                .items_center()
                .gap(px(SPACING_S))
                .children(self.control(key, *a, live, cx))
                .children(self.control(key, *b, live, cx))
                .into_any_element(),
            Ctl::Inert(c) => return self.control(key, *c, false, cx),
            Ctl::Off(c) => div().opacity(0.4).children(self.control(key, *c, false, cx)).into_any_element(),
            Ctl::Dots(colors, active) => div()
                .flex()
                .gap(px(6.))
                .children(colors.iter().enumerate().map(|(i, &c)| color_dot(key * 8 + i, c, i == active)))
                .into_any_element(),
            _ => return None,
        })
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // shortcut: page.compact liczony z okna minus naglowek 44 px z main.rs; zmierzyc strone, gdy naglowek sie zmieni.
        let compact = window.viewport_size().height - px(44.) < px(760.);
        // shortcut: absolute, bo slot strony w main.rs (flex_1 bez min_w/min_h 0) rosnie z trescia; zdjac, gdy powloka go ograniczy.
        div()
            .absolute()
            .inset_0()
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

// unisic-kit UButton; tonal = tertiary z ramka, filled = akcent.
fn button(key: usize, text: &'static str, icon_name: &'static str, variant: Variant, compact: bool) -> Stateful<Div> {
    let filled = variant == Variant::Filled;
    div()
        .id(("button", key))
        .h(px(if compact { 34. } else { 42. }))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.))
        .px(px(if compact { 14. } else { 20. }))
        .rounded_full()
        .bg(rgb(if filled { ACCENT } else { TERTIARY }))
        .when(!filled, |d| d.border_1().border_color(rgba(DIVIDER)))
        .hover(move |d| d.bg(rgba(if filled { ACCENT_LIGHTER } else { TERTIARY_LIGHTER })))
        .cursor_pointer()
        .text_size(px(if compact { FONT_S + 1. } else { FONT_M }))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgba(if filled { TEXT_ON_ACCENT } else { TEXT_PRIMARY }))
        .when(!icon_name.is_empty(), |d| d.child(icon(icon_name, if compact { 16. } else { 18. })))
        .child(text)
}

// unisic-kit UIconButton; podpowiedz pod wskaznikiem pominieta.
fn icon_button(key: usize, icon_name: &'static str, size: f32, icon_size: f32) -> Stateful<Div> {
    div()
        .id(("icon-button", key))
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_M))
        .hover(|d| d.bg(rgba(ACCENT_16)))
        .cursor_pointer()
        .child(icon(icon_name, icon_size))
}

// Baner "Support Unisic" na gorze panelu General.
fn banner(key: usize, r: &'static Row, text: &'static str, icon_name: &'static str) -> Div {
    div()
        .w_full()
        .p(px(SPACING_L))
        .flex()
        .items_center()
        .gap(px(SPACING_L))
        .rounded(px(RADIUS_M))
        .bg(rgba(ACCENT_12))
        .border_1()
        .border_color(rgba(ACCENT_45))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(rgba(TEXT_PRIMARY)).child(r.label))
                .child(div().text_size(px(FONT_S)).text_color(rgba(TEXT_SECONDARY)).child(r.help)),
        )
        .child(button(key, text, icon_name, Variant::Filled, false))
}

// shortcut: prog liczony dla domyslnego okna 1060 px (panel 679 px, glowa 655 px); mierzyc slot, gdy okno sie zmienia.
const STACK_AT: f32 = (655. - SPACING_M) / 2.;

// Nominalna szerokosc kontrolki; przyciski szacowane po 7 px na znak.
fn ctl_width(ctl: Ctl) -> f32 {
    match ctl {
        Ctl::Switch(_) => 50.,
        Ctl::Combo(_, w) | Ctl::Slider(_, w) | Ctl::Field(_, _, w) => w,
        Ctl::Button(t, i, _, w) => (t.len() as f32 * 7. + 28. + if i.is_empty() { 0. } else { 23. }).max(w),
        Ctl::Off(c) | Ctl::Inert(c) => ctl_width(*c),
        Ctl::Icons(n) => n.len() as f32 * (34. + SPACING_S) - SPACING_S,
        Ctl::Dots(c, _) => c.len() as f32 * 32. - 6.,
        Ctl::Pair(a, b) => ctl_width(*a) + SPACING_S + ctl_width(*b),
        _ => 0.,
    }
}
// unisic-kit ColorDot 26 px; powiekszenie 1.12 zaznaczonej kropki pominiete.
fn color_dot(id: usize, color: u32, active: bool) -> Stateful<Div> {
    div()
        .id(("dot", id))
        .size(px(26.))
        .rounded_full()
        .bg(rgb(color))
        .border(px(if active { 3. } else { 1. }))
        .border_color(if active { rgb(ACCENT).into() } else { rgba(TEXT_25) })
        .when(!active, |d| d.hover(|d| d.border_color(rgba(TEXT_65))))
        .cursor_pointer()
}

// Kafle z Flow w "System tray icon": ikona 38 px, zaznaczony ma tlo akcentu i ramke 2 px.
fn tray_tiles(key: usize, n: usize) -> Div {
    let tile = |i: usize, sel: bool| {
        div()
            .id(("tile", key * 16 + i))
            .size(px(62.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(RADIUS_M))
            .bg(rgba(if sel { ACCENT_18 } else { SURFACE_HI }))
            .border(px(if sel { 2. } else { 1. }))
            .border_color(if sel { rgb(ACCENT).into() } else { rgba(DIVIDER) })
            .cursor_pointer()
    };
    div()
        .flex()
        .flex_wrap()
        .gap(px(SPACING_S))
        .children((0..n).map(|i| tile(i, i == 0).child(icon("", 38.))))
        .child(tile(n, false).text_size(px(30.)).text_color(rgba(TEXT_SECONDARY)).child("+"))
}

fn small_text(text: &'static str, color: u32) -> Div {
    div().w_full().text_size(px(FONT_S)).text_color(rgba(color)).child(text)
}

// unisic-kit UShortcutList: czipy 32 px z krzyzykiem i obramowany przycisk dodawania.
fn shortcut_list(key: usize, list: &'static str) -> Div {
    let n = list.split(", ").filter(|s| !s.is_empty()).count();
    div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .children(list.split(", ").filter(|s| !s.is_empty()).enumerate().map(|(i, s)| {
            div()
                .id(("chip", key * 4 + i))
                .h(px(32.))
                .flex()
                .items_center()
                .gap(px(4.))
                .pl(px(10.))
                .pr(px(2.))
                .rounded(px(RADIUS_M))
                .bg(rgba(SURFACE_HI))
                .border_1()
                .border_color(rgba(DIVIDER))
                .text_size(px(FONT_S + 1.))
                .text_color(rgba(TEXT_PRIMARY))
                .child(s)
                .child(icon_button(key, "close", 20., 10.))
        }))
        .when(n < 4, |d| {
            d.child(
                div()
                    .id(("add-key", key))
                    .h(px(32.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .rounded(px(RADIUS_M))
                    .border_1()
                    .border_color(rgba(ACCENT_55))
                    .hover(|d| d.bg(rgba(ACCENT_10)))
                    .cursor_pointer()
                    .text_size(px(FONT_S + 1.))
                    .text_color(rgb(ACCENT))
                    .child(if n == 0 { "+ Add shortcut" } else { "+ Add alternative" }),
            )
        })
}

// Pusta makieta w miejscu UOverlayPreview i podobnych: tlo mediaBase, ramka divider.
fn preview(ratio: f32, h: f32, bg: u32) -> Div {
    div()
        .w_full()
        .when(ratio > 0., |d| d.aspect_ratio(1. / ratio))
        .when(ratio == 0., |d| d.h(px(h)))
        .rounded(px(RADIUS_M))
        .bg(rgba(bg))
        .border_1()
        .border_color(rgba(DIVIDER))
}

// unisic-kit USlider: tor 5 px, kciuk 20 px, margines 10 px z obu stron.
fn slider(ratio: f32, w: f32) -> Div {
    let track = w - 20.;
    div()
        .relative()
        .w(px(w))
        .h(px(30.))
        .child(
            div()
                .absolute()
                .left(px(10.))
                .top(px(12.5))
                .w(px(track))
                .h(px(5.))
                .rounded(px(2.5))
                .bg(rgba(SURFACE_HI))
                .child(div().w(px(track * ratio)).h_full().rounded(px(2.5)).bg(rgb(ACCENT))),
        )
        .child(
            div()
                .absolute()
                .left(px(track * ratio))
                .top(px(5.))
                .size(px(20.))
                .rounded_full()
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(rgba(THUMB_TOP), 0.),
                    linear_color_stop(rgba(THUMB_BOTTOM), 1.),
                )),
        )
}

// unisic-kit UTextField, bez edycji.
fn text_field(text: &'static str, placeholder: &'static str, w: f32) -> Div {
    let empty = text.is_empty();
    div()
        .when(w > 0., |d| d.w(px(w)))
        .when(w == 0., |d| d.w_full())
        .h(px(40.))
        .flex()
        .items_center()
        .px(px(14.))
        .rounded(px(RADIUS_M))
        .bg(rgba(SURFACE_HI))
        .border_1()
        .border_color(rgba(DIVIDER))
        .child(
            div()
                .min_w(px(0.))
                .truncate()
                .text_size(px(FONT_M))
                .text_color(rgba(if empty { TEXT_TERTIARY } else { TEXT_PRIMARY }))
                .child(if empty { placeholder } else { text }),
        )
}

const CAPTURE: &[Group] = &[
    Group {
        title: "Capture behavior",
        rows: &[
            row("line-timer", "Capture delay", "Waits this long before taking the capture.", Ctl::Combo("200 ms", 130.)).more(),
            row(
                "line-eye-off",
                "Hide Unisic while capturing",
                "Takes the Unisic window off screen so it never lands in the shot.",
                Ctl::Switch(true),
            )
            .more(),
            row("line-cursor", "Include mouse cursor", "Draws the mouse pointer into the capture.", Ctl::Switch(false)).more(),
            row(
                "line-moon",
                "Do not disturb while capturing",
                "Temporarily pauses desktop notifications during captures and recordings.",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-click",
                "Capture on release",
                "Takes the screenshot the moment you release the selection.",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-rect",
                "Keep region between captures",
                "The selection overlay opens with your last region already selected.",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-monitor",
                "Full screen captures",
                "What the full-screen capture takes: every monitor, or the one under the cursor.",
                Ctl::Combo("All monitors", 200.),
            )
            .more(),
            row(
                "line-ruler",
                "Measurement copy format",
                "How the ruler's sizes are written when you press Ctrl+C.",
                Ctl::Combo("Readable (842 × 317)", 200.),
            )
            .more(),
        ],
    },
    Group {
        title: "Capture overlay",
        rows: &[
            row("", "", "", Ctl::Preview(0.5, 0., MEDIA_BASE)),
            row("", "Preview mode", "", Ctl::Labeled("Screenshot", 200.)),
            note(
                "A mock screen, not a capture: every setting in this card is drawn here as you change it. Switch the mode to see what the overlay looks like when a hotkey starts a measurement or a recording instead of a screenshot.",
            ),
            row(
                "line-layout",
                "Toolbar position",
                "Where the annotation toolbar sits on the selection overlay.",
                Ctl::Combo("Follow selection", 200.),
            )
            .more(),
            row(
                "line-resize",
                "Toolbar icon size",
                "How big the tool icons on the selection overlay are.",
                Ctl::Combo("24 px", 110.),
            )
            .more(),
            row(
                "line-info",
                "Show which capture mode is running",
                "A mode indicator and a colored screen frame on the selection overlay.",
                Ctl::Switch(true),
            )
            .more(),
            row(
                "line-sliders",
                "Mode indicator style",
                "Name the mode in a badge at the top, or draw its icon faded in the middle.",
                Ctl::Combo("Badge at the top", 200.),
            )
            .more(),
            row(
                "line-guides",
                "Show alignment guides while selecting",
                "Crosshair lines from the cursor to the screen edges.",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-magnify",
                "Show a pixel loupe while selecting",
                "A magnifier by the cursor shows the exact pixel you are on.",
                Ctl::Switch(true),
            )
            .more(),
        ],
    },
    Group {
        title: "Watermark",
        rows: &[
            note(
                "Adds a text or logo stamp to the captured image before it is saved, copied, uploaded, shown in history or opened in the editor.",
            ),
            row(
                "line-stamp",
                "Stamp screenshots",
                "Applies the selected stamp to every new screenshot.",
                Ctl::Switch(false),
            )
            .more(),
            row("line-sliders", "Stamp", "", Ctl::Combo("Text", 180.)).dim(),
            row("line-text", "Text", "The label stamped onto the screenshot.", Ctl::Field("Unisic", "", 260.)).dim(),
            row(
                "line-pencil",
                "Pattern",
                "One stamp, or a ready-made layout that covers the whole capture.",
                Ctl::Combo("One stamp", 180.),
            )
            .more()
            .dim(),
            row(
                "line-position",
                "Position",
                "Corner, center edge, or middle of the image for the watermark.",
                Ctl::Combo("Bottom right", 180.),
            )
            .dim(),
            row(
                "line-resize",
                "Size",
                "How big the stamp is, against the size the pattern picks itself.",
                Ctl::Combo("100%", 120.),
            )
            .more()
            .dim(),
            row(
                "line-opacity",
                "Opacity: 75%",
                "How strongly the watermark appears over the capture.",
                Ctl::Slider((75. - 10.) / 90., 200.),
            )
            .dim(),
        ],
    },
    Group {
        title: "Text recognition (OCR)",
        rows: &[
            row(
                "line-text-scan",
                "OCR engine",
                "Which recognizer reads the text in your captures.",
                Ctl::Combo("PaddleOCR", 180.),
            )
            .more(),
            row(
                "line-globe",
                "Detect languages automatically",
                "Detects the script and recognizes with the matching language pack.",
                Ctl::Switch(true),
            )
            .more()
            .dim(),
            row(
                "line-text",
                "OCR languages",
                "Tesseract language spec used when recognizing text.",
                Ctl::Field("eng", "eng", 150.),
            )
            .more()
            .dim(),
        ],
    },
];
const GENERAL: &[Group] = &[
    Group {
        title: "",
        rows: &[row(
            "",
            "Support Unisic",
            "Unisic is free and open source. A donation helps fund its development.",
            Ctl::Banner("Donate on Ko-fi", "heart"),
        )],
    },
    Group {
        title: "General",
        rows: &[
            row("line-globe", "Language", "Language of the Unisic interface.", Ctl::Combo("System", 180.)).more(),
            row(
                "line-tray",
                "Closing the window minimizes to tray",
                "Close button hides to the tray instead of quitting.",
                Ctl::Switch(true),
            )
            .more(),
            row(
                "line-power",
                "Start at login (minimized to tray)",
                "Launches Unisic automatically when you log in.",
                Ctl::Switch(false),
            )
            .more(),
        ],
    },
    Group {
        title: "Updates",
        rows: &[
            row(
                "line-tag",
                "Current version",
                "The Unisic version you are running. Click it to see what's new.",
                Ctl::Value("v0.8.10 · build 1"),
            ),
            row(
                "line-refresh",
                "Automatic updates",
                "Checks for a new release shortly after startup and once a day, then installs it in the background.",
                Ctl::Switch(true),
            )
            .more(),
            row(
                "line-branch",
                "Update channel",
                "Which releases to offer: stable only, or the newest including pre-releases.",
                Ctl::Combo("Stable", 160.),
            )
            .more(),
            row(
                "line-search",
                "Check now",
                "Ask GitHub for the latest release immediately.",
                Ctl::Button("Check now", "", Variant::Tonal, 0.),
            ),
        ],
    },
    Group {
        title: "Statistics",
        rows: &[row(
            "line-chart",
            "Screenshots taken",
            "0 today, 0 this month, 0 this year, 0 in all.",
            Ctl::Icons(&["folder-open", "globe"]),
        )
        .more()],
    },
    Group {
        title: "Diagnostics",
        rows: &[
            row(
                "line-check-circle",
                "System check",
                "Check that every packaged runtime tool is present.",
                Ctl::Button("Run system check", "", Variant::Tonal, 0.),
            )
            .more(),
            row(
                "line-sparkle",
                "Welcome screen",
                "Reopen the short setup card shown on the first launch.",
                Ctl::Button("Show welcome screen", "", Variant::Tonal, 0.),
            )
            .more(),
            row(
                "line-pulse",
                "Diagnostics",
                "Copy a text summary of your setup for a bug report.",
                Ctl::Button("Copy diagnostics", "edit-copy", Variant::Tonal, 0.),
            )
            .more(),
            row(
                "line-file-text",
                "Activity log",
                "See, filter or copy what Unisic has been doing this run.",
                Ctl::Icons(&["magnify", "edit-copy", "folder-open"]),
            )
            .more(),
        ],
    },
];

const RECORDING: &[Group] = &[
    Group {
        title: "Recording",
        rows: &[row(
            "line-timer",
            "Countdown before recording",
            "Waits this many seconds before recording starts, showing a 3-2-1 cue.",
            Ctl::Combo("0 s", 120.),
        )
        .more()],
    },
    Group {
        title: "Video",
        rows: &[
            row("line-film", "Video frame rate", "Frames per second for video recordings.", Ctl::Combo("30 FPS", 130.)).more(),
            row(
                "line-gauge",
                "Video quality",
                "How much detail the encoder keeps, from 0% to 100%.",
                Ctl::Combo("50%", 120.),
            )
            .more(),
            row(
                "line-cpu",
                "MP4 encoder",
                "Automatic picks a working hardware encoder; it is much faster than software.",
                Ctl::Combo("Automatic (recommended)", 240.),
            )
            .more(),
        ],
    },
    Group {
        title: "GIF",
        rows: &[
            row("line-film", "GIF frame rate", "Frames per second sampled into the GIF.", Ctl::Combo("15 FPS", 130.)).more(),
            row(
                "line-timer",
                "GIF max duration",
                "Auto-stops GIF recording after this many seconds. 0 = unlimited.",
                Ctl::Combo("30 s", 120.),
            )
            .more(),
            row("line-gauge", "GIF quality", "Color fidelity of the generated GIF.", Ctl::Combo("Best", 180.)).more(),
        ],
    },
    Group {
        title: "Audio",
        rows: &[
            row(
                "line-volume",
                "Record system audio",
                "Captures what you hear (system output) into video recordings.",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-mic",
                "Record microphone",
                "Captures your microphone into video recordings.",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-mic",
                "Microphone input",
                "Which input device the microphone track records from.",
                Ctl::Pair(&Ctl::Combo("Default input", 170.), &Ctl::Button("Refresh", "", Variant::Tonal, 0.)),
            )
            .more(),
            row(
                "line-window",
                "Application audio only",
                "Record only the applications you tick, one or several.",
                Ctl::None,
            )
            .more()
            .foot("No application is playing audio. Start playback and it appears here."),
            row(
                "line-layers",
                "Separate audio tracks",
                "Writes every source as its own named track instead of mixing them together.",
                Ctl::Switch(false),
            )
            .more(),
            note("Applies to video recordings (MP4/WebM); GIFs have no audio."),
        ],
    },
    Group {
        title: "Overlays in recordings",
        rows: &[
            row(
                "line-cursor",
                "Highlight the cursor",
                "Unisic draws the pointer itself, so it can be styled, enlarged and highlighted.",
                Ctl::Inert(&Ctl::Switch(false)),
            )
            .more(),
            row(
                "line-keyboard",
                "Show pressed keys",
                "Draws a badge with each key press (“Ctrl+Shift+T”) into recordings.",
                Ctl::Switch(false),
            )
            .more(),
        ],
    },
    Group {
        title: "Watermark",
        rows: &[
            row(
                "line-stamp",
                "Stamp recordings",
                "Puts your text or logo on every recording, GIF and instant replay clip.",
                Ctl::Switch(false),
            )
            .more(),
            row("line-sliders", "Stamp", "", Ctl::Combo("Text", 180.)).dim(),
            row(
                "line-text",
                "Text",
                "%game% puts in the game you play, %date% today's date.",
                Ctl::Field("Unisic", "", 260.),
            )
            .dim(),
            row("line-position", "Position", "", Ctl::Combo("Bottom right", 180.)).dim(),
            row("line-resize", "Size", "", Ctl::Combo("100%", 120.)).dim(),
            row("line-opacity", "Opacity: 80%", "", Ctl::Slider((80. - 10.) / 90., 200.)).dim(),
        ],
    },
];

const CLIPS: &[Group] = &[
    Group {
        title: "Instant replay",
        rows: &[
            row(
                "line-record",
                "Instant replay status",
                "Off: nothing is being kept.",
                Ctl::Pair(
                    &Ctl::Button("Start", "", Variant::Tonal, 110.),
                    &Ctl::Off(&Ctl::Button("Save clip", "", Variant::Filled, 110.)),
                ),
            ),
            row(
                "line-bolt",
                "Start automatically",
                "Keeps recording the screen in the background, ready to save the last moments.",
                Ctl::Combo("Off", 220.),
            )
            .more(),
            row("line-timer", "Replay length", "How far back Save clip reaches.", Ctl::Combo("30 s", 130.)).more(),
            row(
                "line-monitor",
                "What to record",
                "Whole screen: the monitor under the pointer. Game window: the game, alone where the desktop allows it.",
                Ctl::Combo("Whole screen", 220.),
            )
            .more(),
            row(
                "line-save",
                "Save clip",
                "Hotkey: save the last moments as a clip. Starts instant replay when it is off.",
                Ctl::Keys("Meta+Shift+I"),
            ),
            row("line-power", "Instant replay on/off", "Hotkey: start instant replay, or stop it.", Ctl::Keys("")),
        ],
    },
    Group {
        title: "What clips include",
        rows: &[
            note("Separate from the same switches for recordings. The microphone itself is chosen under Recording > Audio."),
            row("line-volume", "Record system audio", "The game's sound, and everything else you hear.", Ctl::Switch(true)),
            row("line-mic", "Record microphone", "Your voice.", Ctl::Switch(false)),
            row(
                "line-volume",
                "System audio volume: 100 %",
                "How loud the game's sound is in a clip. Applies when instant replay next starts.",
                Ctl::Slider(0.5, 200.),
            ),
            row(
                "line-mic",
                "Microphone volume: 100 %",
                "How loud your voice is in a clip. Applies when instant replay next starts.",
                Ctl::Slider(0.5, 200.),
            )
            .off("Turn on Record microphone first."),
            row(
                "line-mic",
                "Listen to yourself",
                "Plays your microphone back at the volume above, so you hear what a clip will record. Use headphones.",
                Ctl::Button("Listen", "play", Variant::Tonal, 0.),
            )
            .more(),
            row(
                "line-keyboard",
                "Show pressed keys",
                "The key badge, as in recordings. Off by default: a game clip rarely needs it.",
                Ctl::Switch(false),
            ),
        ],
    },
    Group {
        title: "Saving",
        rows: &[
            caption("Clips folder"),
            row("", "", "", Ctl::PathRow("", "Same as recordings: ~/Videos/Unisic", "Open")),
            row(
                "line-upload",
                "Upload clips right away",
                "Sends every saved clip to your upload server, even when uploading after capture is off.",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-history",
                "Keep the whole session",
                "Stopping instant replay saves everything it recorded as one session recording, to cut clips from later on the Clips page.",
                Ctl::Switch(false),
            )
            .more(),
            caption("Game pictures from SteamGridDB"),
            note(
                "With your own free SteamGridDB API key, every game you play takes its picture from steamgriddb.com first: Unisic sends the game's name there and keeps the picture it finds. Left empty, nothing is sent, and pictures come from Steam, Heroic and Lutris on your disk.",
            ),
            row("", "", "", Ctl::PathRow("", "API key", "Get a key")),
            row(
                "line-image",
                "Game pictures from Wikipedia",
                "For a game none of the above has a picture of, uses the picture of its Wikipedia article. Sends the game's name to en.wikipedia.org.",
                Ctl::Switch(false),
            )
            .more(),
        ],
    },
    Group {
        title: "On screen",
        rows: &[
            row(
                "line-bell",
                "On-screen indicator",
                "A small sign at the top of the screen when instant replay starts or stops, and when a clip is saving or saved.",
                Ctl::Switch(true),
            )
            .more(),
            row(
                "line-palette",
                "Indicator style",
                "Pill: icon, title and the file name. Compact: icon and title. Dot: the icon alone. Tinted: the pill with its edge and title in the colour of what happened.",
                Ctl::Combo("Pill", 220.),
            ),
            row(
                "line-record",
                "Recording dot",
                "A small red dot stays in a corner of the screen for as long as instant replay records.",
                Ctl::Switch(false),
            )
            .more(),
            row("", "", "", Ctl::Preview(0., 132., BACKGROUND_DEEP)),
        ],
    },
    Group {
        title: "Clip editor",
        rows: &[
            row(
                "line-cut",
                "Open saved replays in the clip editor",
                "A saved instant replay opens in the trim window, ready to cut and share.",
                Ctl::Switch(false),
            ),
            row(
                "line-crop",
                "Default frame",
                "The frame the trim window starts with. Vertical fits TikTok, Shorts and Reels.",
                Ctl::Combo("As recorded", 200.),
            ),
            row(
                "line-resize",
                "Default clip size",
                "Scales a saved clip so its shorter side has this many pixels. Never enlarges.",
                Ctl::Combo("As recorded", 200.),
            ),
        ],
    },
];

const EDITOR: &[Group] = &[
    Group {
        title: "Editor defaults",
        rows: &[
            row("line-layout", "Layout", "How the editor arranges its tools around the image.", Ctl::Combo("Panels", 220.)).more(),
            row(
                "line-palette",
                "Stroke color",
                "Default color for new annotations.",
                Ctl::Dots(&[0xFF4757, 0xFFD84D, 0x2ED573, 0x1E90FF, 0xC8ACD6], 0),
            )
            .more(),
            row("line-pen", "Stroke width", "Default line thickness for annotations.", Ctl::Combo("4 px", 110.)).more(),
            row("line-text", "Text size", "Default font size for the text tool.", Ctl::Combo("22 px", 110.)).more(),
            row(
                "line-repeat",
                "Always start with the default colors",
                "Color picks made while annotating last for that session only.",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-repeat",
                "Always start with the default tool options",
                "Stroke width, text style and fill toggles last for that session only.",
                Ctl::Switch(false),
            )
            .more(),
        ],
    },
    Group {
        title: "Editor tools",
        rows: &[
            note("Hide tools you don't use; they disappear from the editor and the capture overlay."),
            tool("hand-pointing", "Edit shapes"),
            tool("draw-freehand", "Pen"),
            tool("draw-line", "Line"),
            tool("draw-arrow", "Arrow"),
            tool("measure", "Measure"),
            tool("draw-rectangle", "Rectangle"),
            tool("draw-ellipse", "Ellipse"),
            tool("callout", "Callout"),
            tool("draw-text", "Text"),
            tool("draw-highlight", "Highlight"),
            tool("blur", "Blur"),
            tool("pixelate", "Pixelate"),
            tool("draw-eraser", "Smart eraser"),
            tool("magnify", "Magnifier"),
            tool("spotlight", "Spotlight"),
            tool("color-picker", "Eyedropper"),
            tool("number", "Step marker"),
            tool("transform-crop", "Crop"),
            tool("cut", "Cut out"),
            tool("sticker", "Sticker"),
        ],
    },
    Group {
        title: "Background removal",
        rows: &[
            note(
                "\"Remove background\" in the editor's More menu cuts the subject out with the BiRefNet lite model. It runs on this computer and nothing is uploaded. One run takes a few seconds and about 2 GB of memory.",
            ),
            caption("ONNX Runtime: not installed, it is downloaded with the model\nModel: not downloaded"),
            row("", "", "", Ctl::Bare(&Ctl::Button("Download (183 MB)", "folder-cloud", Variant::Tonal, 0.))),
        ],
    },
    Group {
        title: "Editor tool icons",
        rows: &[
            note("Choose the icon set for the drawing tools only; the main app icons stay fixed."),
            row("line-pencil", "Icon style", "Icon set used by the editor toolbars.", Ctl::Combo("Custom (bundled)", 220.)).more(),
        ],
    },
];

const fn tool(icon: &'static str, label: &'static str) -> Row {
    row(icon, label, "", Ctl::Bare(&Ctl::Switch(true)))
}

const AFTER_CAPTURE: &[Group] = &[
    Group {
        title: "Each capture",
        rows: &[
            note(
                "Each enabled action runs immediately when the region is dropped. The editor opens alongside the others without blocking them.",
            ),
            row(
                "line-save",
                "Save to disk automatically",
                "Saves every capture into your save folder without asking.",
                Ctl::Switch(true),
            )
            .more(),
            row(
                "line-clipboard",
                "Copy image to clipboard",
                "Puts every capture on the clipboard automatically.",
                Ctl::Switch(true),
            )
            .more(),
            row(
                "line-upload",
                "Upload to the server",
                "Uploads every capture immediately after taking it.",
                Ctl::Switch(false),
            )
            .more(),
            row("line-pencil", "Open the editor", "Opens every capture in the annotation editor.", Ctl::Switch(true)).more(),
        ],
    },
    Group {
        title: "Run a program",
        rows: &[
            note(
                "Run one program after each capture. Use $input for the capture file and $output for an optional result file. Commands are launched directly, without a shell.",
            ),
            row(
                "line-terminal",
                "Command",
                "Example: oxipng -o 4 $input --out $output",
                Ctl::Field("", "program $input $output", 420.),
            )
            .more(),
            row(
                "line-timer",
                "Give up after",
                "How long the program may run before Unisic stops it.",
                Ctl::Combo("120 s", 130.),
            )
            .more(),
            row("line-bolt", "Run after capture", "", Ctl::Inert(&Ctl::Switch(false))),
        ],
    },
    Group {
        title: "After upload",
        rows: &[
            row(
                "line-link",
                "Copy link to clipboard",
                "Copies the upload URL once the upload finishes.",
                Ctl::Switch(true),
            )
            .more(),
            row(
                "line-globe",
                "Open link in browser",
                "Opens the uploaded file's URL in your browser.",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-cut",
                "Shorten the link",
                "Swaps the link for a short one before it is copied or opened.",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-sliders",
                "Shortener",
                "is.gd refuses links to catbox.moe, so Catbox and Litterbox links stay long.",
                Ctl::Inert(&Ctl::Combo("is.gd", 200.)),
            )
            .more(),
            row(
                "line-trash",
                "Move the file to the trash",
                "After a capture or recording uploads on its own, its local file goes to the trash.",
                Ctl::Switch(false),
            )
            .more(),
        ],
    },
    Group {
        title: "Storage & file naming",
        rows: &[
            caption("Screenshots folder"),
            row("", "", "", Ctl::PathRow("~/Pictures/Unisic", "", "Open")),
            caption("Recordings folder (GIF and video)"),
            row("", "", "", Ctl::PathRow("~/Videos/Unisic", "", "Open")),
            row(
                "line-image",
                "Image format",
                "File format for saved captures: PNG, JPEG, WebP or GIF.",
                Ctl::Combo("png", 150.),
            )
            .more(),
            row(
                "line-gauge",
                "Quality (JPEG/WebP/GIF): 90",
                "Compression quality for lossy formats.",
                Ctl::Slider((90. - 10.) / 90., 200.),
            )
            .more(),
            row(
                "",
                "",
                "",
                Ctl::Stack(&[
                    note("Filename template. Available tokens: %date%, %time%, %datetime%, %unix%, %rand%, %i% (counter)"),
                    row("", "", "", Ctl::Bare(&Ctl::Field("Unisic_%date%_%time%", "", 0.))),
                    row("", "Preview: Unisic_2025-06-01_12-00-00.png", "", Ctl::Note(ACCENT_FULL)),
                ], 4.),
            ),
            row(
                "line-folder",
                "Open file after saving",
                "Opens each capture in your image viewer after saving.",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-folder",
                "Ask where to save",
                "Prompts for a location for each capture instead of saving straight to the folder.",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-calendar",
                "Date subfolders",
                "Organizes saved screenshots and recordings into per-month subfolders (yyyy-MM).",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-shield",
                "Strip image metadata",
                "Removes text, DPI and description metadata from saved files.",
                Ctl::Switch(true),
            )
            .more(),
        ],
    },
    Group {
        title: "Upload from a folder",
        rows: &[row(
            "line-folder",
            "Watched folder",
            "Uploads every new file that lands in this folder. Empty is off.",
            Ctl::Field("", "No folder", 420.),
        )
        .more()],
    },
    Group {
        title: "Image conversion",
        rows: &[
            note(
                "Re-encodes pictures into another format on the way in, on the way out, or when one turns out too big. The quality slider above applies to every conversion.",
            ),
            row(
                "line-image",
                "Convert files I bring in",
                "A picture dropped, pasted or opened here is saved in the format above instead of the one it arrived in.",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-resize",
                "Convert files over a size",
                "A saved capture larger than the limit below is re-encoded into a lighter format.",
                Ctl::Switch(false),
            )
            .more(),
            row(
                "line-resize",
                "Convert over: 5 MB",
                "Size at which a saved capture is converted.",
                Ctl::Slider((5. - 1.) / 49., 200.),
            )
            .dim(),
            row("line-image", "Convert into", "Format for the over-size conversion.", Ctl::Combo("webp", 150.))
                .more()
                .dim(),
            row(
                "line-upload",
                "Upload format",
                "Format for uploaded pictures, independent of what lands on disk.",
                Ctl::Combo("Same as the saved file", 180.),
            )
            .more(),
        ],
    },
];

const NOTIFICATIONS: &[Group] = &[
    Group {
        title: "Notifications",
        rows: &[
            row("", "", "", Ctl::Preview(0., 196., BACKGROUND_DEEP)),
            note(
                "Hide the buttons you never press; the rest spread out over the freed room. A button still only appears when the capture can back it - an upload link, OCR support, a saved file.",
            ),
            row("line-bell", "Show notifications", "Master switch for all app notifications.", Ctl::Switch(true)).more(),
            row(
                "line-card",
                "Show Unisic's own card",
                "Draws capture notifications as Unisic's own themed card.",
                Ctl::Switch(true),
            )
            .more(),
            row(
                "line-palette",
                "Notification style",
                "How the capture card looks, from full card to tiny pill.",
                Ctl::Combo("Casual", 180.),
            )
            .more(),
            row(
                "line-position",
                "Notification position",
                "Screen corner where the capture card appears.",
                Ctl::Combo("Bottom right", 180.),
            )
            .more(),
            row(
                "line-ruler",
                "Distance from the screen edge",
                "Gap between the capture card and the edge of the screen.",
                Ctl::Combo("8 px", 120.),
            )
            .more(),
            row(
                "line-timer",
                "Hide after",
                "How long the capture card stays on screen. 0 keeps it open.",
                Ctl::Combo("8 s", 120.),
            )
            .more(),
            row(
                "line-moon",
                "Hide during fullscreen and Do Not Disturb",
                "Mutes capture cards while a fullscreen app or DND is active.",
                Ctl::Switch(false),
            )
            .more(),
        ],
    },
    Group {
        title: "Sounds",
        rows: &[
            row(
                "line-music",
                "Capture sound",
                "Plays a short sound when a screenshot is taken.",
                Ctl::Pair(&Ctl::Combo("Shutter", 160.), SOUND_BUTTONS),
            )
            .more(),
            row(
                "line-music",
                "Recording sound",
                "Plays a short sound when a recording or GIF is finished.",
                Ctl::Pair(&Ctl::Combo("Ding", 160.), SOUND_BUTTONS),
            )
            .more(),
            row(
                "line-music",
                "Recording start sound",
                "Plays a short sound the moment recording begins (after the countdown).",
                Ctl::Pair(&Ctl::Combo("Beep", 160.), SOUND_BUTTONS),
            )
            .more(),
            row(
                "line-volume",
                "Sound volume: 75 %",
                "Playback volume for the capture and recording sound cues.",
                Ctl::Slider(0.75, 200.),
            )
            .more(),
        ],
    },
];

const SOUND_BUTTONS: &Ctl = &Ctl::Icons(&["play", "list-add"]);

const APPEARANCE: &[Group] = &[
    Group {
        title: "Appearance",
        rows: &[
            row("line-palette", "Theme", "Color theme for the whole app.", Ctl::Combo("Unisic", 220.)).more(),
            note("The System theme follows your desktop's light/dark mode and accent color."),
            row(
                "line-folder",
                "Custom themes",
                "Drop .json theme files into the themes folder - they appear in the list above and reload live while you edit them.",
                Ctl::Pair(
                    &Ctl::Button("Open themes folder", "", Variant::Tonal, 0.),
                    &Ctl::Button("Reload", "", Variant::Tonal, 0.),
                ),
            )
            .more(),
        ],
    },
    Group {
        title: "Window decoration",
        rows: &[
            row(
                "line-window",
                "Use system window decoration",
                "Uses the desktop's normal title bar and borders.",
                Ctl::Switch(false),
            )
            .more(),
            note("Off = Unisic draws its own title bar with themed minimize/maximize/close buttons."),
        ],
    },
    Group {
        title: "System tray icon",
        rows: &[row(
            "",
            "",
            "",
            Ctl::Stack(
                &[
                    note(
                        "Click an icon to use it in the system tray. Drop your own .png/.svg files into the icons folder and they appear here automatically.",
                    ),
                    row("", "", "", Ctl::Tiles(6)),
                    row("", "", "", Ctl::Bare(&Ctl::Button("Open folder with icons", "folder-open", Variant::Tonal, 0.))),
                ],
                SPACING_M,
            ),
        )],
    },
    Group {
        title: "System tray menu",
        rows: &[
            note("Choose which entries the tray menu shows. Open Unisic and Quit always stay."),
            row("", "", "", Ctl::TrayMenu),
        ],
    },
];

// AppContext trayEntryTable: ikona, etykieta, grupa, zablokowany.
const TRAY_MENU: &[(&str, &str, u8, bool)] = &[
    ("region", "Capture region", 0, false),
    ("monitor", "Capture full screen", 0, false),
    ("monitor", "Capture screen under cursor", 0, false),
    ("monitor", "Capture monitor", 0, false),
    ("window", "Capture window", 0, false),
    ("chevron-down", "Capture scrolling region", 0, false),
    ("region", "Re-capture last region", 0, false),
    ("measure", "Measure", 0, false),
    ("ocr", "Select text…", 0, false),
    ("media-record", "Record video (region)", 1, false),
    ("media-record", "Record video (full screen)", 1, false),
    ("media-record", "Record video (window)", 1, false),
    ("gif", "Record GIF (region)", 1, false),
    ("gif", "Record GIF (full screen)", 1, false),
    ("media-record", "Start instant replay", 1, false),
    ("document-save", "Save instant replay", 1, false),
    ("stop", "Stop recording", 1, false),
    ("content-copy", "Copy last capture", 2, false),
    ("upload-cloud", "Upload a file…", 2, false),
    ("document-send", "Upload clipboard", 2, false),
    ("view-preview", "QR code of copied text", 2, false),
    ("monitor", "Open Unisic", 4, true),
    ("close", "Quit", 4, true),
];

const HOTKEYS: &[Group] = &[
    Group {
        title: "Global hotkeys",
        rows: &[
            note(
                "Registered through KDE global shortcuts (KGlobalAccel). Each action can hold several bindings: record one, then use the small chip to add alternatives (up to 4). Remove a binding with its ×.",
            ),
            row("", "", "", Ctl::End(&Ctl::Button("Apply hotkeys", "", Variant::Filled, 0.))),
            note(
                "Shortcuts apply immediately and stay in sync with KDE System Settings; an edit made there shows up here too.",
            ),
        ],
    },
    Group {
        title: "Screenshots",
        rows: &[
            row("line-monitor", "Full screen", "Hotkey: capture all monitors at once.", Ctl::Keys("Meta+Shift+1")).more(),
            row("line-rect", "Region", "Hotkey: capture a selected region.", Ctl::Keys("Meta+Shift+2")).more(),
            row(
                "line-scroll",
                "Scrolling region",
                "Hotkey: capture a scrolling region (long screenshot).",
                Ctl::Keys(""),
            )
            .more(),
            row("line-window", "Window", "Hotkey: capture a single window.", Ctl::Keys("Meta+Shift+3")).more(),
            row(
                "line-text-scan",
                "OCR region (copy text)",
                "Hotkey: select a region, its text lands in the clipboard.",
                Ctl::Keys("Meta+Shift+T"),
            )
            .more(),
            row(
                "line-copy",
                "Copy last capture",
                "Hotkey: puts the most recent screenshot back on the clipboard.",
                Ctl::Keys("Meta+Shift+C"),
            )
            .more(),
            row(
                "line-ruler",
                "Measure",
                "Hotkey: select a region and measure distances and angles in it.",
                Ctl::Keys(""),
            ),
        ],
    },
    Group {
        title: "Recording",
        rows: &[
            row("line-record", "Video start/stop", "Hotkey: toggle video recording.", Ctl::Keys("Meta+Shift+R")).more(),
            row("line-film", "GIF start/stop", "Hotkey: toggle GIF recording.", Ctl::Keys("Meta+Shift+G")).more(),
            row(
                "line-monitor",
                "Video of the full screen",
                "Hotkey: start or stop a video of the whole screen.",
                Ctl::Keys(""),
            ),
            row(
                "line-monitor",
                "GIF of the full screen",
                "Hotkey: start or stop a GIF of the whole screen.",
                Ctl::Keys(""),
            ),
            row(
                "line-window",
                "Video of a window",
                "Hotkey: start or stop a video of one window: the one you pick, or on Windows the area of the window in front.",
                Ctl::Keys(""),
            ),
            row(
                "line-pause",
                "Pause or resume recording",
                "Hotkey: pause the running recording, or resume it.",
                Ctl::Keys(""),
            ),
        ],
    },
    Group {
        title: "Clips",
        rows: &[
            row(
                "line-save",
                "Save clip",
                "Hotkey: save the last moments as a clip. Starts instant replay when it is off.",
                Ctl::Keys("Meta+Shift+I"),
            )
            .more(),
            row("line-power", "Instant replay on/off", "Hotkey: start instant replay, or stop it.", Ctl::Keys("")),
            row(
                "line-cut",
                "Open in the clip editor",
                "Hotkey: pick a recording and cut it in the clip editor.",
                Ctl::Keys(""),
            ),
        ],
    },
    Group {
        title: "Files and sharing",
        rows: &[
            row(
                "line-pencil",
                "Edit an image",
                "Hotkey: pick an image file and open it in the editor.",
                Ctl::Keys(""),
            ),
            row("line-upload", "Upload a file", "Hotkey: pick any file and upload it.", Ctl::Keys("")),
            row(
                "line-clipboard",
                "Upload clipboard",
                "Hotkey: upload the copied file, image or text.",
                Ctl::Keys(""),
            ),
            row(
                "line-qr",
                "QR code of copied text",
                "Hotkey: show the copied text as a QR code.",
                Ctl::Keys(""),
            ),
        ],
    },
    Group {
        title: "Per-hotkey task presets",
        rows: &[
            note(
                "Each screenshot hotkey can run its own action profile without changing the global After capture switches.",
            ),
            row("line-monitor", "Full screen hotkey", "", TASK_PAIR),
            row("line-rect", "Region hotkey", "", TASK_PAIR),
            row("line-window", "Window hotkey", "", TASK_PAIR),
        ],
    },
];

const TASK_PAIR: Ctl = Ctl::Pair(&Ctl::Combo("Use global actions", 150.), &Ctl::Combo("Use active destination", 150.));
