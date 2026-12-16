// The steps on the main window itself: its header search, the Capture page's layout and
// the Settings page's file name field. Each shows the page it needs and puts back the
// one that was up.
use crate::{Main, Unisic, pages::Page, search};
use gpui::{AnyWindowHandle, App, AsyncApp, Context, Task, Window, WindowHandle};
use page_settings::SettingsPage;
use std::time::Duration;
use unisic_i18n::trc;
use unisic_kit::kit;

const CLOSED: &str = "SKIP (the main window is not open)";

fn main_window(cx: &App) -> Option<WindowHandle<Unisic>> {
    cx.try_global::<Main>().and_then(|main| main.window)
}

/// The page that is up, and the Settings pane when it is that page.
type Was = (Page, Option<&'static str>);

fn was(this: &Unisic, cx: &App) -> Was {
    let pane = this.page_view.clone().downcast::<SettingsPage>().ok().map(|page| page.read(cx).at().0);
    (this.page, pane)
}

fn back(this: &mut Unisic, (page, pane): Was, cx: &mut Context<Unisic>) {
    if let Some(pane) = pane {
        cx.set_global(kit::SettingsAt(Some((pane, "".into()))));
    }
    this.go(page, cx);
}

async fn pause(cx: &AsyncApp) {
    cx.background_executor().timer(Duration::from_millis(100)).await;
}

fn draw(window: WindowHandle<Unisic>, cx: &mut AsyncApp) {
    let _ = AnyWindowHandle::from(window).update(cx, |_, window, cx| window.draw(cx).clear(cx));
}

pub fn capture_layout(cx: &mut App) -> Task<String> {
    let Some(window) = main_window(cx) else { return Task::ready(CLOSED.into()) };
    cx.spawn(async move |cx| {
        let Ok(was) = window.update(cx, |this, _, cx| {
            let was = was(this, cx);
            this.go(Page::Capture, cx);
            was
        }) else {
            return CLOSED.into();
        };
        // The page measures its Recent strip in one frame and places it in the next.
        for _ in 0..3 {
            draw(window, cx);
            pause(cx).await;
        }
        let result = window.update(cx, |this, window, cx| {
            let page = this.page_view.clone().downcast::<page_capture::CapturePage>();
            let result = page.map_or("FAIL (the Capture page did not open)".into(), |page| page.read(cx).layout_check(window, cx));
            back(this, was, cx);
            result
        });
        result.unwrap_or_else(|_| CLOSED.into())
    })
}

pub fn leave_field(cx: &mut App) -> Task<String> {
    let Some(window) = main_window(cx) else { return Task::ready(CLOSED.into()) };
    cx.spawn(async move |cx| {
        let Ok((was, Some(page))) = window.update(cx, |this, _, cx| {
            let was = was(this, cx);
            this.go(Page::Settings, cx);
            (was, this.page_view.clone().downcast::<SettingsPage>().ok())
        }) else {
            return CLOSED.into();
        };
        pause(cx).await;
        // Not inside an update of the window's view: the check draws frames of its own.
        let result = AnyWindowHandle::from(window).update(cx, |_, window, cx| page_settings::leave_field_check(&page, window, cx));
        if was.0 != Page::Settings {
            let _ = window.update(cx, |this, _, cx| back(this, was, cx));
        }
        result.unwrap_or_else(|_| CLOSED.into())
    })
}

fn type_in(this: &mut Unisic, words: &str, window: &mut Window, cx: &mut Context<Unisic>) -> Vec<search::Row> {
    this.search.update(cx, |field, cx| {
        field.clear(window, cx);
        field.insert_token(words, 0, window, cx);
    });
    this.results(cx).0
}

fn settings_at(this: &Unisic, cx: &App) -> (bool, &'static str, String) {
    let at = this.page_view.clone().downcast::<SettingsPage>().ok().map(|page| {
        let (pane, query) = page.read(cx).at();
        (pane, query.to_owned())
    });
    let (pane, query) = at.unwrap_or_default();
    (this.page == Page::Settings, pane, query)
}

// The field, an action, a category and the dismiss; then the category's row is run.
fn search_first(this: &mut Unisic, window: &mut Window, cx: &mut Context<Unisic>) -> Result<String, String> {
    let panes = &page_settings::TABS[..page_settings::tabs()];
    let width = this.search_width.get();
    if !(160. ..=440.).contains(&width) || width > f32::from(window.viewport_size().width) {
        return Err(format!("the field is {width} px wide, outside 160..440 or the window"));
    }
    let actions = search::EVERYTHING.len();
    if actions < 2 || panes.len() < 9 {
        return Err(format!("{actions} action(s) and {} categories to find", panes.len()));
    }
    let action = trc("HeaderSearch", search::EVERYTHING[1].0);
    if type_in(this, action, window, cx).first().is_none_or(|row| row.title != action) {
        return Err(format!("typing {action:?} did not list that action first"));
    }
    // The list needs the field to have the keyboard, which an inactive window does not give.
    let active = window.is_window_active();
    if active && this.flyout(window, cx).is_none() {
        return Err("the list is not open while the field has the keyboard".into());
    }
    let listed = |rows: &[search::Row], pane: &'static str| rows.iter().position(|row| row.run == search::Run::Pane(pane));
    if listed(&type_in(this, trc("SettingsPage", panes[7].0), window, cx), panes[7].0).is_none() {
        return Err(format!("typing {:?} did not list that category", panes[7].0));
    }
    this.dismiss_search(window, cx);
    if !this.search.read(cx).text().is_empty() || this.flyout(window, cx).is_some() {
        return Err("dismiss did not empty the field and close the list".into());
    }
    let Some(row) = listed(&type_in(this, trc("SettingsPage", panes[8].0), window, cx), panes[8].0) else {
        return Err(format!("typing {:?} did not list that category", panes[8].0));
    };
    this.run_result(row, window, cx);
    Ok(if active { String::new() } else { ", list not checked: window inactive".into() })
}

pub fn header_search(cx: &mut App) -> Task<String> {
    const WORDS: &str = "loupe";
    let Some(window) = main_window(cx) else { return Task::ready(CLOSED.into()) };
    cx.spawn(async move |cx| {
        let Ok((was, first, width)) = window.update(cx, |this, window, cx| (was(this, cx), search_first(this, window, cx), this.search_width.get())) else {
            return CLOSED.into();
        };
        let mut result = first;
        // A result's page switch is an action the window takes after this turn.
        pause(cx).await;
        if result.is_ok() {
            let pane = page_settings::TABS[8].0;
            let routed = window.update(cx, |this, window, cx| {
                if settings_at(this, cx) != (true, pane, String::new()) {
                    return Err(format!("the {pane} category did not open that Settings pane"));
                }
                let rows = type_in(this, WORDS, window, cx);
                if rows.last().is_none_or(|row| row.run != search::Run::Search(WORDS.into())) {
                    return Err("the last match is not the Settings search".into());
                }
                this.run_result(rows.len() - 1, window, cx);
                Ok(())
            });
            if let Ok(Err(why)) = routed {
                result = Err(why);
            }
            pause(cx).await;
        }
        let ended = window.update(cx, |this, _, cx| {
            let query = settings_at(this, cx).2;
            back(this, was, cx);
            query
        });
        match (result, ended) {
            (_, Err(_)) => CLOSED.into(),
            (Err(why), _) => format!("FAIL ({why})"),
            (Ok(_), Ok(query)) if query != WORDS => format!("FAIL (the Settings search holds {query:?}, not {WORDS:?})"),
            (Ok(note), _) => format!("PASS ({width} px field; action, category, dismiss and both Settings routes{note})"),
        }
    })
}
