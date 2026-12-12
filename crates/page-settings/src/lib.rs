// Strona ustawien wg unisic/qml/pages/SettingsPage.qml: naglowek, lista kategorii
// z grupami otwartej kategorii, po prawej przewijany panel kart. Kazdy wiersz to
// dane (Row), rysowane przez jeden pomocnik jak SettingRow w QML.
use unisic_kit::{kit::*, theme::*};
use gpui::{
    AnyElement, Context, Div, FontWeight, Rgba, ScrollHandle, Stateful, Window, WindowAppearance, div, img,
    prelude::*, px, relative, rgb,
};
use std::collections::{HashMap, HashSet};
use unisic_shell::{Action, Shell, autostart, dialogs, hotkeys, tray};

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
    // Lista, wybrana pozycja, szerokosc (UComboBox: 220 domyslnie).
    Combo(&'static [&'static str], usize, f32),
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
    Labeled(&'static [&'static str], usize, f32),
    // Bez karty: objasnienie albo podpis pola (tekst w label, kolor).
    Note(Rgba),
    // Pod karta: UShortcutList z HotkeyRow; skroty akcji trzyma unisic_shell.
    Keys(Action),
    // Przelacznik opcji powloki (unisic_shell::Options), nie lokalny.
    Shell(ShellOpt),
    // Objasnienie zalezne od tego, czym pulpit wiaze skroty.
    HotkeyNote,
    // Bez karty: ikona 18, etykieta i kontrolka w rzedzie 40 px, albo sama kontrolka.
    Bare(&'static Ctl),
    // Jak Bare, ale kontrolka przy prawej krawedzi (anchors.right).
    End(&'static Ctl),
    // Rzad ColorDot 26 px; zaznaczony indeks.
    Dots(&'static [u32], usize),
    // Bez karty: wiersze w kolumnie z podanym odstepem.
    Stack(&'static [Row], f32),
    // Bez karty: kafle ikon zasobnika 62 px (Default zaznaczony, potem TRAY_ICONS) i kafel "+".
    Tiles,
    // Bez karty: podglad menu zasobnika z TRAY_MENU.
    TrayMenu,
}

#[derive(Clone, Copy)]
enum ShellOpt {
    CloseToTray,
    Autostart,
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
    // Pozycje combo wybrane zamiast domyslnych.
    picked: HashMap<usize, usize>,
    // UNISIC_GPUI_RECORD czeka na pierwsza klatke.
    dev_record: bool,
}

impl SettingsPage {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        // UNISIC_GPUI_PANE=general|capture|..|after-capture|..|hotkeys picks the first pane.
        let tab = std::env::var("UNISIC_GPUI_PANE")
            .ok()
            .and_then(|name| TABS.iter().position(|(label, _)| label.to_lowercase().replace(' ', "-") == name))
            .unwrap_or(0);
        Self { tab, scroll: Default::default(), pick: None, flipped: HashSet::new(), picked: HashMap::new(), dev_record: true }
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
                    .text_color(rgb(TEXT_PRIMARY))
                    .child("Settings"),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(TEXT_SECONDARY)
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
            .bg(rgb(SURFACE_HI))
            .border_1()
            .border_color(DIVIDER)
            .child(icon("magnify", 15.))
            .child(div().text_size(px(FONT_M)).text_color(TEXT_TERTIARY).child("Search settings…"));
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
                    .child(header_button("import", "Import", "folder-open", ""))
                    .child(header_button("export", "Export", "document-save", "")),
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
            .when(!active, |d| d.hover(|d| d.bg(rgb(SURFACE_TOP))))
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
                    .text_color(if active { rgb(TEXT_PRIMARY) } else { TEXT_SECONDARY })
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
            .hover(|d| d.bg(rgb(SURFACE_TOP)))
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
                    .text_color(if active { rgb(ACCENT) } else { TEXT_SECONDARY })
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
            .when(!grp.title.is_empty(), |d| d.child(section_label(grp.title).pb(px(12. - SPACING_S))))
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
                    .child(text_field(("path", key), text, placeholder, "").w_full().flex_1())
                    .child(button(("button", key), label, "", Variant::Tonal, false).w(px(110.)))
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
                        d.child(div().flex_1().text_size(px(FONT_M)).text_color(rgb(TEXT_PRIMARY)).child(r.label))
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
            Ctl::Tiles => {
                let dark = matches!(cx.window_appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark);
                return tray_tiles(key, dark).into_any_element();
            }
            Ctl::TrayMenu => return self.tray_menu(key, cx).into_any_element(),
            Ctl::HotkeyNote => {
                let how = match cx.try_global::<Shell>().map(|s| s.hotkeys.backend) {
                    Some(hotkeys::Backend::KGlobalAccel) => "Registered through KDE global shortcuts (KGlobalAccel).",
                    Some(hotkeys::Backend::Portal) => "Registered through the desktop's GlobalShortcuts portal, which may ask you to confirm them.",
                    _ => "Global hotkeys are not available in this session, so nothing here is bound.",
                };
                let text = format!("{how} Each action can hold several bindings: record one, then use the small chip to add alternatives (up to 4). Remove a binding with its ×.");
                return small_text(text, TEXT_TERTIARY).into_any_element();
            }
            Ctl::Labeled(options, at, w) => {
                return div()
                    .flex()
                    .items_center()
                    .gap(px(SPACING_S))
                    .child(div().text_size(px(FONT_M)).text_color(TEXT_SECONDARY).child(r.label))
                    .child(self.combo(key, options, at, cx).w(px(w)))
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
                            .text_color(rgb(TEXT_PRIMARY))
                            .when(!on, |d| d.opacity(0.5))
                            .child(r.label),
                    )
                    .when(r.more || warn, |d| d.child(help_badge(("help", key)))),
            )
            .when(!detail.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(FONT_S))
                        .text_color(if warn { rgb(DANGER) } else { TEXT_SECONDARY })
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
                .bg(ACCENT_14)
                .when(!on, |d| d.opacity(0.5))
                .child(icon(r.icon, 18.))
        });
        let ctl = self
            .control(key, r.ctl, on, cx)
            .map(|c| div().flex_none().child(c).when(!on, |d| disabled(d, 0.5)));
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
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(ACCENT_10)
            .child(head)
            .when(!r.foot.is_empty(), |d| d.child(small_text(r.foot, TEXT_TERTIARY)))
            .when_some(
                match r.ctl {
                    Ctl::Keys(action) => Some(action),
                    _ => None,
                },
                |d, action| {
                    let keys = cx.try_global::<Shell>().map(|s| &s.hotkeys);
                    // Bez sposobu na skrot globalny wiersz zostaje, wylaczony.
                    let on = on && keys.is_some_and(|k| k.backend != hotkeys::Backend::None);
                    let list = keys.map_or("", |k| k.binding(action));
                    let recording = keys.and_then(|k| k.recording.as_ref()).filter(|r| r.action == action);
                    let conflict = keys.and_then(|k| k.conflicts.get(&action)).cloned();
                    let l = shortcut_list(
                        ("keys", key),
                        list,
                        r.label,
                        recording.map(|r| (&r.focus, r.held.as_str())),
                        move |window, cx| hotkeys::record(action, window, cx),
                        move |&i, _, cx| {
                            let keys = &cx.global::<Shell>().hotkeys;
                            keys.set(action, hotkeys::without(keys.binding(action), i));
                        },
                    )
                    .on_modifiers_changed(|e, window, cx| hotkeys::modifiers_changed(&e.modifiers, window, cx));
                    d.child(l.when(!on, |l| disabled(l, 0.45)))
                        // Kto trzyma klawisz: w wierszu, nie w powiadomieniu przy starcie.
                        .when_some(conflict, |d, text| d.child(small_text(text, rgb(DANGER))))
                },
            )
            .into_any_element()
    }

    fn tray_menu(&self, key: usize, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .max_w(px(360.))
            .p(px(SPACING_S))
            .rounded(px(RADIUS_M))
            .bg(rgb(SURFACE_HI))
            .border_1()
            .border_color(DIVIDER)
            .children(tray::MENU.iter().enumerate().map(|(i, &(icon_name, action, label, group))| {
                let id = key * 32 + i;
                let locked = group == tray::LOCKED_GROUP;
                let hidden = cx.try_global::<Shell>().is_some_and(|s| s.options.tray_hidden.contains(&action));
                let shown = locked || !hidden;
                let starts = i > 0 && tray::MENU[i - 1].3 != group;
                div()
                    .when(starts, |d| d.child(div().mx(px(SPACING_S)).my(px(SPACING_S)).h(px(1.)).bg(DIVIDER)))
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
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .when(!shown, |d| d.line_through().opacity(0.4))
                                    .child(label),
                            )
                            .when(shown, |d| d.child(icon(if locked { "lock" } else { "checkmark" }, 16.)))
                            .when(!locked, |d| {
                                d.hover(|d| d.bg(ACCENT_18)).cursor_pointer().on_click(move |_, _, cx| {
                                    let Some(shell) = cx.try_global::<Shell>() else { return };
                                    let mut options = shell.options.clone();
                                    if hidden {
                                        options.tray_hidden.retain(|a| *a != action);
                                    } else {
                                        options.tray_hidden.push(action);
                                    }
                                    unisic_shell::set_options(options, cx);
                                })
                            }),
                    )
            }))
    }

    fn combo(&self, key: usize, options: &'static [&'static str], at: usize, cx: &Context<Self>) -> ComboBox {
        let at = self.picked.get(&key).copied().unwrap_or(at);
        combo_box(("combo", key), options, at).on_select(cx.listener(move |this, &ix: &usize, _, cx| {
            this.picked.insert(key, ix);
            cx.notify();
        }))
    }

    fn control(&self, key: usize, ctl: Ctl, live: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        Some(match ctl {
            Ctl::None => return None,
            Ctl::Shell(opt) => {
                let options = cx.try_global::<Shell>().map(|s| s.options.clone());
                let checked = options.as_ref().is_some_and(|o| match opt {
                    ShellOpt::CloseToTray => o.close_to_tray,
                    ShellOpt::Autostart => o.autostart,
                });
                // Nie na tym systemie: przelacznik zostaje, wylaczony.
                let can = options.is_some() && (matches!(opt, ShellOpt::CloseToTray) || autostart::SUPPORTED);
                let sw = switch(("switch", key), checked).when(live && can, |d| {
                    d.on_click(move |_, _, cx| {
                        let mut options = cx.global::<Shell>().options.clone();
                        match opt {
                            ShellOpt::CloseToTray => options.close_to_tray = !checked,
                            ShellOpt::Autostart => options.autostart = !checked,
                        }
                        unisic_shell::set_options(options, cx);
                    })
                });
                if can { sw.into_any_element() } else { disabled(div().child(sw), 0.5).into_any_element() }
            }
            Ctl::Switch(default) => {
                let checked = default != self.flipped.contains(&key);
                switch(("switch", key), checked)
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
            Ctl::Combo(options, at, w) => self.combo(key, options, at, cx).w(px(w)).into_any_element(),
            Ctl::Value(text) => div()
                .id(("value", key))
                .h(px(44.))
                .flex()
                .items_center()
                .text_size(px(FONT_M))
                .text_color(TEXT_SECONDARY)
                .hover(|d| d.text_color(rgb(ACCENT)))
                .cursor_pointer()
                .child(text)
                .into_any_element(),
            Ctl::Button(text, icon_name, variant, w) => button(("button", key), text, icon_name, variant, true)
                .min_w(px(w))
                // Jedyne przyciski z dzialaniem: te, ktore obsluguje powloka.
                .when(text == "Apply hotkeys", |b| b.on_click(|_, _, cx| cx.global::<Shell>().hotkeys.apply_all()))
                .when(text == "Run system check", |b| b.on_click(|_, _, cx| dialogs::show(dialogs::Dialog::SystemCheck, cx)))
                .when(text == "Show welcome screen", |b| b.on_click(|_, _, cx| dialogs::show(dialogs::Dialog::Welcome, cx)))
                .into_any_element(),
            Ctl::Icons(names) => div()
                .flex()
                .gap(px(SPACING_S))
                .children(names.iter().enumerate().map(|(i, n)| icon_button(("icon-button", key * 10 + i), n, 15., false).size(px(34.))))
                .into_any_element(),
            Ctl::Slider(ratio, w) => slider(("slider", key), ratio).w(px(w)).into_any_element(),
            Ctl::Field(text, placeholder, w) => text_field(("field", key), text, placeholder, "")
                .map(|d| if w > 0. { d.w(px(w)) } else { d.w_full() })
                .into_any_element(),
            Ctl::Pair(a, b) => div()
                .flex()
                .items_center()
                .gap(px(SPACING_S))
                .children(self.control(key, *a, live, cx))
                .children(self.control(key + PAIR_SECOND, *b, live, cx))
                .into_any_element(),
            Ctl::Inert(c) => return self.control(key, *c, false, cx).map(|e| disabled(div().child(e), 1.).into_any_element()),
            Ctl::Off(c) => disabled(div().children(self.control(key, *c, false, cx)), 0.4).into_any_element(),
            Ctl::Dots(colors, active) => div()
                .flex()
                .gap(px(6.))
                .children(colors.iter().enumerate().map(|(i, &c)| color_dot(("dot", key * 8 + i), c, i == active)))
                .into_any_element(),
            _ => return None,
        })
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.dev_record) {
            window.defer(cx, hotkeys::dev_record);
        }
        let compact = page_size(window).1 < 760.;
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

// A group holds fewer rows than this, so the second control of a Pair takes a key no row has.
const PAIR_SECOND: usize = 500;

fn key(tab: usize, g: usize, i: usize) -> usize {
    tab * 1_000_000 + g * 1_000 + i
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
        .bg(ACCENT_12)
        .border_1()
        .border_color(ACCENT_45)
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT_PRIMARY)).child(r.label))
                .child(div().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).child(r.help)),
        )
        .child(button(("button", key), text, icon_name, Variant::Filled, false))
}

