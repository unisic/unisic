//! The overlay's drawing side: the toolbar's actions and the tool keys.

use super::{
    Overlay, Session,
    toolbar::{self, Action},
    tools::{Tool, Tools},
};
use gpui::{AnyElement, App, Context, Keystroke, Window};

#[derive(Default)]
pub(super) struct Drawing {
    pub tools: Tools,
}

impl Session {
    pub(super) fn act(&mut self, action: Action, cx: &mut Context<Self>) {
        match action {
            Action::Pick(tool) => self.drawing.tools.pick(tool),
            Action::Shapes => self.drawing.tools.toggle_shapes(),
            Action::Undo | Action::Redo => {}
            Action::Confirm => return self.confirm(cx),
            Action::Cancel => return self.finish(Ok(None), cx),
        }
        cx.notify();
    }

    /// The tool letters, once a selection exists (before it, a tool would leave the user
    /// unable to select), and undo/redo. Whether the key was taken.
    pub(super) fn tool_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let m = &key.modifiers;
        let action = match key.key.as_str() {
            "z" if m.control => Some(if m.shift { Action::Redo } else { Action::Undo }),
            "y" if m.control => Some(Action::Redo),
            k if !m.modified() && self.screens.iter().any(|s| s.selection.exists()) => Tool::for_key(k).map(Action::Pick),
            _ => None,
        };
        action.inspect(|&a| self.act(a, cx)).is_some()
    }
}

impl Overlay {
    /// The toolbar by `sel`, this screen's selection in logical pixels.
    pub(super) fn toolbar(&self, sel: [f32; 4], window: &Window, cx: &App) -> AnyElement {
        let view = window.viewport_size();
        let s = self.session.read(cx);
        let state = toolbar::State { tools: &s.drawing.tools, can_undo: false, can_redo: false };
        let session = self.session.clone();
        toolbar::toolbar(sel, (f32::from(view.width), f32::from(view.height)), state, window, move |a, _, cx| {
            session.update(cx, |s, cx| s.act(a, cx))
        })
    }
}
