// The floating preview, after unisic/qml/PreviewWindow.qml: one capture in a small
// frameless window that stays over the others, with a bar to move it by, the actions
// that make sense for a file, and an opacity slider.
//
// The original runs it as a layer-shell surface on KDE so it can stay above a
// fullscreen window. Here it is an ordinary window, moved and resized by the
// compositor, and KWin is asked to keep it above.

use crate::{after, files};
use gpui::{
    App, AppContext, Bounds, Context, CursorStyle, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, Pixels, Point,
    ResizeEdge, Window, WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowKind, WindowOptions, canvas, div,
    img, point, prelude::*, px, size,
};
use std::path::{Path, PathBuf};
use unisic_kit::{
    feedback::{show_toast, tip},
    kit::*,
    theme::*,
};

const TITLE: &str = "Unisic Preview";
const BAR: f32 = 40.;
/// With a file behind it the bar carries five more buttons.
const MIN_W: f32 = 380.;
const MIN_W_BARE: f32 = 280.;
const MIN_H: f32 = 160.;
const OPACITY: (f32, f32) = (0.2, 1.0);

struct Preview {
    file: PathBuf,
    /// False for a picture with no file of its own behind it (the capture card's).
    actions: bool,
    opacity: f32,
    pinned: bool,
    /// Where the bar was pressed; a move starts 6 px from there.
    press: Option<Point<Pixels>>,
    sliding: bool,
    /// The file is a scratch copy made for this window (openPreview's), gone with it.
    temp: bool,
}

impl Drop for Preview {
    fn drop(&mut self) {
        if self.temp {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

/// cardW and cardH: the picture at its own size, or shrunk to 70% of the screen, under the bar.
fn card_size(image: (u32, u32), screen: (f32, f32), min_w: f32) -> (f32, f32) {
    let (w, h) = (image.0.max(1) as f32, image.1.max(1) as f32);
    let fit = 1f32.min(screen.0 * 0.7 / w).min((screen.1 * 0.7 - BAR) / h);
    (min_w.max((w * fit).round()), (h * fit).round() + BAR)
}

/// App.previewFromHistory: `file` in a floating preview of its own.
pub fn open(file: &Path, cx: &mut App) {
    open_with(file, true, cx)
}

/// `actions` false leaves the bar with the pin, the slider and Close: for a picture
/// shown from a scratch file, which Edit or Show in folder must not be offered for.
pub fn open_with(file: &Path, actions: bool, cx: &mut App) {
    open_preview(file, actions, false, cx)
}

/// App.showQr: the code of `text` in a preview of its own, or an error toast that says why not.
pub fn show_qr(text: &str, cx: &mut App) {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let file = std::env::temp_dir().join(format!("unisic-gpui-preview-{}-{}.png", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    match page_servers::sources::qr_image(text) {
        Err(why) => show_toast(cx, why, true),
        Ok(qr) if qr.save(&file).is_err() => show_toast(cx, "Could not create QR code", true),
        Ok(_) => {
            open_preview(&file, false, true, cx);
            show_toast(cx, "QR code preview", false);
        }
    }
}

fn open_preview(file: &Path, actions: bool, temp: bool, cx: &mut App) {
    let min_w = if actions { MIN_W } else { MIN_W_BARE };
    let file = file.to_path_buf();
    let probe = file.clone();
    let dimensions = cx.background_spawn(async move { unisic_capture::image::image_dimensions(&probe) });
    cx.spawn(async move |cx| {
        let Ok(dimensions) = dimensions.await else {
            cx.update(|cx| show_toast(cx, format!("Can't open {} for preview", files::file_name(&file)), true));
            if temp {
                let _ = std::fs::remove_file(&file);
            }
            return;
        };
        let opened = cx.update(|cx| {
            let screen = cx.primary_display().map(|d| d.bounds().size).unwrap_or(size(px(1920.), px(1080.)));
            let (w, h) = card_size(dimensions, (screen.width.into(), screen.height.into()), min_w);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(w), px(h)), cx))),
                window_min_size: Some(size(px(min_w), px(MIN_H))),
                kind: WindowKind::Normal,
                window_decorations: Some(WindowDecorations::Client),
                window_background: WindowBackgroundAppearance::Transparent,
                app_id: Some("app.unisic.UnisicGpui".into()),
                titlebar: None,
                ..Default::default()
            };
            cx.open_window(options, move |window, cx| {
                window.set_window_title(TITLE);
                cx.new(|_| Preview { file, actions, opacity: 1., pinned: true, press: None, sliding: false, temp })
            })
        });
        match opened.await {
            Ok(_) => cx.update(|cx| keep_above(true, cx)),
            Err(e) => eprintln!("unisic-gpui: preview: {e}"),
        }
    })
    .detach();
}