// shortcut: prog liczony dla domyslnego okna 1060 px (panel 679 px, glowa 655 px); mierzyc slot, gdy okno sie zmienia.
const STACK_AT: f32 = (655. - SPACING_M) / 2.;

// Nominalna szerokosc kontrolki; przyciski szacowane po 7 px na znak.
fn ctl_width(ctl: Ctl) -> f32 {
    match ctl {
        Ctl::Switch(_) | Ctl::Shell(_) => 50.,
        Ctl::Combo(_, _, w) | Ctl::Slider(_, w) | Ctl::Field(_, _, w) => w,
        Ctl::Button(t, i, _, w) => (t.len() as f32 * 7. + 28. + if i.is_empty() { 0. } else { 23. }).max(w),
        Ctl::Off(c) | Ctl::Inert(c) => ctl_width(*c),
        Ctl::Icons(n) => n.len() as f32 * (34. + SPACING_S) - SPACING_S,
        Ctl::Dots(c, _) => c.len() as f32 * 32. - 6.,
        Ctl::Pair(a, b) => ctl_width(*a) + SPACING_S + ctl_width(*b),
        _ => 0.,
    }
}

// Ikony z resources/icons/tray w kolejnosci QDir (po nazwie); App.trayIconThumb barwi je jednym kolorem.
const TRAY_ICONS: [&str; 4] = ["tray/logo-lens", "tray/logo-mark", "tray/recording-screen", "tray/recording"];

