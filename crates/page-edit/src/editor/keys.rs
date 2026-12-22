//! shortcutScope's Keys.onPressed: one chain, the first match wins.

use super::window::{Command, SessionCommand};
use gpui::Keystroke;
use unisic_annotate::Arrange;
use unisic_tools::{Context, tools::tool_for_shortcut};

/// What `key` does in the editor; None leaves it to whoever else wants it. "Ctrl" asks
/// only that Ctrl is held. `ocr` is the text selection mode, `selection` whether marks
/// are selected.
pub fn shortcut(key: &Keystroke, ocr: bool, selection: bool) -> Option<Command> {
    let m = &key.modifiers;
    let k = key.key.as_str();
    let cmd = unisic_kit::kit::cmd(m);
    let step = if m.shift { 10. } else { 1. };
    Some(match k {
        "z" if cmd => {
            if m.shift {
                Command::Redo
            } else {
                Command::Undo
            }
        }
        "y" if cmd => Command::Redo,
        "s" if cmd && m.shift => Command::SaveAs,
        "s" if cmd => Command::Save,
        "w" if cmd => Command::Close,
        "p" if cmd => Command::Session(SessionCommand::Print),
        "c" if cmd && ocr => Command::Session(SessionCommand::CopyOcrSelection),
        "c" if cmd => Command::Copy,
        "x" if cmd && !ocr && selection => Command::Cut,
        "v" if cmd && !ocr => Command::Paste,
        "a" if cmd && ocr => Command::Session(SessionCommand::OcrSelectAll),
        "a" if cmd => Command::SelectAll,
        "d" if cmd && !ocr => Command::Duplicate,
        "]" | "}" if cmd && !ocr => Command::Arrange(if m.shift || k == "}" { Arrange::ToFront } else { Arrange::Forward }),
        "[" | "{" if cmd && !ocr => Command::Arrange(if m.shift || k == "{" { Arrange::ToBack } else { Arrange::Backward }),
        "u" if cmd => Command::Session(SessionCommand::Upload),
        "+" | "=" if cmd => Command::ZoomIn,
        "-" if cmd => Command::ZoomOut,
        "0" if cmd => Command::Fit,
        "1" if cmd => Command::Actual,
        "delete" | "backspace" if selection => Command::Delete,
        _ if !m.modified() && !ocr && tool_for_shortcut(k, Context::Editor).is_some() => Command::Pick(tool_for_shortcut(k, Context::Editor)?),
        "enter" if cmd && !ocr => Command::CopyAndClose,
        "left" if selection => Command::Nudge(-step, 0.),
        "right" if selection => Command::Nudge(step, 0.),
        "up" if selection => Command::Nudge(0., -step),
        "down" if selection => Command::Nudge(0., step),
        "escape" => Command::Escape,
        _ => return None,
    })
}

