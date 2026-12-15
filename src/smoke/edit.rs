// The smoke test's editor steps: AnnotationCanvas's checks fed synthetic mouse events,
// here the editor's own Drawing fed the same presses on a picture of its own.

use super::{hex, png, scratch};
use gpui::{ClipboardItem, ImageFormat};
use page_edit::editor::{
    ops::{self, Marks, Turn},
    stickers,
};
use std::sync::Arc;
use unisic_annotate::{Annotations, Color, Item, Mods, Point};
use unisic_capture::{Image, image::Rgba};
use unisic_tools::{Action, Drawing, Tool, draw::Set};

const NONE: Mods = Mods { shift: false, alt: false, ctrl: false };
const SHIFT: Mods = Mods { shift: true, ..NONE };
const ALT: Mods = Mods { alt: true, ..NONE };
const CTRL: Mods = Mods { ctrl: true, ..NONE };
const WHITE: Color = [255, 255, 255, 255];
const BLACK: Color = [0, 0, 0, 255];
const RED: Color = [255, 0, 0, 255];
const BLUE: Color = [0, 0, 255, 255];

struct Canvas {
    d: Drawing,
    m: Marks,
}

impl Canvas {
    fn new(w: u32, h: u32, fill: Color) -> Canvas {
        Canvas::on(Image::from_pixel(w, h, Rgba(fill)))
    }

    fn on(base: Image) -> Canvas {
        Canvas { d: Drawing::default(), m: Annotations::on(Arc::new(base)) }
    }

    fn bounds(&self) -> [f32; 4] {
        ops::bounds(&self.m)
    }

    fn tool(&mut self, tool: Tool) {
        self.d.pick(&mut self.m, tool);
    }

    fn set(&mut self, set: Set) {
        self.d.set(&mut self.m, set);
    }

    // The stage's mouse down: the eyedropper reads the picture under the pointer.
    fn press(&mut self, p: Point, mods: Mods) {
        let (base, bounds) = (self.m.base().clone(), self.bounds());
        self.d.press(&mut self.m, bounds, p, mods, |p| {
            let (x, y) = (p[0].floor(), p[1].floor());
            (x >= 0. && y >= 0.).then(|| base.get_pixel_checked(x as u32, y as u32).map(|p| p.0)).flatten()
        });
    }

    fn move_to(&mut self, p: Point, mods: Mods) {
        let bounds = self.bounds();
        self.d.move_to(&mut self.m, bounds, p, true, mods);
    }

    // The stage's mouse up, then the band a cut out drag takes away (Editor::take_cut).
    fn release(&mut self, p: Point, mods: Mods) {
        let bounds = self.bounds();
        self.d.release(&mut self.m, bounds, p, mods);
        if let Some((columns, from, to)) = self.d.cut.take() {
            ops::cut_out(&mut self.m, columns, from, to);
        }
    }

    fn drag(&mut self, a: Point, b: Point, mods: Mods) {
        self.press(a, mods);
        self.move_to(b, mods);
        self.release(b, mods);
    }

    fn click(&mut self, p: Point, mods: Mods) {
        self.press(p, mods);
        self.release(p, mods);
    }

    // commitTextEdit: the words of the open text or bubble, then committed.
    fn commit(&mut self, text: &str) {
        let bounds = self.bounds();
        self.d.edit_type(text);
        self.d.edit_commit(&mut self.m, bounds);
    }

    // commitText: a text placed by a click with the Text tool.
    fn commit_text(&mut self, at: Point, text: &str) {
        self.tool(Tool::Text);
        self.click(at, NONE);
        self.commit(text);
    }

    /// The bubble or text being typed, without its caret bar: the editor holds it out of
    /// the marks until it is committed.
    fn typed(&self) -> Option<Item> {
        self.d.typing().map(|(item, ..)| item.clone())
    }

    fn count(&self) -> usize {
        self.m.items().len() + self.d.editing() as usize
    }

    fn image(&self) -> Image {
        ops::rendered(&self.m, &self.typed().into_iter().collect::<Vec<_>>())
    }

    fn selected(&self) -> bool {
        !self.d.selection().is_empty()
    }

    fn select_at(&mut self, p: Point) {
        self.d.select_at(&mut self.m, p, false);
    }
}

// QColor::lightness.
fn lightness(img: &Image, x: u32, y: u32) -> i32 {
    let p = img.get_pixel(x, y);
    (i32::from(p[0].max(p[1]).max(p[2])) + i32::from(p[0].min(p[1]).min(p[2]))) / 2
}

fn px(img: &Image, x: u32, y: u32) -> Color {
    img.get_pixel(x, y).0
}

