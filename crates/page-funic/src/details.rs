//! The sheet that changes the tags, the collection and the expiry of the chosen files.

use crate::{FunicPage, at};
use gpui::{AnyElement, Context, Entity, FontWeight, div, prelude::*, px};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use unisic_history::label::{self, Zoned};
use unisic_i18n::{arg, tr};
use unisic_kit::{
    combo::combo_box,
    input::{TextInput, text_field},
    kit::*,
    theme::*,
    tiles::sheet,
};

const EXPIRY: [&str; 6] = ["No change", "Never", "In a day", "In a week", "In a month", "In a year"];
/// The seconds of `EXPIRY` from the third on.
const SECONDS: [u32; 4] = [86_400, 7 * 86_400, 30 * 86_400, 365 * 86_400];

pub struct Details {
    names: Vec<String>,
    /// Tags of the chosen files that Save takes off all of them.
    off: BTreeSet<String>,
    add: Entity<TextInput>,
    /// 0 changes nothing, 1 takes the files out, then the collections.
    pub collection: usize,
    expiry: usize,
    pub saving: bool,
}

/// What Save sends: only what was touched.
fn patch(typed: &str, off: &BTreeSet<String>, collection: Option<Option<i64>>, expiry: usize) -> Value {
    let mut patch = Map::new();
    let add: Vec<&str> = typed.split(',').map(str::trim).filter(|t| !t.is_empty()).collect();
    if !add.is_empty() {
        patch.insert("add_tags".into(), json!(add));
    }
    if !off.is_empty() {
        patch.insert("remove_tags".into(), json!(off));
    }
    if let Some(id) = collection {
        patch.insert("collection".into(), json!(id));
    }
    if expiry > 0 {
        patch.insert("expires".into(), json!(expiry.checked_sub(2).map(|i| SECONDS[i])));
    }
    Value::Object(patch)
}

impl FunicPage {
    pub(crate) fn open_details(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        if names.is_empty() || self.trash {
            return;
        }
        self.sheet_scroll.set_offset(Default::default());
        let add = cx.new(|cx| TextInput::new(&"funic-add-tags".into(), "", cx));
        self.details = Some(Details { names, off: BTreeSet::new(), add, collection: 0, expiry: 0, saving: false });
        cx.notify();
    }

    pub(crate) fn close_details(&mut self, cx: &mut Context<Self>) {
        self.details = None;
        self.refocus = true;
        cx.notify();
    }

    pub(crate) fn type_tags(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(d) = &mut self.details {
            d.add = cx.new(|cx| TextInput::new(&"funic-add-tags".into(), text, cx));
        }
    }

    pub(crate) fn save_details(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.details.as_mut().filter(|d| !d.saving) else { return };
        let collection = match d.collection {
            0 => None,
            i => Some(i.checked_sub(2).and_then(|i| self.choices.collections.get(i)).map(|c| c.id)),
        };
        let patch = patch(d.add.read(cx).text(), &d.off, collection, d.expiry);
        if patch == json!({}) {
            return self.close_details(cx);
        }
        d.saving = true;
        let names = d.names.clone();
        self.change(names, patch, true, cx);
    }

    pub(crate) fn details_sheet(&self, page_h: f32, now: &Zoned, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.details.as_ref()?;
        let files: Vec<_> = self.list.iter().filter(|i| d.names.contains(&i.name)).collect();
        let tags: BTreeSet<&String> = files.iter().flat_map(|i| &i.tags).collect();
        let quiet = |text: String| div().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).child(text);
        let about = match files[..] {
            [one] => {
                let added = label::tile_time(at(one.created, now), now);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().truncate().text_size(px(FONT_M)).font_weight(FontWeight::MEDIUM).child(one.original.clone()))
                    .child(quiet(format!("{added} · {}", label::size_text(one.size))))
            }
            _ => div(),
        };
        let chips = tags.into_iter().enumerate().map(|(i, tag)| {
            let name = tag.clone();
            chip(("funic-tag-chip", i), format!("#{tag}"), !d.off.contains(tag)).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(d) = &mut this.details
                    && !d.off.remove(&name)
                {
                    d.off.insert(name.clone());
                }
                cx.notify();
            }))
        });
        let chips = div().flex().flex_wrap().gap(px(SPACING_S)).children(chips.collect::<Vec<_>>());
        let add = text_field("funic-add-tags", "", tr("Add tags, separated by commas"), "line-tag").input(&d.add).w_full();
        let body = div()
            .flex()
            .flex_col()
            .gap(px(SPACING_L))
            .child(about)
            .child(labeled(tr("Tags"), div().flex().flex_col().gap(px(SPACING_S)).child(chips).child(add)))
            .when(!self.choices.collections.is_empty(), |b| {
                let combo = combo_box("funic-move", self.choices.moves, d.collection)
                    .label(|ix, s| match ix {
                        0 => tr("No change"),
                        1 => tr("No collection"),
                        _ => s,
                    })
                    .aria_label(tr("Collection"))
                    .w_full()
                    .on_select(cx.listener(|this, ix: &usize, _, cx| {
                        this.details.iter_mut().for_each(|d| d.collection = *ix);
                        cx.notify();
                    }));
                b.child(labeled(tr("Collection"), combo))
            })
            .child(labeled(
                tr("Expires"),
                combo_box("funic-expiry", &EXPIRY, d.expiry).label(|_, s| tr(s)).aria_label(tr("Expires")).w_full().on_select(cx.listener(|this, ix: &usize, _, cx| {
                    this.details.iter_mut().for_each(|d| d.expiry = *ix);
                    cx.notify();
                })),
            ));
        let footer = div()
            .flex()
            .justify_end()
            .gap(px(SPACING_M))
            .child(button("funic-cancel", tr("Cancel"), "", Variant::Ghost, false).on_click(cx.listener(|this, _, _, cx| this.close_details(cx))))
            .child(button("funic-save", if d.saving { tr("Saving…") } else { tr("Save") }, "", Variant::Filled, false).map(|b| {
                if d.saving { disabled(b, 0.4) } else { b.on_click(cx.listener(|this, _, _, cx| this.save_details(cx))) }
            }));
        let title = match d.names.len() {
            1 => tr("File details").to_string(),
            n => arg(tr("Details of %1 files"), &[&n]),
        };
        let page = cx.weak_entity();
        Some(sheet(title, body, footer, (&self.sheet_focus, &self.sheet_scroll), page_h, move |_, cx| {
            let _ = page.update(cx, |this, cx| this.close_details(cx));
        }))
    }
}

#[cfg(test)]
#[test]
fn save_sends_only_what_was_touched() {
    assert_eq!(patch(" , ", &BTreeSet::new(), None, 0), json!({}));
    let off = BTreeSet::from(["old".to_string()]);
    assert_eq!(patch("a, b c,", &off, Some(None), 1), json!({ "add_tags": ["a", "b c"], "remove_tags": ["old"], "collection": null, "expires": null }));
    assert_eq!(patch("", &BTreeSet::new(), Some(Some(7)), 3), json!({ "collection": 7, "expires": 604_800 }));
}