// Kafle z Flow w "System tray icon": ikona 38 px, zaznaczony ma tlo akcentu i ramke 2 px.
fn tray_tiles(key: usize, dark: bool) -> Div {
    let tile = |i: usize, sel: bool| {
        div()
            .id(("tile", key * 16 + i))
            .size(px(62.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(RADIUS_M))
            .bg(if sel { ACCENT_18 } else { rgb(SURFACE_HI) })
            .border(px(if sel { 2. } else { 1. }))
            .border_color(if sel { rgb(ACCENT) } else { DIVIDER })
            .cursor_pointer()
    };
    div()
        .flex()
        .flex_wrap()
        .gap(px(SPACING_S))
        .child(tile(0, true).child(img("unisic.svg").size(px(38.))))
        .children(TRAY_ICONS.iter().enumerate().map(|(i, name)| {
            tile(i + 1, false).child(icon(name, 38.).text_color(rgb(if dark { TRAY_ON_DARK } else { TRAY_ON_LIGHT })))
        }))
        .child(tile(TRAY_ICONS.len() + 1, false).text_size(px(30.)).text_color(TEXT_SECONDARY).child("+"))
}

fn small_text(text: impl Into<gpui::SharedString>, color: Rgba) -> Div {
    div().w_full().text_size(px(FONT_S)).text_color(color).child(text.into())
}

// Pusta makieta w miejscu UOverlayPreview i podobnych: tlo mediaBase, ramka divider.
fn preview(ratio: f32, h: f32, bg: u32) -> Div {
    div()
        .w_full()
        .when(ratio > 0., |d| d.aspect_ratio(1. / ratio))
        .when(ratio == 0., |d| d.h(px(h)))
        .rounded(px(RADIUS_M))
        .bg(rgb(bg))
        .border_1()
        .border_color(DIVIDER)
}

const CAPTURE: &[Group] = &[
    Group {
        title: "Capture behavior",
        rows: &[
            row("line-timer", "Capture delay", "Waits this long before taking the capture.", Ctl::Combo(DELAY, 3, 130.)).more(),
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
                Ctl::Combo(MONITORS, 0, 200.),
            )
            .more(),
            row(
                "line-ruler",
                "Measurement copy format",
                "How the ruler's sizes are written when you press Ctrl+C.",
                Ctl::Combo(COLOR_FORMAT, 0, 200.),
            )
            .more(),
        ],
    },
    Group {
        title: "Capture overlay",
        rows: &[
            row("", "", "", Ctl::Preview(0.5, 0., MEDIA_BASE)),
            row("", "Preview mode", "", Ctl::Labeled(PREVIEW_MODES, 0, 200.)),
            note(
                "A mock screen, not a capture: every setting in this card is drawn here as you change it. Switch the mode to see what the overlay looks like when a hotkey starts a measurement or a recording instead of a screenshot.",
            ),
            row(
                "line-layout",
                "Toolbar position",
                "Where the annotation toolbar sits on the selection overlay.",
                Ctl::Combo(TOOLBAR_POS, 0, 200.),
            )
            .more(),
            row(
                "line-resize",
                "Toolbar icon size",
                "How big the tool icons on the selection overlay are.",
                Ctl::Combo(MAGNIFIER_PX, 4, 110.),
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
                Ctl::Combo(SIZE_HINT, 0, 200.),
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
            row("line-sliders", "Stamp", "", Ctl::Combo(STAMP, 0, 180.)).dim(),
            row("line-text", "Text", "The label stamped onto the screenshot.", Ctl::Field("Unisic", "", 260.)).dim(),
            row(
                "line-pencil",
                "Pattern",
                "One stamp, or a ready-made layout that covers the whole capture.",
                Ctl::Combo(PATTERN, 0, 180.),
            )
            .more()
            .dim(),
            row(
                "line-position",
                "Position",
                "Corner, center edge, or middle of the image for the watermark.",
                Ctl::Combo(WATERMARK_POS, 5, 180.),
            )
            .dim(),
            row(
                "line-resize",
                "Size",
                "How big the stamp is, against the size the pattern picks itself.",
                Ctl::Combo(STAMP_SIZE, 3, 120.),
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
                Ctl::Combo(OCR, 0, 180.),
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
            row("line-globe", "Language", "Language of the Unisic interface.", Ctl::Combo(LANGUAGE, 0, 180.)).more(),
            row(
                "line-tray",
                "Closing the window minimizes to tray",
                "Close button hides to the tray instead of quitting.",
                Ctl::Shell(ShellOpt::CloseToTray),
            )
            .more(),
            row(
                "line-power",
                "Start at login (minimized to tray)",
                "Launches Unisic automatically when you log in.",
                Ctl::Shell(ShellOpt::Autostart),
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
                Ctl::Combo(CHANNEL, 0, 160.),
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
            Ctl::Combo(COUNTDOWN, 0, 120.),
        )
        .more()],
    },
    Group {
        title: "Video",
        rows: &[
            row("line-film", "Video frame rate", "Frames per second for video recordings.", Ctl::Combo(FPS, 1, 130.)).more(),
            row(
                "line-gauge",
                "Video quality",
                "How much detail the encoder keeps, from 0% to 100%.",
                Ctl::Combo(VIDEO_QUALITY, 2, 120.),
            )
            .more(),
            row(
                "line-cpu",
                "MP4 encoder",
                "Automatic picks a working hardware encoder; it is much faster than software.",
                Ctl::Combo(ENCODER, 0, 240.),
            )
            .more(),
        ],
    },
    Group {
        title: "GIF",
        rows: &[
            row("line-film", "GIF frame rate", "Frames per second sampled into the GIF.", Ctl::Combo(FPS, 0, 130.)).more(),
            row(
                "line-timer",
                "GIF max duration",
                "Auto-stops GIF recording after this many seconds. 0 = unlimited.",
                Ctl::Combo(GIF_MAX, 4, 120.),
            )
            .more(),
            row("line-gauge", "GIF quality", "Color fidelity of the generated GIF.", Ctl::Combo(GIF_QUALITY, 2, 180.)).more(),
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
                Ctl::Pair(&Ctl::Combo(MIC, 0, 170.), &Ctl::Button("Refresh", "", Variant::Tonal, 0.)),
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
            row("line-sliders", "Stamp", "", Ctl::Combo(STAMP, 0, 180.)).dim(),
            row(
                "line-text",
                "Text",
                "%game% puts in the game you play, %date% today's date.",
                Ctl::Field("Unisic", "", 260.),
            )
            .dim(),
            row("line-position", "Position", "", Ctl::Combo(WATERMARK_POS, 5, 180.)).dim(),
            row("line-resize", "Size", "", Ctl::Combo(REC_STAMP_SIZE, 2, 120.)).dim(),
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
                Ctl::Combo(AUTO, 0, 220.),
            )
            .more(),
            row("line-timer", "Replay length", "How far back Save clip reaches.", Ctl::Combo(REPLAY, 2, 130.)).more(),
            row(
                "line-monitor",
                "What to record",
                "Whole screen: the monitor under the pointer. Game window: the game, alone where the desktop allows it.",
                Ctl::Combo(SOURCE, 0, 220.),
            )
            .more(),
            row(
                "line-save",
                "Save clip",
                "Hotkey: save the last moments as a clip. Starts instant replay when it is off.",
                Ctl::Keys(Action::InstantReplay),
            ),
            row("line-power", "Instant replay on/off", "Hotkey: start instant replay, or stop it.", Ctl::Keys(Action::ReplayToggle)),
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
                Ctl::Combo(INDICATOR, 0, 220.),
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
                Ctl::Combo(FRAME, 0, 200.),
            ),
            row(
                "line-resize",
                "Default clip size",
                "Scales a saved clip so its shorter side has this many pixels. Never enlarges.",
                Ctl::Combo(CLIP_SIZE, 0, 200.),
            ),
        ],
    },
];