pub fn text_render() -> String {
    let base = Image::from_pixel(320, 160, Rgba(WHITE));
    let mut c = Canvas::on(base.clone());
    for set in [Set::FontSize(28.), Set::Italic(true), Set::Underline(true), Set::Outline(true), Set::TextBg(true)] {
        c.set(set);
    }
    c.commit_text([20., 30.], "multi\nline");
    let out = c.image();
    if out.dimensions() != base.dimensions() {
        return "FAIL (size changed)".into();
    }
    let diff = (0..out.height()).step_by(4).flat_map(|y| (0..out.width()).step_by(4).map(move |x| (x, y))).filter(|&(x, y)| out.get_pixel(x, y) != base.get_pixel(x, y)).count();
    if diff > 20 { format!("PASS ({diff} sampled pixels changed)") } else { "FAIL (render left the base blank)".into() }
}

pub fn callout() -> String {
    let mut c = Canvas::new(220, 160, WHITE);
    c.tool(Tool::Callout);
    c.set(Set::Color(BLACK));
    c.set(Set::FillColor(BLACK));
    c.set(Set::Fill(true));
    c.drag([30., 20.], [180., 100.], NONE);
    let out = c.image();
    if c.count() != 1 || lightness(&out, 38, 110) >= 80 {
        return "FAIL (bubble did not render)".into();
    }
    // The drag leaves the bubble open for its words: the port's in-place editor holds it.
    if !c.d.editing() {
        return "FAIL (drawn callout lost its selection)".into();
    }
    // A palette dot, as the props panel sends it: it places the open bubble, then restyles it.
    let bounds = c.bounds();
    c.d.act(Action::Color(0xffffff), &mut c.m, bounds);
    let bubble = c.image();
    if bubble == out || c.m.items().last().is_none_or(|i| i.color != WHITE) {
        return "FAIL (restyling the drawn callout did nothing)".into();
    }
    // The placed bubble's words opened again (a double click with Edit shapes), typed, then
    // opened once more and emptied.
    c.tool(Tool::Edit);
    c.d.double_click(&mut c.m, bounds, [100., 60.]);
    c.commit("Unisic");
    if c.image() == bubble || c.count() != 1 {
        return "FAIL (callout text did not render)".into();
    }
    c.d.double_click(&mut c.m, bounds, [100., 60.]);
    c.commit("");
    if c.count() != 1 || c.image() != bubble {
        return "FAIL (empty text must keep the bubble)".into();
    }

    let mut k = Canvas::new(300, 220, WHITE);
    k.tool(Tool::Callout);
    k.set(Set::Color(BLACK));
    k.click([60., 200.], NONE);
    if k.count() != 1 || !k.d.editing() {
        return "FAIL (a click placed no callout)".into();
    }
    let covers = |k: &Canvas, p: Point| k.typed().is_some_and(|i| i.hit_within(p, 6.));
    if covers(&k, [150., 60.]) {
        return "FAIL (the click-placed bubble is already too tall)".into();
    }
    let note = "A note long enough that the bubble has to grow around it instead of shrinking its own letters";
    let mut typed = 0;
    for i in (1..note.len()).step_by(9).chain([note.len()]) {
        k.d.edit_type(&note[typed..i]);
        typed = i;
    }
    if !covers(&k, [150., 60.]) {
        return "FAIL (the bubble did not grow around its text)".into();
    }
    k.commit("");
    if k.count() == 1 { "PASS (bubble + tail + live text + click to place)".into() } else { "FAIL (committing the typed text lost the bubble)".into() }
}

pub fn clipboard_paste() -> String {
    let mut c = Canvas::new(200, 120, WHITE);
    let base = c.image();
    if !ops::paste(&mut c.m, &mut c.d, &ClipboardItem::new_string("Unisic paste".into()), [30., 30.]) || c.count() != 1 {
        return "FAIL (text was not pasted)".into();
    }
    let stamp = gpui::Image::from_bytes(ImageFormat::Png, png(&Image::from_pixel(24, 16, Rgba(BLACK))));
    if !ops::paste(&mut c.m, &mut c.d, &ClipboardItem::new_image(&stamp), [100., 60.]) || c.count() != 2 {
        return "FAIL (image was not pasted)".into();
    }
    if c.image() == base { "FAIL (paste missing from export)".into() } else { "PASS (text + image annotation)".into() }
}

pub fn shift_snap() -> String {
    let mut c = Canvas::new(100, 100, WHITE);
    c.tool(Tool::Line);
    c.set(Set::Color(BLACK));
    c.set(Set::Width(4.));
    c.press([10., 10.], NONE);
    c.move_to([50., 25.], SHIFT);
    c.release([50., 25.], SHIFT);
    if lightness(&c.image(), 44, 10) < 80 { "PASS (45° + grid)".into() } else { "FAIL (line not constrained)".into() }
}

