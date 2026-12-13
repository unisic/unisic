//! Which capture opened the overlays (OverlayController's purpose) and what that names:
//! the badge, the frame colour, the hint and the confirm button (OverlayWindow.qml).

use unisic_kit::theme::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Purpose {
    Shot,
    Measure,
    /// Read text: the crop goes to text recognition.
    Ocr,
    Gif,
    Video,
    Scroll,
}

impl Purpose {
    /// modeLabel: the badge, and the overlay's accessible name.
    pub fn label(self) -> &'static str {
        match self {
            Self::Shot => "Screenshot",
            Self::Measure => "Measure",
            Self::Ocr => "Read text",
            Self::Gif => "Record GIF",
            Self::Video => "Record video",
            Self::Scroll => "Scrolling screenshot",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Shot => "region",
            Self::Measure => "measure",
            Self::Ocr => "ocr",
            Self::Gif => "gif",
            Self::Video => "media-record",
            Self::Scroll => "chevron-down",
        }
    }

    /// Theme.modeColor, which has no scrolling case.
    pub fn colour(self) -> u32 {
        match self {
            Self::Measure => MODE_MEASURE,
            Self::Ocr => MODE_OCR,
            Self::Gif => MODE_GIF,
            Self::Video => MODE_VIDEO,
            Self::Shot | Self::Scroll => MODE_SHOT,
        }
    }

    /// confirmLabel.
    pub fn confirm(self) -> &'static str {
        match self {
            Self::Ocr => "Read text",
            Self::Gif => "Record GIF",
            Self::Video => "Record video",
            Self::Scroll => "Start scrolling",
            Self::Shot | Self::Measure => "Capture",
        }
    }

    /// pickAnnotatedImage rather than pickRegion: the drawing tools, a bare click for the
    /// whole screen, and a crop with the marks in it instead of a place.
    pub fn tools(self) -> bool {
        matches!(self, Self::Shot | Self::Measure | Self::Ocr)
    }

    /// Whether a confirm becomes lastCaptureRegion, which Repeat last region takes.
    pub fn remembered(self) -> bool {
        matches!(self, Self::Shot | Self::Measure)
    }
}

/// The hint bar's text. `window`: W can select the active window; `loupe`: C can copy
/// the loupe's colour.
pub fn hint(purpose: Purpose, measuring: bool, window: bool, loupe: bool) -> String {
    if measuring {
        return "Drag to measure · Tab: distance/size · Ctrl+C copies the sizes · Esc to close".into();
    }
    let mut text = String::from("Drag to select");
    if window {
        text += " · W selects the active window";
    }
    if loupe {
        text += " · C copies the color";
    }
    text += match purpose {
        Purpose::Ocr => " · Ctrl+drag to move · Space/Enter reads the text · Esc to cancel",
        Purpose::Gif => " · Ctrl+drag to move · Space/Enter starts the GIF · Esc to cancel",
        Purpose::Video => " · Ctrl+drag to move · Space/Enter starts the video · Esc to cancel",
        Purpose::Scroll => " · Ctrl+drag to move · Space/Enter starts scrolling capture · Esc to cancel",
        Purpose::Shot | Purpose::Measure => {
            " · click for the whole screen · Ctrl+drag to move · annotate with the toolbar · Space/Enter or double-click to capture · Esc to cancel"
        }
    };
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_purpose_names_its_badge_button_and_colour() {
        let all = [Purpose::Shot, Purpose::Measure, Purpose::Ocr, Purpose::Gif, Purpose::Video, Purpose::Scroll];
        let named: Vec<_> = all.iter().map(|p| (p.label(), p.confirm(), p.icon())).collect();
        assert_eq!(
            named,
            [
                ("Screenshot", "Capture", "region"),
                ("Measure", "Capture", "measure"),
                ("Read text", "Read text", "ocr"),
                ("Record GIF", "Record GIF", "gif"),
                ("Record video", "Record video", "media-record"),
                ("Scrolling screenshot", "Start scrolling", "chevron-down"),
            ]
        );
        assert_eq!(all.map(Purpose::colour), [MODE_SHOT, MODE_MEASURE, MODE_OCR, MODE_GIF, MODE_VIDEO, MODE_SHOT]);
        assert_eq!(all.map(Purpose::tools), [true, true, true, false, false, false]);
        assert_eq!(all.map(Purpose::remembered), [true, true, false, false, false, false]);
    }

    #[test]
    fn the_hint_names_what_confirm_does() {
        assert_eq!(
            hint(Purpose::Shot, false, true, true),
            "Drag to select · W selects the active window · C copies the color · click for the whole screen · Ctrl+drag to move · annotate with the toolbar · Space/Enter or double-click to capture · Esc to cancel"
        );
        assert_eq!(hint(Purpose::Gif, false, false, false), "Drag to select · Ctrl+drag to move · Space/Enter starts the GIF · Esc to cancel");
        assert_eq!(hint(Purpose::Ocr, false, false, true), "Drag to select · C copies the color · Ctrl+drag to move · Space/Enter reads the text · Esc to cancel");
        assert!(hint(Purpose::Shot, true, true, true).starts_with("Drag to measure · Tab"));
    }
}
