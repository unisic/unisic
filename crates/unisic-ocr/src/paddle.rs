//! PP-OCRv6 text detection and recognition (PaddleOCR, Apache-2.0, the ONNX export RapidOCR 3.10
//! ships) on ONNX Runtime. Port of src/ocr/PaddleOcr.cpp: RapidOCR's pipeline without OpenCV, with
//! the settings the original's screenshot benchmark ran. The angle classifier is left out because
//! a screenshot's text is upright.

use crate::OcrWord;
use ort::environment::Environment;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Tensor;
use std::path::Path;

// RapidOCR 3.10 defaults (config.yaml).
const MAX_SIDE: usize = 2000; // Global.max_side_len: larger pictures are scaled down first
const MIN_SIDE: usize = 30; // Global.min_side_len
const MIN_HEIGHT: usize = 30; // Global.min_height: shorter pictures get vertical padding
const WIDE_RATIO: f64 = 8.0; // Global.width_height_ratio: so do wider ones
// Det.limit_type max, limit_side_len 2048, not RapidOCR's stock min/736: the detector runs at the
// screenshot's own resolution. Stock upscales the short side to 736, which more than doubles the
// detector's time and memory for the same error rate and grows a narrow strip without bound.
const DET_MAX_SIDE: usize = 2048;
const THRESH: f32 = 0.3; // Det.thresh
const BOX_THRESH: f32 = 0.5; // Det.box_thresh
const MAX_CANDIDATES: usize = 1000; // Det.max_candidates
const UNCLIP: f64 = 1.6; // Det.unclip_ratio
const MIN_BOX: i32 = 3; // DBPostProcess.min_size
const REC_HEIGHT: usize = 48; // Rec.rec_img_shape [3, 48, 320]
const REC_WIDTH: usize = 320;
// A crop of extreme shape is squeezed to this: a batch of six stays under 60 MB of input.
const MAX_REC_WIDTH: usize = 16_384;
const REC_BATCH: usize = 6; // Rec.rec_batch_num
const TEXT_SCORE: f32 = 0.5; // Global.text_score

/// Left, top, width, height in image pixels.
pub type Rect = [i32; 4];

// Python's round() is half-to-even.
fn round32(v: f64) -> usize {
    ((v / 32.0).round_ties_even() as i64 * 32).max(32) as usize
}

/// RGB888, row after row.
#[derive(Clone)]
struct Rgb {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Rgb {
    fn row(&self, y: usize) -> &[u8] {
        &self.px[y * self.w * 3..(y + 1) * self.w * 3]
    }
}

// cv2.resize with INTER_LINEAR: half-pixel centres, edge pixels clamped, no area averaging when
// shrinking.
fn resize_linear(src: &Rgb, w: usize, h: usize) -> Rgb {
    if src.w == w && src.h == h {
        return src.clone();
    }
    let axis = |n: usize, sn: usize| -> Vec<(usize, f32)> {
        let scale = sn as f64 / n as f64;
        (0..n)
            .map(|i| {
                let f = (i as f64 + 0.5) * scale - 0.5;
                let mut s = f.floor() as i64;
                let mut a = (f - s as f64) as f32;
                if s < 0 {
                    (s, a) = (0, 0.0);
                }
                if s >= sn as i64 - 1 {
                    (s, a) = (sn as i64 - 1, 0.0);
                }
                (s as usize, a)
            })
            .collect()
    };
    let (xs, ys) = (axis(w, src.w), axis(h, src.h));
    let mut px = vec![0u8; w * h * 3];
    for (y, &(yi, b)) in ys.iter().enumerate() {
        let r0 = src.row(yi);
        let r1 = src.row((yi + 1).min(src.h - 1));
        for (x, &(xi, a)) in xs.iter().enumerate() {
            let (x0, x1) = (xi * 3, (xi + 1).min(src.w - 1) * 3);
            for c in 0..3 {
                let lerp = |r: &[u8]| r[x0 + c] as f32 + a * (r[x1 + c] as i32 - r[x0 + c] as i32) as f32;
                let (top, bot) = (lerp(r0), lerp(r1));
                px[(y * w + x) * 3 + c] = (top + b * (bot - top)).round() as u8;
            }
        }
    }
    Rgb { w, h, px }
}

// The models were trained on OpenCV's BGR order: (v / 255 - 0.5) / 0.5 per channel, planar.
// Writes `img` into columns [0, img.w) of a plane `stride` wide.
fn to_bgr_planes(img: &Rgb, out: &mut [f32], stride: usize) {
    let plane = stride * img.h;
    for y in 0..img.h {
        let line = img.row(y);
        for x in 0..img.w {
            for c in 0..3 {
                out[(2 - c) * plane + y * stride + x] = line[x * 3 + c] as f32 / 127.5 - 1.0;
            }
        }
    }
}

// np.rot90: a quarter turn counter-clockwise.
fn rotate_ccw(src: &Rgb) -> Rgb {
    let (w, h) = (src.h, src.w);
    let mut px = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let s = (x * src.w + (src.w - 1 - y)) * 3;
            px[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&src.px[s..s + 3]);
        }
    }
    Rgb { w, h, px }
}