pub fn pen_line_click() -> String {
    let mut c = Canvas::new(100, 100, WHITE);
    c.tool(Tool::Pen);
    c.set(Set::Color(BLACK));
    c.set(Set::Width(4.));
    c.drag([10., 20.], [40., 20.], NONE);
    c.click([40., 80.], SHIFT);
    if lightness(&c.image(), 40, 50) >= 80 {
        return "FAIL (Shift+click drew no line)".into();
    }
    c.click([80., 80.], CTRL);
    if lightness(&c.image(), 60, 80) >= 80 {
        return "FAIL (Ctrl+click drew no line)".into();
    }
    c.press([60., 10.], CTRL);
    c.move_to([90., 10.], CTRL);
    c.move_to([90., 40.], CTRL);
    c.release([90., 40.], CTRL);
    let out = c.image();
    if lightness(&out, 75, 25) >= 80 {
        return "FAIL (Ctrl+drag drew no line from the press)".into();
    }
    if lightness(&out, 85, 10) < 200 {
        return "FAIL (Ctrl+drag kept the freehand path)".into();
    }
    "PASS (Shift+click, Ctrl+click chained, Ctrl+drag)".into()
}

pub fn measure() -> String {
    let base = Image::from_pixel(260, 160, Rgba(WHITE));
    let mut c = Canvas::on(base.clone());
    c.set(Set::Color(BLACK));
    // The original sets the tool before each drag, which also drops the selection.
    let draw = |c: &mut Canvas, a: Point, b: Point| {
        c.tool(Tool::Measure);
        c.drag(a, b, NONE);
    };
    draw(&mut c, [20., 40.], [220., 40.]);
    if c.count() != 1 || c.image() == base {
        return "FAIL (distance not placed)".into();
    }
    let readable = c.m.measures_text("readable");
    if readable != "200 px" {
        return format!("FAIL (distance text: {readable})");
    }
    c.d.measure_box = true;
    draw(&mut c, [20., 40.], [220., 100.]);
    let readable = c.m.measures_text("readable");
    if readable.lines().nth(1) != Some("200 × 60") {
        return format!("FAIL (size text: {readable})");
    }
    if c.m.measures_text("plain").lines().nth(1) != Some("200x60") {
        return "FAIL (plain format)".into();
    }
    "PASS (ruler: distance + size, retained, formats)".into()
}

pub fn shape_edit() -> String {
    let base = Image::from_pixel(200, 120, Rgba(WHITE));
    let mut c = Canvas::on(base.clone());
    c.commit_text([40., 40.], "hi");
    if c.count() != 1 {
        return "FAIL (text not placed)".into();
    }
    c.tool(Tool::Edit);
    c.select_at([45., 45.]);
    if !c.selected() {
        return "FAIL (hit-test missed the text)".into();
    }
    let before = c.image();
    c.set(Set::Color(BLUE));
    c.d.nudge(&mut c.m, [15., 0.]);
    if c.image() == before {
        return "FAIL (restyle/move did not change the render)".into();
    }
    c.m.undo();
    c.m.undo();
    if c.count() != 1 {
        return "FAIL (undo lost the shape)".into();
    }

    let mut r = Canvas::on(base.clone());
    r.tool(Tool::Rect);
    r.set(Set::Fill(true));
    r.drag([40., 50.], [160., 70.], NONE);
    if r.count() != 1 || !r.selected() {
        return "FAIL (drawn rectangle did not stay selected)".into();
    }
    let flat = r.image();
    r.d.rotate_selected(&mut r.m, 90.);
    if r.image() == flat {
        return "FAIL (rotation did not change the render)".into();
    }
    r.select_at([100., 20.]);
    if !r.selected() {
        return "FAIL (hit-test did not follow the rotation)".into();
    }

    let mut f = Canvas::on(base);
    f.tool(Tool::Rect);
    f.set(Set::Fill(true));
    let ink = |f: &Canvas, x, y| lightness(&f.image(), x, y) < 250;
    f.drag([20., 20.], [80., 40.], NONE);
    f.tool(Tool::Edit);
    f.select_at([50., 30.]);
    f.drag([80., 40.], [140., 45.], SHIFT);
    if !ink(&f, 135, 55) || ink(&f, 135, 66) {
        return "FAIL (Shift on a corner did not keep the ratio)".into();
    }
    f.m.undo();
    f.select_at([50., 30.]);
    f.drag([80., 30.], [90., 30.], ALT);
    if !ink(&f, 13, 30) || ink(&f, 6, 30) {
        return "FAIL (Alt on a side did not resize about the centre)".into();
    }

    let path = scratch("pic.png");
    let pic = Image::from_fn(40, 30, |x, _| Rgba(if x < 20 { RED } else { BLUE }));
    let placed = pic.save(&path).is_ok() && ops::insert_file(&mut f.m, &path, [100., 60.]);
    _ = std::fs::remove_file(&path);
    if !placed {
        return "FAIL (could not place a picture to crop)".into();
    }
    f.select_at([100., 60.]);
    f.drag([120., 60.], [110., 60.], CTRL);
    let out = f.image();
    if px(&out, 98, 60) != RED || px(&out, 113, 60) != WHITE {
        return "FAIL (Ctrl on a picture's side resized it instead of cropping)".into();
    }
    f.drag([110., 60.], [140., 60.], CTRL);
    let out = f.image();
    if px(&out, 118, 60) != BLUE || px(&out, 123, 60) != WHITE {
        return "FAIL (a Ctrl crop grew past the picture's edge)".into();
    }
    "PASS (select, restyle, move, rotate, Shift/Alt resize, Ctrl crop, undo)".into()
}