// shortcut: every preview of ours follows the last pin pressed, as KWin is told by
// title; give each window its own caption if two previews with different pins matter.
fn keep_above(on: bool, cx: &mut App) {
    let wait = cx.background_executor().timer(std::time::Duration::from_millis(300));
    cx.background_spawn(async move {
        // The window has to be mapped before KWin lists it.
        wait.await;
        if let Err(e) = unisic_capture::keep_window_above(TITLE, on) {
            eprintln!("unisic-gpui: preview: not kept above: {e}");
        }
    })
    .detach();
}

impl Preview {
    /// The slider's value from a pointer position: its track runs 90 px, starting
    /// 10 px inside a 110 px slider that ends 46 px from the window's right edge.
    fn slide(&mut self, x: Pixels, window: &Window, cx: &mut Context<Self>) {
        let left = f32::from(window.viewport_size().width) - 8. - 30. - 8. - 110. + 10.;
        let ratio = ((f32::from(x) - left) / 90.).clamp(0., 1.);
        self.opacity = ((OPACITY.0 + ratio * (OPACITY.1 - OPACITY.0)) * 100.).round() / 100.;
        cx.notify();
    }
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, glyph: &'static str, name: &'static str, live: bool| {
            let face = if live { icon_button(id, glyph, 16., false).into_any_element() } else { icon_button_inert(id, glyph, 16.).into_any_element() };
            div().id((id, 1usize)).size(px(30.)).flex_none().child(div().size(px(30.)).flex().items_center().justify_center().child(face)).tooltip(tip(name))
        };
        // A press on a control is not a press on the bar.
        let own_press = |d: gpui::Stateful<gpui::Div>| d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let file = self.file.clone();
        let actions = div()
            .flex()
            .gap(px(4.))
            .child(own_press(button("edit", "edit", "Edit", after::EDIT_FILE.is_some())).on_click(cx.listener(|this, _, window, cx| {
                if let Some(edit) = after::EDIT_FILE {
                    edit(&this.file, cx);
                    window.remove_window();
                }
            })))
            .child(own_press(button("copy", "edit-copy", "Copy image", true)).on_click(cx.listener(|this, _, _, cx| files::copy_image(this.file.clone(), cx))))
            .child(own_press(button("upload", "upload-cloud", "Upload", after::UPLOAD_FILE.is_some())).on_click(cx.listener(|this, _, _, cx| {
                if let Some(upload) = after::UPLOAD_FILE {
                    upload(&this.file, cx);
                }
            })))
            .child(own_press(button("ocr", "ocr", "Copy text (OCR)", after::OCR_FILE.is_some())).on_click(cx.listener(|this, _, _, cx| {
                if let Some(ocr) = after::OCR_FILE {
                    ocr(&this.file, cx);
                }
            })))
            .child(own_press(button("folder", "folder-open", "Show in folder", true)).on_click(cx.listener(|this, _, _, cx| cx.reveal_path(&this.file))));
        let pin = div()
            .id("pin-box")
            .child(icon_button("pin", "window-pin", 16., self.pinned).size(px(30.)))
            .tooltip(tip(if self.pinned { "Unpin (drop below fullscreen)" } else { "Pin on top" }))
            .on_click(cx.listener(|this, _, _, cx| {
                this.pinned ^= true;
                keep_above(this.pinned, cx);
                cx.notify();
            }));
        let ratio = (self.opacity - OPACITY.0) / (OPACITY.1 - OPACITY.0);
        let bar = div()
            .id("bar")
            .role(gpui::Role::TitleBar)
            .aria_label("Preview window bar")
            .aria_description("Drag to move the preview")
            .h(px(BAR))
            .flex_none()
            .px(px(8.))
            .flex()
            .items_center()
            .bg(rgb(SURFACE))
            .when(self.press.is_some(), |d| d.cursor(CursorStyle::ClosedHand))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, _| this.press = Some(ev.position)),
            )
            .child(own_press(pin))
            .when(self.actions, |d| d.child(div().ml(px(4.)).child(actions)))
            .child(div().flex_1())
            .child(
                own_press(div().id("opacity-box").aria_label("Preview opacity").child(slider("opacity", ratio).w(px(110.)))).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.sliding = true;
                        this.slide(ev.position.x, window, cx);
                    }),
                ),
            )
            .child(div().ml(px(8.)).child(own_press(button("close", "close", "Close", true)).on_click(|_, window, _| window.remove_window())));
        // Three short strokes across the corner, as the original's Canvas draws them.
        let grip = div()
            .id("grip")
            .absolute()
            .right_0()
            .bottom_0()
            .size(px(22.))
            .cursor(CursorStyle::ResizeUpLeftDownRight)
            .aria_label("Resize the preview")
            .aria_description("Drag to resize; the aspect ratio is kept")
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                cx.stop_propagation();
                window.start_window_resize(ResizeEdge::BottomRight);
            })
            .child(
                canvas(
                    |_, _, _| (),
                    |bounds, (), window, _| {
                        let (right, bottom) = (bounds.right() - px(3.), bounds.bottom() - px(3.));
                        for i in 1..=3 {
                            let reach = px(i as f32 * 5.);
                            let mut path = gpui::PathBuilder::stroke(px(1.5));
                            path.move_to(point(right, bottom - reach));
                            path.line_to(point(right - reach, bottom));
                            if let Ok(path) = path.build() {
                                window.paint_path(path, alpha(0xFFFFFF, 0.3));
                            }
                        }
                    },
                )
                .size_full(),
            );
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(RADIUS_M))
            .bg(rgb(BACKGROUND))
            .border_1()
            .border_color(DIVIDER)
            .opacity(self.opacity)
            .font_family(FONT_FAMILY)
            .text_color(rgb(TEXT_PRIMARY))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if ev.pressed_button != Some(MouseButton::Left) {
                    (this.press, this.sliding) = (None, false);
                } else if this.sliding {
                    this.slide(ev.position.x, window, cx);
                } else if let Some(from) = this.press
                    && (f32::from(ev.position.x - from.x).abs() > 6. || f32::from(ev.position.y - from.y).abs() > 6.)
                {
                    this.press = None;
                    window.start_window_move();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| (this.press, this.sliding) = (None, false)),
            )
            .child(bar)
            .child(img(file).flex_1().min_h_0().w_full().object_fit(ObjectFit::Contain))
            .child(grip)
    }
}