fn crop(src: &Rgb, r: Rect) -> Rgb {
    let (x, y, w, h) = (r[0] as usize, r[1] as usize, r[2] as usize, r[3] as usize);
    let mut px = Vec::with_capacity(w * h * 3);
    for row in y..y + h {
        px.extend_from_slice(&src.row(row)[x * 3..(x + w) * 3]);
    }
    Rgb { w, h, px }
}

/// Both sessions, created for the run and dropped with it, so nothing stays in memory between runs.
struct Runner {
    det: Session,
    rec: Session,
}

impl Runner {
    /// The sessions and the recognizer's character list.
    fn load(env: &Environment, det: &Path, rec: &Path, threads: usize) -> Result<(Self, Vec<String>), String> {
        let create = |path: &Path| -> Result<Session, String> {
            // From memory: the runtime takes a wide path on Windows, bytes are the same everywhere.
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            // No arena: its blocks would stay with the process after the run.
            Session::builder(env)
                .map_err(|e| e.to_string())?
                .with_optimization_level(GraphOptimizationLevel::All)
                .map_err(|e| e.to_string())?
                .with_execution_providers([ort::ep::CPU::default().with_arena_allocator(false).build()])
                .map_err(|e| e.to_string())?
                .with_intra_threads(threads)
                .map_err(|e| e.to_string())?
                .commit_from_memory(&bytes)
                .map_err(|e| e.to_string())
        };
        let det = create(det)?;
        let rec = create(rec)?;
        // The recognizer carries its character list in the model's metadata.
        let dict: Vec<String> = rec
            .metadata()
            .map_err(|e| e.to_string())?
            .custom("character")
            .map(|s| s.split('\n').map(str::to_owned).collect())
            .unwrap_or_default();
        if dict.is_empty() {
            return Err("the recognition model has no character list".into());
        }
        Ok((Self { det, rec }, dict))
    }

    /// Runs one model and hands its only output, shape and data, to `read`.
    fn run<R>(
        &mut self,
        det: bool,
        input: Vec<f32>,
        shape: [i64; 4],
        read: impl FnOnce(&[i64], &[f32]) -> Result<R, String>,
    ) -> Result<R, String> {
        let tensor = Tensor::from_array((shape, input)).map_err(|e| e.to_string())?;
        // Both PP-OCRv6 exports (Paddle2ONNX) name their tensors this way.
        let session = if det { &mut self.det } else { &mut self.rec };
        let outputs = session.run(ort::inputs!["x" => tensor]).map_err(|e| e.to_string())?;
        let out = outputs.get("fetch_name_0").ok_or_else(|| unexpected(det))?;
        let (shape, data) = out.try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
        read(shape, data)
    }
}

fn unexpected(det: bool) -> String {
    if det { "unexpected detection output".into() } else { "unexpected recognition output".into() }
}

/// One text box from the DB detector, in the coordinates of the image the probability map was made
/// for: pixels [x0, x1) x [y0, y1). `pad` is how far the unclip grew it past the detected text
/// kernel, so a glyph box can hug the letters instead of the padded crop.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DetBox {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
    pub score: f32,
    pub pad: f32,
}