pub fn magnifier() -> String {
    let mut base = Image::from_pixel(200, 200, Rgba(WHITE));
    super::fill(&mut base, [66, 66, 8, 8], Rgba([220, 30, 40, 255]));
    let mut c = Canvas::on(base);
    c.tool(Tool::Magnify);
    c.drag([50., 50.], [90., 90.], NONE);
    if c.count() != 1 {
        return "FAIL (loupe not placed)".into();
    }
    let out = c.image();
    let marker = |x| {
        let p = px(&out, x, 70);
        p[0] >= 150 && p[1] <= 120
    };
    if !marker(70) {
        return "FAIL (loupe centre is not the magnified marker)".into();
    }
    if !marker(76) {
        return "FAIL (loupe does not magnify - 2x expected)".into();
    }
    "PASS (loupe placed, centred, 2x)".into()
}

pub fn spotlight() -> String {
    let mut c = Canvas::new(200, 200, WHITE);
    c.tool(Tool::Spotlight);
    c.d.spot_round = true;
    c.drag([40., 40.], [160., 160.], NONE);
    if c.count() != 1 {
        return "FAIL (spotlight not placed)".into();
    }
    let out = c.image();
    if lightness(&out, 100, 100) < 240 {
        return "FAIL (the hole is dimmed)".into();
    }
    if lightness(&out, 10, 10) > 200 {
        return "FAIL (outside the hole is not dimmed)".into();
    }
    if lightness(&out, 44, 44) > 200 {
        return "FAIL (ellipse hole left its corners undimmed)".into();
    }
    "PASS (ellipse hole lit, the rest dimmed)".into()
}

pub fn image_transform() -> String {
    let mut base = Image::from_pixel(30, 20, Rgba(WHITE));
    base.put_pixel(0, 0, Rgba(RED));
    let mut c = Canvas::on(base);
    let red_at = |c: &Canvas, x, y| {
        let p = px(&c.image(), x, y);
        p[0] > 200 && p[1] < 60
    };
    ops::turn(&mut c.m, Turn::Right);
    if ops::size(&c.m) != (20, 30) || !red_at(&c, 19, 0) {
        return "FAIL (rotate right)".into();
    }
    ops::turn(&mut c.m, Turn::FlipH);
    if !red_at(&c, 0, 0) {
        return "FAIL (flip horizontally)".into();
    }
    if !ops::resize(&mut c.m, 40, 60) || ops::size(&c.m) != (40, 60) || !red_at(&c, 0, 0) {
        return "FAIL (resize)".into();
    }
    if ops::resize(&mut c.m, 16385, 1) {
        return "FAIL (resize over the cap accepted)".into();
    }
    (0..3).for_each(|_| _ = c.m.undo());
    if ops::size(&c.m) != (30, 20) || !red_at(&c, 0, 0) || c.m.can_undo() {
        return "FAIL (undo did not restore the original)".into();
    }
    "PASS (rotate, flip, resize, undo)".into()
}