#[cfg(test)]
mod tests {
    use super::{Preview, card_size, show_qr};

    #[gpui::test]
    fn a_qr_code_opens_in_a_preview_and_its_file_goes_with_it(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| show_qr("   ", cx));
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.windows().is_empty()), "nothing to encode, no window");
        cx.update(|cx| show_qr("https://unisic.app/x", cx));
        cx.run_until_parked();
        let window = cx.update(|cx| cx.windows()[0]).downcast::<Preview>().unwrap();
        let (file, actions) = window.read_with(cx, |p, _| (p.file.clone(), p.actions)).unwrap();
        assert!(file.exists() && !actions, "a bare preview of a scratch PNG");
        assert_eq!(unisic_capture::image::image_dimensions(&file).unwrap(), (360, 360));
        window.update(cx, |_, window, _| window.remove_window()).unwrap();
        cx.run_until_parked();
        assert!(!file.exists());
    }

    #[test]
    fn the_card_fits_the_picture_or_seven_tenths_of_the_screen() {
        // Small pictures keep their size but never go under the bar's buttons.
        assert_eq!(card_size((640, 400), (1920., 1080.), 380.), (640., 440.));
        assert_eq!(card_size((100, 50), (1920., 1080.), 380.), (380., 90.));
        // 3840x2160 on 1920x1080: the width allows 0.35, the height (756 - 40) / 2160.
        let (w, h) = card_size((3840, 2160), (1920., 1080.), 380.);
        assert_eq!((w, h), ((3840f32 * 716. / 2160.).round(), 716. + 40.));
    }
}