/// The keys of the text being typed on the picture: all but Tab, which types nothing.
/// The drawing finishes the text on Ctrl+Enter and breaks the line on Enter.
pub fn text_key(key: &Keystroke) -> Option<Keystroke> {
    (key.key != "tab").then(|| key.clone())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Clip {
    Copy,
    Cut,
    Paste,
}

/// The clipboard's keys in the text being typed, a TextEdit's: Ctrl+C, Ctrl+X and Ctrl+V,
/// and Ctrl+Insert, Shift+Delete and Shift+Insert.
pub fn text_clip(key: &Keystroke) -> Option<Clip> {
    let m = &key.modifiers;
    let (ctrl, shift) = (unisic_kit::kit::cmd(m) && !m.shift && !m.alt, m.shift && !m.control && !m.platform && !m.alt);
    match key.key.as_str() {
        "c" | "insert" if ctrl => Some(Clip::Copy),
        "x" if ctrl => Some(Clip::Cut),
        "delete" if shift => Some(Clip::Cut),
        "v" if ctrl => Some(Clip::Paste),
        "insert" if shift => Some(Clip::Paste),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Modifiers;

    fn key(spec: &str) -> Keystroke {
        let mut parts: Vec<&str> = spec.split('+').collect();
        let key = if spec.ends_with('+') { "+" } else { parts.pop().unwrap_or_default() };
        let has = |m: &str| parts.contains(&m);
        Keystroke { modifiers: Modifiers { control: has("ctrl"), shift: has("shift"), alt: has("alt"), ..Default::default() }, key: key.into(), key_char: None }
    }

    fn hit(spec: &str, ocr: bool, selection: bool) -> Option<Command> {
        shortcut(&key(spec), ocr, selection)
    }

    #[test]
    fn the_chain_in_its_order() {
        use Command::*;
        let plain = |spec| hit(spec, false, false);
        assert_eq!((plain("ctrl+z"), plain("ctrl+shift+z"), plain("ctrl+y")), (Some(Undo), Some(Redo), Some(Redo)));
        assert_eq!((plain("ctrl+shift+s"), plain("ctrl+s"), plain("ctrl+w")), (Some(SaveAs), Some(Save), Some(Close)));
        assert_eq!((plain("ctrl+p"), plain("ctrl+u")), (Some(Session(SessionCommand::Print)), Some(Session(SessionCommand::Upload))));
        assert_eq!((plain("ctrl+c"), plain("ctrl+v"), plain("ctrl+a"), plain("ctrl+d")), (Some(Copy), Some(Paste), Some(SelectAll), Some(Duplicate)));
        assert_eq!((plain("ctrl+]"), plain("ctrl+shift+]"), plain("ctrl+}")), (Some(Arrange(self::Arrange::Forward)), Some(Arrange(self::Arrange::ToFront)), Some(Arrange(self::Arrange::ToFront))));
        assert_eq!((plain("ctrl+["), plain("ctrl+shift+["), plain("ctrl+{")), (Some(Arrange(self::Arrange::Backward)), Some(Arrange(self::Arrange::ToBack)), Some(Arrange(self::Arrange::ToBack))));
        assert_eq!((plain("ctrl+="), plain("ctrl++"), plain("ctrl+-"), plain("ctrl+0"), plain("ctrl+1")), (Some(ZoomIn), Some(ZoomIn), Some(ZoomOut), Some(Fit), Some(Actual)));
        assert_eq!((plain("ctrl+enter"), plain("enter"), plain("escape")), (Some(CopyAndClose), None, Some(Escape)));
        assert_eq!((plain("r"), plain("k"), plain("q"), plain("shift+r")), (Some(Pick(unisic_tools::Tool::Rect)), Some(Pick(unisic_tools::Tool::CutOut)), None, None));
    }

    #[test]
    fn the_selection_takes_delete_and_the_arrows() {
        use Command::*;
        assert_eq!((hit("delete", false, false), hit("left", false, false)), (None, None));
        assert_eq!((hit("delete", false, true), hit("shift+backspace", false, true)), (Some(Delete), Some(Delete)));
        assert_eq!((hit("left", false, true), hit("shift+down", false, true)), (Some(Nudge(-1., 0.)), Some(Nudge(0., 10.))));
        assert_eq!((hit("ctrl+x", false, false), hit("ctrl+x", true, true), hit("ctrl+x", false, true)), (None, None, Some(Cut)));
    }

    #[test]
    fn text_selection_mode_takes_copy_and_select_all_and_drops_the_editing_keys() {
        use Command::*;
        let ocr = |spec| hit(spec, true, false);
        assert_eq!((ocr("ctrl+c"), ocr("ctrl+a")), (Some(Session(SessionCommand::CopyOcrSelection)), Some(Session(SessionCommand::OcrSelectAll))));
        assert_eq!((ocr("ctrl+v"), ocr("ctrl+d"), ocr("ctrl+]"), ocr("r"), ocr("ctrl+enter")), (None, None, None, None, None));
        // The buttons are disabled then, the keys are not.
        assert_eq!((ocr("ctrl+s"), ocr("ctrl+z"), ocr("ctrl+u")), (Some(Save), Some(Undo), Some(Session(SessionCommand::Upload))));
    }

    #[test]
    fn a_text_being_typed_finishes_on_ctrl_enter() {
        let finish = text_key(&key("ctrl+enter")).expect("kept");
        assert!(finish.key == "enter" && finish.modifiers.control, "the drawing finishes on it");
        assert!(!text_key(&key("enter")).expect("kept").modifiers.control, "a plain Enter is a new line");
        assert!(text_key(&key("tab")).is_none() && text_key(&key("shift+tab")).is_none());
        assert_eq!(text_key(&key("a")).map(|k| k.key), Some("a".into()));
    }

    #[test]
    fn the_words_being_typed_take_the_clipboard_keys() {
        let clip = |spec| text_clip(&key(spec));
        assert_eq!([clip("ctrl+c"), clip("ctrl+insert"), clip("ctrl+x"), clip("shift+delete"), clip("ctrl+v"), clip("shift+insert")], [Some(Clip::Copy), Some(Clip::Copy), Some(Clip::Cut), Some(Clip::Cut), Some(Clip::Paste), Some(Clip::Paste)]);
        assert_eq!([clip("c"), clip("delete"), clip("ctrl+shift+v"), clip("ctrl+a")], [None; 4]);
    }
}