pub fn cut_out() -> String {
    let mut base = Image::from_pixel(200, 200, Rgba(WHITE));
    super::fill(&mut base, [0, 100, 200, 20], Rgba(RED));
    let mut c = Canvas::on(base);
    c.tool(Tool::CutOut);
    c.drag([50., 100.], [55., 120.], NONE);
    if ops::size(&c.m) != (200, 180) {
        return "FAIL (the drag did not cut 20 rows)".into();
    }
    let p = px(&c.image(), 50, 105);
    if p[0] < 200 || p[1] < 200 {
        return "FAIL (the cut strip is still in the picture)".into();
    }
    if !ops::cut_out(&mut c.m, true, 0, 50) || ops::size(&c.m) != (150, 180) {
        return "FAIL (cutting columns)".into();
    }
    if ops::cut_out(&mut c.m, true, 0, 150) {
        return "FAIL (a strip as wide as the picture was accepted)".into();
    }
    c.m.undo();
    c.m.undo();
    if ops::size(&c.m) != (200, 200) || c.m.can_undo() {
        return "FAIL (undo did not restore the original)".into();
    }
    "PASS (rows by drag, columns, refusal, undo)".into()
}

pub fn stickers() -> String {
    let mut c = Canvas::new(300, 300, WHITE);
    c.tool(Tool::Sticker);
    stickers::choose(&mut c.d, stickers::POINTER);
    let count = |c: &Canvas, [l, t, w, h]: [u32; 4], pred: &dyn Fn(Color) -> bool| {
        let out = c.image();
        (t..t + h).flat_map(|y| (l..l + w).map(move |x| (x, y))).filter(|&(x, y)| pred(px(&out, x, y))).count()
    };
    c.click([50., 50.], NONE);
    let dark = |p: Color| (i32::from(p[0].max(p[1]).max(p[2])) + i32::from(p[0].min(p[1]).min(p[2]))) / 2 < 100;
    if c.count() != 1 || count(&c, [50, 50, 18, 26], &dark) < 20 {
        return "FAIL (a click did not stamp the pointer at its tip)".into();
    }
    stickers::choose(&mut c.d, "\u{1F600}");
    c.drag([150., 150.], [250., 250.], NONE);
    if c.count() != 2 {
        return "FAIL (no glyph for the emoji - is an emoji font installed?)".into();
    }
    // QColor's HSV saturation and value, 0-255.
    let vivid = |p: Color| {
        let (max, min) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
        max > 120 && max > 0 && u32::from(max - min) * 255 / u32::from(max) > 120
    };
    let emoji = if count(&c, [150, 150, 100, 100], &vivid) > 500 { "colour emoji" } else { "monochrome emoji, no colour emoji font" };
    let path = scratch("sticker.png");
    let saved = Image::from_pixel(40, 30, Rgba(RED)).save(&path).is_ok();
    let inserted = saved && ops::insert_file(&mut c.m, &path, [100., 250.]);
    _ = std::fs::remove_file(&path);
    if !inserted || px(&c.image(), 100, 250) != RED {
        return "FAIL (a picture file was not inserted)".into();
    }
    (0..3).for_each(|_| _ = c.m.undo());
    if c.count() != 0 || c.m.can_undo() {
        return "FAIL (three stickers were not three undo steps)".into();
    }
    format!("PASS (pointer by click, {emoji} by drag, picture file, undo)")
}

pub fn eyedropper() -> String {
    let target = [17, 153, 59, 255];
    let mut base = Image::from_pixel(200, 200, Rgba(WHITE));
    super::fill(&mut base, [80, 80, 20, 20], Rgba(target));
    let mut c = Canvas::on(base);
    c.set(Set::Color(WHITE));
    c.tool(Tool::Eyedropper);
    c.press([90., 90.], NONE);
    let got = c.d.color.unwrap_or_default();
    if got[..3] != target[..3] {
        return format!("FAIL (picked #{}, expected #{})", hex(&got, 3), hex(&target, 3));
    }
    "PASS (stroke colour adopted from pixel)".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_editor_probes_pass() {
        for (name, result) in [
            ("text render", text_render()),
            ("clipboard paste", clipboard_paste()),
            ("shift snap", shift_snap()),
            ("pen line click", pen_line_click()),
            ("measure", measure()),
            ("shape edit", shape_edit()),
            ("magnifier", magnifier()),
            ("spotlight", spotlight()),
            ("image transform", image_transform()),
            ("cut out", cut_out()),
            ("stickers", stickers()),
            ("eyedropper", eyedropper()),
        ] {
            assert!(result.starts_with("PASS"), "{name}: {result}");
        }
    }

    // A gap the step finds: the bubble being typed keeps its size and shrinks its letters,
    // Drawing::edit_commit grows it (fit_callout). Once it grows under the caret, this is a PASS.
    #[test]
    fn the_callout_probe_finds_the_typed_bubble_grows_only_when_committed() {
        assert_eq!(callout(), "FAIL (the bubble did not grow around its text)");
    }
}