const EDITOR: &[Group] = &[
    Group {
        title: "Editor defaults",
        rows: &[
            row("line-layout", "Layout", "How the editor arranges its tools around the image.", Ctl::Combo(LAYOUT, 0, 220.)).more(),
            row(
                "line-palette",
                "Stroke color",
                "Default color for new annotations.",
                Ctl::Dots(&[0xFF4757, 0xFFD84D, 0x2ED573, 0x1E90FF, 0xC8ACD6], 0),
            )
            .more(),
            row("line-pen", "Stroke width", "Default line thickness for annotations.", Ctl::Combo(STROKE, 3, 110.)).more(),
            row("line-text", "Text size", "Default font size for the text tool.", Ctl::Combo(TEXT_SIZE, 7, 110.)).more(),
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
            row("line-pencil", "Icon style", "Icon set used by the editor toolbars.", Ctl::Combo(ICON_STYLE, 0, 220.)).more(),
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
                Ctl::Combo(GIVE_UP, 2, 130.),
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
                Ctl::Inert(&Ctl::Combo(SHORTENER, 0, 200.)),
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
                Ctl::Combo(FORMAT, 0, 150.),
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
            row("line-image", "Convert into", "Format for the over-size conversion.", Ctl::Combo(FORMAT, 2, 150.))
                .more()
                .dim(),
            row(
                "line-upload",
                "Upload format",
                "Format for uploaded pictures, independent of what lands on disk.",
                Ctl::Combo(UPLOAD_FORMAT, 0, 180.),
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
                Ctl::Combo(CARD, 0, 180.),
            )
            .more(),
            row(
                "line-position",
                "Notification position",
                "Screen corner where the capture card appears.",
                Ctl::Combo(POPUP_POS, 5, 180.),
            )
            .more(),
            row(
                "line-ruler",
                "Distance from the screen edge",
                "Gap between the capture card and the edge of the screen.",
                Ctl::Combo(EDGE, 1, 120.),
            )
            .more(),
            row(
                "line-timer",
                "Hide after",
                "How long the capture card stays on screen. 0 keeps it open.",
                Ctl::Combo(HIDE_AFTER, 3, 120.),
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
                Ctl::Pair(&Ctl::Combo(SOUND, 1, 160.), SOUND_BUTTONS),
            )
            .more(),
            row(
                "line-music",
                "Recording sound",
                "Plays a short sound when a recording or GIF is finished.",
                Ctl::Pair(&Ctl::Combo(SOUND, 4, 160.), SOUND_BUTTONS),
            )
            .more(),
            row(
                "line-music",
                "Recording start sound",
                "Plays a short sound the moment recording begins (after the countdown).",
                Ctl::Pair(&Ctl::Combo(SOUND, 3, 160.), SOUND_BUTTONS),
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
            row("line-palette", "Theme", "Color theme for the whole app.", Ctl::Combo(THEME, 1, 220.)).more(),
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
                    row("", "", "", Ctl::Tiles),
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

const HOTKEYS: &[Group] = &[
    Group {
        title: "Global hotkeys",
        rows: &[
            row("", "", "", Ctl::HotkeyNote),
            row("", "", "", Ctl::End(&Ctl::Button("Apply hotkeys", "", Variant::Filled, 0.))),
            note(
                "Shortcuts apply immediately and stay in sync with KDE System Settings; an edit made there shows up here too.",
            ),
        ],
    },
    Group {
        title: "Screenshots",
        rows: &[
            row("line-monitor", "Full screen", "Hotkey: capture all monitors at once.", Ctl::Keys(Action::CaptureFullscreen)).more(),
            row("line-rect", "Region", "Hotkey: capture a selected region.", Ctl::Keys(Action::CaptureRegion)).more(),
            row(
                "line-scroll",
                "Scrolling region",
                "Hotkey: capture a scrolling region (long screenshot).",
                Ctl::Keys(Action::CaptureScroll),
            )
            .more(),
            row("line-window", "Window", "Hotkey: capture a single window.", Ctl::Keys(Action::CaptureWindow)).more(),
            row(
                "line-text-scan",
                "OCR region (copy text)",
                "Hotkey: select a region, its text lands in the clipboard.",
                Ctl::Keys(Action::OcrRegion),
            )
            .more(),
            row(
                "line-copy",
                "Copy last capture",
                "Hotkey: puts the most recent screenshot back on the clipboard.",
                Ctl::Keys(Action::CopyLast),
            )
            .more(),
            row(
                "line-ruler",
                "Measure",
                "Hotkey: select a region and measure distances and angles in it.",
                Ctl::Keys(Action::Measure),
            ),
        ],
    },
    Group {
        title: "Recording",
        rows: &[
            row("line-record", "Video start/stop", "Hotkey: toggle video recording.", Ctl::Keys(Action::RecordVideo)).more(),
            row("line-film", "GIF start/stop", "Hotkey: toggle GIF recording.", Ctl::Keys(Action::RecordGif)).more(),
            row(
                "line-monitor",
                "Video of the full screen",
                "Hotkey: start or stop a video of the whole screen.",
                Ctl::Keys(Action::RecordScreen),
            ),
            row(
                "line-monitor",
                "GIF of the full screen",
                "Hotkey: start or stop a GIF of the whole screen.",
                Ctl::Keys(Action::GifScreen),
            ),
            row(
                "line-window",
                "Video of a window",
                "Hotkey: start or stop a video of one window: the one you pick, or on Windows the area of the window in front.",
                Ctl::Keys(Action::RecordWindow),
            ),
            row(
                "line-pause",
                "Pause or resume recording",
                "Hotkey: pause the running recording, or resume it.",
                Ctl::Keys(Action::PauseRecording),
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
                Ctl::Keys(Action::InstantReplay),
            )
            .more(),
            row("line-power", "Instant replay on/off", "Hotkey: start instant replay, or stop it.", Ctl::Keys(Action::ReplayToggle)),
            row(
                "line-cut",
                "Open in the clip editor",
                "Hotkey: pick a recording and cut it in the clip editor.",
                Ctl::Keys(Action::TrimVideo),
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
                Ctl::Keys(Action::EditImage),
            ),
            row("line-upload", "Upload a file", "Hotkey: pick any file and upload it.", Ctl::Keys(Action::UploadFile)),
            row(
                "line-clipboard",
                "Upload clipboard",
                "Hotkey: upload the copied file, image or text.",
                Ctl::Keys(Action::UploadClipboard),
            ),
            row(
                "line-qr",
                "QR code of copied text",
                "Hotkey: show the copied text as a QR code.",
                Ctl::Keys(Action::QrClipboard),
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

// Listy combo z SettingsPage.qml (UComboBox model, UValueCombo values z suffix).
const DELAY: &[&str] = &["0 ms", "50 ms", "100 ms", "200 ms", "300 ms", "500 ms", "1000 ms", "2000 ms", "3000 ms", "5000 ms", "10000 ms"];
const MONITORS: &[&str] = &["All monitors", "Screen under cursor"];
const COLOR_FORMAT: &[&str] = &["Readable (842 × 317)", "Plain (842x317)", "CSS"];
const PREVIEW_MODES: &[&str] = &["Screenshot", "Measure", "Read text", "Record GIF", "Record video"];
const TOOLBAR_POS: &[&str] = &["Follow selection", "Top left", "Top center", "Top right", "Middle left", "Middle center", "Middle right", "Bottom left", "Bottom center", "Bottom right"];
const MAGNIFIER_PX: &[&str] = &["16 px", "18 px", "20 px", "22 px", "24 px", "26 px"];
const SIZE_HINT: &[&str] = &["Badge at the top", "Icon in the middle"];
const STAMP: &[&str] = &["Text", "Logo image"];
const PATTERN: &[&str] = &["One stamp", "Tiled", "Diagonal tiled", "Four corners", "Diagonal band"];
const WATERMARK_POS: &[&str] = &["Top left", "Top center", "Top right", "Bottom left", "Bottom center", "Bottom right", "Center"];
const STAMP_SIZE: &[&str] = &["25%", "50%", "75%", "100%", "125%", "150%", "200%", "250%", "300%", "400%"];
const OCR: &[&str] = &["PaddleOCR", "Tesseract"];
const LANGUAGE: &[&str] = &["System", "English", "Polski", "Español", "Italiano", "Français", "Русский", "Deutsch", "简体中文"];
const CHANNEL: &[&str] = &["Stable", "Beta"];
const COUNTDOWN: &[&str] = &["0 s", "1 s", "2 s", "3 s", "5 s", "10 s"];
const FPS: &[&str] = &["15 FPS", "30 FPS", "45 FPS", "60 FPS"];
const VIDEO_QUALITY: &[&str] = &["25%", "40%", "50%", "60%", "75%", "90%", "100%"];
const ENCODER: &[&str] = &["Automatic (recommended)", "Software (portable)", "VAAPI", "NVENC (unavailable)"];
const GIF_MAX: &[&str] = &["0 s", "5 s", "10 s", "15 s", "30 s", "60 s", "120 s", "300 s", "600 s"];
const GIF_QUALITY: &[&str] = &["Fast / small", "Balanced", "Best"];
const MIC: &[&str] = &["Default input"];
const REC_STAMP_SIZE: &[&str] = &["50%", "75%", "100%", "125%", "150%", "200%", "300%"];
const AUTO: &[&str] = &["Off", "When Unisic starts", "While a game is running"];
const REPLAY: &[&str] = &["10 s", "15 s", "30 s", "60 s", "120 s", "300 s", "600 s", "1800 s", "3600 s"];
const SOURCE: &[&str] = &["Whole screen", "Game window"];
const INDICATOR: &[&str] = &["Pill", "Compact", "Dot", "Tinted"];
const FRAME: &[&str] = &["As recorded", "Landscape 16:9", "Vertical 9:16", "Square 1:1"];
const CLIP_SIZE: &[&str] = &["As recorded", "1080p", "720p", "480p"];
const LAYOUT: &[&str] = &["Panels", "Top bar", "Bottom bar", "Floating"];
const STROKE: &[&str] = &["1 px", "2 px", "3 px", "4 px", "6 px", "8 px", "10 px", "12 px", "16 px", "20 px", "24 px", "32 px", "48 px", "64 px"];
const TEXT_SIZE: &[&str] = &["8 px", "10 px", "12 px", "14 px", "16 px", "18 px", "20 px", "22 px", "24 px", "28 px", "32 px", "40 px", "48 px", "56 px", "64 px", "72 px", "96 px", "144 px"];
const ICON_STYLE: &[&str] = &["Custom (bundled)", "System (desktop theme)"];
const GIVE_UP: &[&str] = &["30 s", "60 s", "120 s", "300 s", "600 s", "1800 s"];
const SHORTENER: &[&str] = &["is.gd", "TinyURL"];
const FORMAT: &[&str] = &["png", "jpg", "webp", "gif"];
const UPLOAD_FORMAT: &[&str] = &["Same as the saved file", "PNG", "JPEG", "WebP", "GIF"];
const CARD: &[&str] = &["Casual", "Compact", "Small", "Minimal", "Thumbnail"];
const POPUP_POS: &[&str] = &["Top left", "Top center", "Top right", "Bottom left", "Bottom center", "Bottom right"];
const EDGE: &[&str] = &["0 px", "8 px", "16 px", "24 px", "48 px", "64 px", "96 px"];
const HIDE_AFTER: &[&str] = &["0 s", "3 s", "5 s", "8 s", "10 s", "15 s", "30 s", "60 s"];
const SOUND: &[&str] = &["Off", "Shutter", "Click", "Beep", "Ding", "Pop", "Chime", "Blip", "Snap", "Knock"];
const THEME: &[&str] = &["System Theme", "Unisic", "Dark", "Light"];
const TASK: &[&str] = &["Use global actions", "Copy only", "Edit only", "Save only", "Upload only", "Copy + save", "Copy + edit", "Copy + upload", "Save + upload", "Copy + save + upload", "All actions"];
const TASK_DEST: &[&str] = &["Use active destination"];
const TASK_PAIR: Ctl = Ctl::Pair(&Ctl::Combo(TASK, 0, 150.), &Ctl::Combo(TASK_DEST, 0, 150.));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_control_key_is_unique() {
        let mut keys = HashSet::new();
        for (t, pane) in PANES.iter().enumerate() {
            for (g, grp) in pane.iter().enumerate() {
                for (i, r) in grp.rows.iter().enumerate() {
                    assert!(keys.insert(key(t, g, i)), "{}", r.label);
                    if let Ctl::Pair(..) = r.ctl {
                        assert!(keys.insert(key(t, g, i) + PAIR_SECOND), "{}", r.label);
                    }
                }
            }
        }
    }
}