/// DB post-processing (RapidOCR DBPostProcess, thresh 0.3, box_thresh 0.5, unclip_ratio 1.6, 2x2
/// dilation, score_mode fast) on a `w` x `h` probability map, scaled to a `dest_w` x `dest_h` image.
// shortcut: axis-aligned boxes, not cv2.minAreaRect, so rotated text gets a loose crop; upgrade if
// tilted text (photos, rotated UI) must be read.
pub fn boxes_from_map(prob: &[f32], w: usize, h: usize, dest_w: usize, dest_h: usize) -> Vec<DetBox> {
    // Threshold, then the 2x2 dilation cv2.dilate applies with its anchor at (1, 1): a pixel is on
    // when it or its left, upper or upper-left neighbour is over the threshold.
    let hot = |x: usize, y: usize| prob[y * w + x] > THRESH;
    let mut on = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            on[y * w + x] =
                hot(x, y) || (x > 0 && hot(x - 1, y)) || (y > 0 && hot(x, y - 1)) || (x > 0 && y > 0 && hot(x - 1, y - 1));
        }
    }

    // Each 8-connected region becomes its axis-aligned bounding box where RapidOCR fits
    // cv2.minAreaRect to the region's contour. Screenshot text is horizontal, so the two agree.
    let mut out = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut candidates = 0;
    'scan: for sy in 0..h {
        for sx in 0..w {
            if candidates >= MAX_CANDIDATES {
                break 'scan;
            }
            if !on[sy * w + sx] {
                continue;
            }
            candidates += 1;
            let (mut x0, mut x1, mut y0, mut y1) = (sx, sx, sy, sy);
            on[sy * w + sx] = false;
            stack.clear();
            stack.push(sy * w + sx);
            while let Some(p) = stack.pop() {
                let (px, py) = (p % w, p / w);
                (x0, x1) = (x0.min(px), x1.max(px));
                (y0, y1) = (y0.min(py), y1.max(py));
                for ny in py.saturating_sub(1)..=(py + 1).min(h - 1) {
                    for nx in px.saturating_sub(1)..=(px + 1).min(w - 1) {
                        if on[ny * w + nx] {
                            on[ny * w + nx] = false;
                            stack.push(ny * w + nx);
                        }
                    }
                }
            }
            // minAreaRect measures between pixel centres.
            let (bw, bh) = ((x1 - x0) as i32, (y1 - y0) as i32);
            if bw.min(bh) < MIN_BOX {
                continue;
            }
            let mut sum = 0.0f64;
            for y in y0..=y1 {
                for x in x0..=x1 {
                    sum += prob[y * w + x] as f64;
                }
            }
            let score = (sum / ((bw + 1) as f64 * (bh + 1) as f64)) as f32;
            if score < BOX_THRESH {
                continue;
            }
            // Unclip: grow by area * ratio / perimeter (pyclipper, round joins, integer output),
            // whose bounding box is the new rectangle.
            let d = bw as f64 * bh as f64 * UNCLIP / (2.0 * (bw + bh) as f64);
            let clipper_round = |v: f64| (if v < 0.0 { v - 0.5 } else { v + 0.5 }) as i32;
            let (ux0, ux1) = (clipper_round(x0 as f64 - d), clipper_round(x1 as f64 + d));
            let (uy0, uy1) = (clipper_round(y0 as f64 - d), clipper_round(y1 as f64 + d));
            if (ux1 - ux0).min(uy1 - uy0) < MIN_BOX + 2 {
                continue;
            }
            // To the destination image (np.round, half to even), then filter_det_res: clipped
            // inside it, and at least 4 px each way.
            let scale = |v: i32, from: usize, to: usize, limit: usize| {
                let s = (v as f64 / from as f64 * to as f64).round_ties_even().clamp(0.0, to as f64);
                (s as i32).min(limit as i32)
            };
            let b = DetBox {
                x0: scale(ux0, w, dest_w, dest_w - 1),
                x1: scale(ux1, w, dest_w, dest_w), // exclusive end: may reach the edge
                y0: scale(uy0, h, dest_h, dest_h - 1),
                y1: scale(uy1, h, dest_h, dest_h),
                score,
                pad: (d * dest_h as f64 / h as f64) as f32,
            };
            if b.x1 - b.x0 <= 3 || b.y1 - b.y0 <= 3 {
                continue;
            }
            out.push(b);
        }
    }
    out
}

/// One decoded text line.
#[derive(Debug, Clone, Default)]
pub struct Line {
    /// One entry per kept timestep, " " for a space.
    pub chars: Vec<String>,
    /// The timestep each char was read at.
    pub cols: Vec<usize>,
    /// Mean probability of the kept timesteps.
    pub score: f32,
}

impl Line {
    pub fn text(&self) -> String {
        self.chars.concat()
    }
}

/// CTC greedy decode of one line: `probs` is `steps` x `classes` softmax output, class 0 the blank,
/// 1..=dict.len() the dictionary, the last class a space.
pub fn ctc_decode(probs: &[f32], steps: usize, classes: usize, dict: &[String]) -> Line {
    let mut l = Line::default();
    let mut sum = 0.0f64;
    let mut prev = usize::MAX;
    for t in 0..steps {
        let p = &probs[t * classes..(t + 1) * classes];
        // The first of equal maxima, as std::max_element picks.
        let best = (1..classes).fold(0, |best, i| if p[i] > p[best] { i } else { best });
        // Drop blanks and repeats of the previous timestep.
        if best != 0 && best != prev {
            l.chars.push(if best <= dict.len() { dict[best - 1].clone() } else { " ".into() });
            l.cols.push(t);
            sum += p[best] as f64;
        }
        prev = best;
    }
    l.score = if l.cols.is_empty() { 0.0 } else { (sum / l.cols.len() as f64) as f32 };
    l
}

/// Glyph boxes for a decoded line read from `rect` (image pixels), where `steps` timesteps span the
/// box's width. Each glyph reaches halfway to its neighbours' timesteps; a space only marks the
/// next glyph's `space_before`.
pub fn append_glyphs(out: &mut Vec<OcrWord>, line: &Line, rect: Rect, steps: f64, row: i32, space_before: bool) {
    let n = line.chars.len();
    let [left, top, width, height] = rect;
    if n == 0 || steps <= 0.0 || width <= 0 || height <= 0 {
        return;
    }
    let to_x = |step: f64| left + (step.clamp(0.0, steps) / steps * width as f64).round() as i32;
    // A char is read around its timestep's centre; its edges sit halfway to the next char's. Word
    // ends reach out by half the word's pitch.
    let mut space = space_before;
    let mut i = 0;
    while i < n {
        if line.chars[i] == " " {
            space = true;
            i += 1;
            continue;
        }
        let mut j = i;
        while j < n && line.chars[j] != " " {
            j += 1;
        }
        let col = |k: usize| line.cols[k] as f64;
        let pitch = if j - i > 1 { (col(j - 1) - col(i)) / (j - i - 1) as f64 } else { 2.0 };
        for k in i..j {
            let c = col(k) + 0.5;
            let l = if k == i { c - pitch / 2.0 } else { (col(k - 1) + 0.5 + c) / 2.0 };
            let r = if k == j - 1 { c + pitch / 2.0 } else { (c + col(k + 1) + 0.5) / 2.0 };
            // Clamped to the last pixel, so a box at the far edge stays inside.
            let x0 = to_x(l).min(left + width - 1);
            out.push(OcrWord {
                rect: [x0, top, (to_x(r) - x0).max(1), height],
                text: line.chars[k].clone(),
                line: row,
                confidence: 100.0 * line.score,
                space_before: space && k == i,
            });
        }
        space = false;
        i = j;
    }
}

/// Stretches the first glyph's box left to `x0` and the last one's right to `x1`, never inward.
fn reach_line_ends(glyphs: &mut [OcrWord], x0: i32, x1: i32) {
    if let Some(g) = glyphs.first_mut().filter(|g| g.rect[0] > x0) {
        (g.rect[0], g.rect[2]) = (x0, g.rect[2] + g.rect[0] - x0);
    }
    if let Some(g) = glyphs.last_mut().filter(|g| g.rect[0] + g.rect[2] < x1) {
        g.rect[2] = x1 - g.rect[0];
    }
}

/// Visual rows of line boxes, top to bottom, each left to right: a box joins the last row when its
/// vertical centre is within half the taller height of that row's first box.
pub fn group_rows(boxes: &[Rect]) -> Vec<Vec<usize>> {
    let yc = |i: usize| boxes[i][1] as f64 + boxes[i][3] as f64 / 2.0;
    // By centre, height, left. The sort is stable, like the original's.
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&a, &b| yc(a).total_cmp(&yc(b)).then(boxes[a][3].cmp(&boxes[b][3])).then(boxes[a][0].cmp(&boxes[b][0])));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut head = 0;
    for i in order {
        if let Some(last) = rows.last_mut()
            && (yc(i) - yc(head)).abs() < 0.5 * boxes[i][3].max(boxes[head][3]) as f64
        {
            last.push(i);
            continue;
        }
        rows.push(vec![i]);
        head = i;
    }
    for r in &mut rows {
        r.sort_by_key(|&i| boxes[i][0]);
    }
    rows
}

/// The part of a crop the letters fill. The unclip grew it past them by about half its margin `pad`
/// (DB shrinks text by 0.84 * area / perimeter when it trains and the unclip grows by 1.6). Rows
/// and glyph boxes use this part: with the margin, a small line set tight under a big one (a hash
/// under a link) shared its row and the two read interleaved.
fn inner(rect: Rect, pad: f32) -> Rect {
    let [left, top, width, height] = rect;
    let inset = ((pad / 2.0) as i32).min((height - 1) / 2);
    [left, top + inset, width, height - 2 * inset]
}

/// Cuts each row where its boxes stand further apart than a line is tall: two file names side by
/// side, or columns, are texts of their own, not one line with a wide space.
fn split_rows(rows: Vec<Vec<usize>>, rects: &[Rect]) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    for row in rows {
        let mut prev: Option<Rect> = None;
        for i in row {
            let r = rects[i];
            match (prev, out.last_mut()) {
                (Some(p), Some(run)) if r[0] - (p[0] + p[2]) <= p[3].max(r[3]) => run.push(i),
                _ => out.push(vec![i]),
            }
            prev = Some(r);
        }
    }
    out
}

/// The size of a picture whose short side is under `MIN_SIDE`, scaled up. The long side stops at
/// `MAX_SIDE`: a picture one pixel high would otherwise grow to gigabytes with its padding.
fn upscale_size(w: usize, h: usize) -> (usize, usize) {
    let r = (MIN_SIDE as f64 / w.min(h) as f64).min(MAX_SIDE as f64 / w.max(h) as f64);
    (round32((w as f64 * r).trunc()), round32((h as f64 * r).trunc()))
}

/// The black rows added above and below a picture that is short or very wide.
fn pad_rows(w: usize, h: usize) -> usize {
    if h > MIN_HEIGHT && w as f64 / h as f64 <= WIDE_RATIO {
        return 0;
    }
    (((w as f64 / WIDE_RATIO) as usize).max(MIN_HEIGHT) * 2).abs_diff(h) / 2
}

/// Width over height of a crop as recognition sees it.
fn rec_ratio(w: usize, h: usize) -> f64 {
    (w as f64 / h as f64).min(MAX_REC_WIDTH as f64 / REC_HEIGHT as f64)
}

struct Read {
    rect: Rect,    // the crop, image pixels
    pad: f32,      // unclip margin in image pixels
    rotated: bool, // read as vertical text
    line: Line,
    steps: f64,
}

/// Recognizes on the calling thread. Returns the text (rows joined with newlines) and the glyphs
/// in reading order, or why the model could not run.
pub(crate) fn recognize(
    env: &Environment,
    det: &Path,
    rec: &Path,
    img: &image::RgbaImage,
    threads: usize,
) -> Result<(String, Vec<OcrWord>), String> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w < 1 || h < 1 {
        return Err("empty image".into());
    }
    // Alpha is dropped, as a screenshot has none.
    let src = Rgb { w, h, px: img.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect() };

    // Global pre-processing: long side down to 2000, short side up to 30 (as far as that
    // limit on the long one allows), both rounded to multiples of 32; then black bands above and below a picture that is short or wider than 8:1.
    let mut pre = src.clone();
    if w.max(h) > MAX_SIDE {
        let r = MAX_SIDE as f64 / w.max(h) as f64;
        pre = resize_linear(&pre, round32((w as f64 * r).trunc()), round32((h as f64 * r).trunc()));
    }
    if pre.w.min(pre.h) < MIN_SIDE {
        let (nw, nh) = upscale_size(pre.w, pre.h);
        pre = resize_linear(&pre, nw, nh);
    }
    let (rw, rh) = (w as f64 / pre.w as f64, h as f64 / pre.h as f64);
    let pad_top = pad_rows(pre.w, pre.h);
    if pad_top > 0 {
        let mut px = vec![0u8; pre.w * (pre.h + 2 * pad_top) * 3];
        px[pad_top * pre.w * 3..(pad_top + pre.h) * pre.w * 3].copy_from_slice(&pre.px);
        pre = Rgb { w: pre.w, h: pre.h + 2 * pad_top, px };
    }

    // Detection input: at the picture's own size (long side at most 2048, which the 2000 px cap
    // above already ensures), multiples of 32.
    let long = pre.w.max(pre.h);
    let dr = if long > DET_MAX_SIDE { DET_MAX_SIDE as f64 / long as f64 } else { 1.0 };
    let (dw, dh) = (round32((pre.w as f64 * dr).trunc()), round32((pre.h as f64 * dr).trunc()));

    let (mut runner, dict) = Runner::load(env, det, rec, threads)?;

    let boxes = {
        let det = resize_linear(&pre, dw, dh);
        let mut input = vec![0f32; 3 * dw * dh];
        to_bgr_planes(&det, &mut input, dw);
        runner.run(true, input, [1, 3, dh as i64, dw as i64], |shape, map| {
            if shape.len() != 4 || shape[2] != dh as i64 || shape[3] != dw as i64 || map.len() < dw * dh {
                return Err(unexpected(true));
            }
            Ok(boxes_from_map(map, dw, dh, pre.w, pre.h))
        })?
    };

    // Back to the original picture, where the crops come from at full resolution (RapidOCR crops
    // the scaled copy and scales the crops back).
    let mut reads: Vec<Read> = Vec::new();
    for b in &boxes {
        let mx = |x: i32| ((x as f64 * rw).round() as i32).clamp(0, w as i32);
        let my = |y: i32| (((y - pad_top as i32) as f64 * rh).round() as i32).clamp(0, h as i32);
        let rect = [mx(b.x0), my(b.y0), mx(b.x1) - mx(b.x0), my(b.y1) - my(b.y0)];
        if rect[2] < 1 || rect[3] < 1 {
            continue;
        }
        reads.push(Read { rect, pad: (b.pad as f64 * rh) as f32, rotated: false, line: Line::default(), steps: 0.0 });
    }

    // Recognition: crops sorted by aspect ratio, six at a time, each scaled to 48 px high and
    // padded (with zeros, i.e. mid-grey) to the widest of its batch.
    let mut crops: Vec<Rgb> = Vec::with_capacity(reads.len());
    for r in &mut reads {
        let mut c = crop(&src, r.rect);
        // get_rotate_crop_image: a crop 1.5 times taller than wide is read as vertical text.
        if c.h as f64 >= 1.5 * c.w as f64 {
            c = rotate_ccw(&c);
            r.rotated = true;
        }
        crops.push(c);
    }
    let ratio: Vec<f64> = crops.iter().map(|c| rec_ratio(c.w, c.h)).collect();
    let mut order: Vec<usize> = (0..reads.len()).collect();
    order.sort_by(|&a, &b| ratio[a].total_cmp(&ratio[b]));
    for batch in order.chunks(REC_BATCH) {
        let max_ratio = batch.iter().fold(REC_WIDTH as f64 / REC_HEIGHT as f64, |m, &i| m.max(ratio[i]));
        let iw = (REC_HEIGHT as f64 * max_ratio) as usize;
        let n = batch.len();
        let one = 3 * REC_HEIGHT * iw;
        let mut input = vec![0f32; n * one];
        for (k, &i) in batch.iter().enumerate() {
            let rwid = iw.min((REC_HEIGHT as f64 * ratio[i]).ceil() as usize);
            let line = resize_linear(&crops[i], rwid, REC_HEIGHT);
            to_bgr_planes(&line, &mut input[k * one..(k + 1) * one], iw);
        }
        let (t, lines) = runner.run(false, input, [n as i64, 3, REC_HEIGHT as i64, iw as i64], |shape, out| {
            if shape.len() != 3 || shape[0] != n as i64 || shape[2] != dict.len() as i64 + 2 {
                return Err(unexpected(false));
            }
            let (t, c) = (shape[1] as usize, shape[2] as usize);
            if out.len() < n * t * c {
                return Err(unexpected(false));
            }
            Ok((t, (0..n).map(|k| ctc_decode(&out[k * t * c..(k + 1) * t * c], t, c, &dict)).collect::<Vec<_>>()))
        })?;
        for (&i, line) in batch.iter().zip(lines) {
            reads[i].line = line;
            reads[i].steps = t as f64 * ratio[i] / max_ratio;
        }
    }

    // Lines read with too little confidence, or nothing at all, are dropped.
    let kept: Vec<Read> = reads.into_iter().filter(|r| r.line.score >= TEXT_SCORE && !r.line.text().trim().is_empty()).collect();
    let rects: Vec<Rect> = kept.iter().map(|r| inner(r.rect, r.pad)).collect();
    let rows = split_rows(group_rows(&rects), &rects);

    let text = rows
        .iter()
        .map(|row| row.iter().map(|&i| kept[i].line.text()).collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned();

    let mut glyphs = Vec::new();
    for (ri, row) in rows.iter().enumerate() {
        for (k, &i) in row.iter().enumerate() {
            let r = &kept[i];
            let [left, top, width, height] = r.rect;
            if r.rotated {
                // rotate_ccw puts source row y in rotated column y, so the glyphs read top to
                // bottom: one box per glyph.
                let mut flat = Vec::new();
                append_glyphs(&mut flat, &r.line, [0, 0, height, width], r.steps, ri as i32, k > 0);
                for mut g in flat {
                    g.rect = [left, top + g.rect[0], width, g.rect[2]];
                    glyphs.push(g);
                }
            } else {
                let first = glyphs.len();
                append_glyphs(&mut glyphs, &r.line, rects[i], r.steps, ri as i32, k > 0);
                // A timestep marks a letter's middle, not its ink: a wide letter at the line's ends
                // (an italic V) reaches past half the pitch. The detected box holds all the ink.
                let inset = rects[i][1] - top;
                reach_line_ends(&mut glyphs[first..], left + inset, left + width - inset);
            }
        }
    }
    Ok((text, glyphs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_very_thin_picture_stays_small() {
        for (w, h) in [(2000, 1), (1500, 1), (1, 2000)] {
            let (w, h) = upscale_size(w, h);
            assert!(w * (h + 2 * pad_rows(w, h)) * 3 <= 8 << 20, "{w}x{h}");
        }
        // Ordinary small pictures are scaled as before.
        assert_eq!(upscale_size(200, 20), (288, 32));
        assert_eq!(upscale_size(20, 200), (32, 288));
        assert_eq!(pad_rows(800, 600), 0);
        assert_eq!(pad_rows(288, 32), 20);
        assert_eq!(rec_ratio(3840, 20), 192.0);
        assert!(48.0 * rec_ratio(100_000, 1) <= MAX_REC_WIDTH as f64);
    }

    #[test]
    fn round32_is_half_to_even_and_at_least_32() {
        assert_eq!(round32(0.0), 32);
        assert_eq!(round32(47.0), 32);
        assert_eq!(round32(48.0), 64); // 1.5 rounds to 2
        assert_eq!(round32(80.0), 64); // 2.5 rounds to 2
        assert_eq!(round32(112.0), 128); // 3.5 rounds to 4
        assert_eq!(round32(2000.0), 1984); // 62.5 rounds to 62
        assert_eq!(round32(1125.0), 1120);
    }

    fn grey(w: usize, h: usize, v: &[u8]) -> Rgb {
        Rgb { w, h, px: v.iter().flat_map(|&g| [g, g, g]).collect() }
    }

    #[test]
    fn resize_is_bilinear_with_half_pixel_centres() {
        // Twice as wide: centres land at -0.25, 0.25, 0.75, 1.25 and the ends clamp.
        let out = resize_linear(&grey(2, 1, &[0, 100]), 4, 1);
        assert_eq!(out.px.iter().step_by(3).copied().collect::<Vec<_>>(), [0, 25, 75, 100]);
        // Half as wide: no area averaging, each output sits between two inputs.
        let out = resize_linear(&grey(4, 1, &[0, 10, 20, 40]), 2, 1);
        assert_eq!(out.px.iter().step_by(3).copied().collect::<Vec<_>>(), [5, 30]);
        // Both axes, and the same size is the same picture.
        let out = resize_linear(&grey(2, 2, &[0, 100, 100, 200]), 1, 1);
        assert_eq!(out.px, [100, 100, 100]);
        let same = grey(2, 2, &[1, 2, 3, 4]);
        assert_eq!(resize_linear(&same, 2, 2).px, same.px);
        // Channels stay apart.
        let rgb = Rgb { w: 2, h: 1, px: vec![0, 50, 100, 100, 150, 200] };
        assert_eq!(resize_linear(&rgb, 1, 1).px, [50, 100, 150]);
    }

    #[test]
    fn planes_are_bgr_and_normalised() {
        let img = Rgb { w: 1, h: 1, px: vec![255, 0, 51] };
        let mut out = vec![9.0f32; 3 * 2];
        to_bgr_planes(&img, &mut out, 2);
        // Plane order B, G, R; the second column of each plane is left alone.
        assert_eq!(out, [51.0 / 127.5 - 1.0, 9.0, -1.0, 9.0, 1.0, 9.0]);
    }

    #[test]
    fn rotate_is_a_quarter_turn_counter_clockwise() {
        // 1 2 3      3 6
        // 4 5 6  ->  2 5
        //            1 4
        let out = rotate_ccw(&grey(3, 2, &[1, 2, 3, 4, 5, 6]));
        assert_eq!((out.w, out.h), (2, 3));
        assert_eq!(out.px.iter().step_by(3).copied().collect::<Vec<_>>(), [3, 6, 2, 5, 1, 4]);
    }

    // The original's PaddleOcrTest::detectorBoxes.
    #[test]
    fn detector_boxes() {
        let (w, h) = (100usize, 60usize);
        let mut map = vec![0f32; w * h];
        let fill = |map: &mut [f32], x0: usize, y0: usize, x1: usize, y1: usize, v: f32| {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    map[y * w + x] = v;
                }
            }
        };
        fill(&mut map, 10, 20, 49, 29, 0.9); // a text kernel
        fill(&mut map, 80, 5, 81, 6, 0.9); // a speck: too small
        fill(&mut map, 70, 40, 95, 55, 0.35); // over the threshold, under the box score

        // Same scale: the 2x2 dilation grows the kernel to 10..50 x 20..30, the unclip by
        // 40 * 10 * 1.6 / 100 = 6.4 px each way.
        let b = boxes_from_map(&map, w, h, w, h);
        assert_eq!(b.len(), 1);
        assert_eq!((b[0].x0, b[0].x1, b[0].y0, b[0].y1), (4, 56, 14, 36));
        assert!((b[0].score - 360.0 / 451.0).abs() < 1e-4);
        assert!((b[0].pad - 6.4).abs() < 1e-4);

        // Twice the size: coordinates and margin scale with it.
        let b = boxes_from_map(&map, w, h, 2 * w, 2 * h);
        assert_eq!(b.len(), 1);
        assert_eq!((b[0].x0, b[0].x1, b[0].y0, b[0].y1), (8, 112, 28, 72));
        assert!((b[0].pad - 12.8).abs() < 1e-4);

        // Clipped inside the destination at the edges.
        map.fill(0.0);
        fill(&mut map, 0, 0, 30, 9, 0.9);
        let b = boxes_from_map(&map, w, h, w, h);
        assert_eq!(b.len(), 1);
        assert_eq!((b[0].x0, b[0].y0), (0, 0));
    }

    #[test]
    fn detector_finds_each_region_in_scan_order() {
        let (w, h) = (40usize, 40usize);
        let mut map = vec![0f32; w * h];
        for x in 5..25 {
            for y in 5..13 {
                map[(y + 20) * w + x] = 0.9;
                map[y * w + x] = 0.9;
            }
        }
        let b = boxes_from_map(&map, w, h, w, h);
        assert_eq!(b.len(), 2);
        assert!(b[0].y1 <= b[1].y0, "{b:?}");
        assert!(boxes_from_map(&vec![0f32; w * h], w, h, w, h).is_empty());
    }

    // The original's PaddleOcrTest::ctcDecode.
    #[test]
    fn ctc() {
        // Classes: blank, "a", "b", space.
        let dict = ["a".to_owned(), "b".to_owned()];
        let seq = [1, 1, 0, 1, 3, 2];
        let mut probs = vec![0.05f32; 6 * 4];
        for (t, s) in seq.iter().enumerate() {
            probs[t * 4 + s] = 0.8;
        }
        let l = ctc_decode(&probs, 6, 4, &dict);
        assert_eq!(l.text(), "aa b");
        assert_eq!(l.cols, [0, 3, 4, 5]);
        assert!((l.score - 0.8).abs() < 1e-6);

        assert_eq!(ctc_decode(&[0.9, 0.05, 0.05, 0.0], 1, 4, &dict).score, 0.0);
    }

    #[test]
    fn a_line_s_end_glyphs_reach_its_box_and_no_further_in() {
        let l = Line { chars: ["a", "a", " ", "b"].map(str::to_owned).to_vec(), cols: vec![0, 3, 4, 5], score: 0.9 };
        let mut g = Vec::new();
        append_glyphs(&mut g, &l, [0, 0, 100, 10], 10.0, 0, false);
        reach_line_ends(&mut g, -6, 90);
        assert_eq!((g[0].rect, g[1].rect, g[2].rect), ([-6, 0, 26, 10], [20, 0, 30, 10], [45, 0, 45, 10]));
        // A box already past the edge keeps its size.
        reach_line_ends(&mut g, 4, 80);
        assert_eq!((g[0].rect, g[2].rect), ([-6, 0, 26, 10], [45, 0, 45, 10]));
    }

    // The original's PaddleOcrTest::glyphBoxes.
    #[test]
    fn glyph_boxes() {
        let l = Line { chars: ["a", "a", " ", "b"].map(str::to_owned).to_vec(), cols: vec![0, 3, 4, 5], score: 0.9 };
        let mut g = Vec::new();
        append_glyphs(&mut g, &l, [0, 0, 100, 10], 10.0, 2, false);
        assert_eq!(g.len(), 3);
        // "aa": pitch 3 steps; edges halfway between the timesteps' centres.
        assert_eq!(g[0].rect, [0, 0, 20, 10]);
        assert_eq!(g[1].rect, [20, 0, 30, 10]);
        // "b" alone: two steps wide around step 5.5.
        assert_eq!(g[2].rect, [45, 0, 20, 10]);
        assert_eq!(g[2].text, "b");
        assert!(!g[0].space_before && !g[1].space_before && g[2].space_before);
        assert_eq!(g[1].line, 2);
        assert!((g[0].confidence - 90.0).abs() < 1e-4);

        g.clear();
        append_glyphs(&mut g, &l, [0, 0, 100, 10], 10.0, 0, true);
        assert!(g[0].space_before);

        // Nothing to lay out.
        g.clear();
        append_glyphs(&mut g, &l, [0, 0, 0, 10], 10.0, 0, false);
        append_glyphs(&mut g, &l, [0, 0, 100, 10], 0.0, 0, false);
        assert!(g.is_empty());
    }

    // The original's PaddleOcrTest::rows.
    #[test]
    fn rows() {
        let r = group_rows(&[[60, 2, 40, 10], [0, 30, 50, 10], [0, 0, 50, 10]]);
        assert_eq!(r, [vec![2, 0], vec![1]]);
        assert!(group_rows(&[]).is_empty());
    }

    // Boxes the detector found for an 18 px link with an 11 px hash 10 px below it, at 1920 x
    // 1080, and for the link's last word: with the unclip's margin the hash joined the link's row.
    #[test]
    fn a_small_line_tight_under_a_big_one_is_its_own_row() {
        let crops = [([55, 220, 181, 27], 8.2), ([236, 226, 40, 18], 5.0), ([58, 237, 217, 17], 5.4)];
        assert_eq!(group_rows(&crops.map(|c| c.0)), [vec![0, 2, 1]]);
        assert_eq!(group_rows(&crops.map(|(r, pad)| inner(r, pad))), [vec![0, 1], vec![2]]);
    }

    // Two file names side by side in a file manager, 52 px apart at 16 px high, and two words of
    // one line the detector boxed apart.
    #[test]
    fn boxes_far_apart_in_a_row_are_lines_of_their_own() {
        let rects = [[749, 298, 123, 16], [924, 297, 140, 17], [55, 220, 181, 19], [236, 226, 40, 13]];
        assert_eq!(split_rows(vec![vec![0, 1], vec![2, 3]], &rects), [vec![0], vec![1], vec![2, 3]]);
    }
}
