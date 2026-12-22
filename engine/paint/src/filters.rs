//! CSS `filter` — the pixel pipeline that runs over a group's offscreen surface.
//!
//! **Why this exists at all.** `filter` is on **51.9% of page loads** (Blink use counters, surface
//! audit #32) and it is the one visual-effects property with no cascade-level fallback: an author
//! who asks for `blur(12px)` behind a nav bar and gets a sharp image has not lost polish, they have
//! lost the contrast their text depends on. Until tick 592 Stylo parsed and computed the property
//! correctly and *nothing ever read it* — which is also why `@supports (filter: blur(4px))` was
//! answering **yes** (fixed t591, honestly, to no).
//!
//! **The surface is premultiplied RGBA8**, which is what `tiny-skia` hands us and what these passes
//! must hand back. Blur is linear, so it runs directly on premultiplied samples (that is the whole
//! point of premultiplication — averaging straight-alpha colour bleeds the transparent pixels'
//! nominal colour into the edge). The colour filters are defined on *straight* colour, so those
//! round-trip through `demultiply()`/`premultiply()` per pixel.
//!
//! Every coefficient here is from Filter Effects 1 §. They are not tuned by eye, and they should
//! not be: `grayscale(1)` has one right answer and a browser that guesses it renders every
//! screenshot-diffing test a shade off forever.

use crate::Rect;
use manuk_css::{FilterOp, Rgba};
use tiny_skia::Pixmap;

/// Run the function list over `px`, **in order**. The order is the author's and it is load-bearing:
/// `grayscale(1) sepia(1)` is a sepia photo, `sepia(1) grayscale(1)` is a grey one.
pub(crate) fn apply_filters(px: &mut Pixmap, ops: &[FilterOp]) {
    for op in ops {
        let t = crate::prof::start();
        let stage = match *op {
            FilterOp::Blur(_) => "filter:blur",
            FilterOp::DropShadow { .. } => "filter:drop_shadow",
            FilterOp::Opacity(_) => "filter:opacity",
            _ => "filter:color_matrix",
        };
        match *op {
            FilterOp::Blur(sigma) => blur(px, sigma),
            FilterOp::DropShadow {
                dx,
                dy,
                blur: b,
                color,
            } => drop_shadow(px, dx, dy, b, color),
            FilterOp::Opacity(a) => scale_alpha(px, a),
            other => {
                if let Some(m) = color_matrix(other) {
                    apply_color_matrix(px, &m);
                }
            }
        }
        crate::prof::end(stage, t);
    }
}

/// The sRGB luminance coefficients the filter matrices are built from (Filter Effects 1 uses the
/// legacy 0.213/0.715/0.072 triple, **not** Rec.709's 0.2126/0.7152/0.0722 — a browser that
/// "corrects" this diverges from every other browser).
const LR: f32 = 0.213;
const LG: f32 = 0.715;
const LB: f32 = 0.072;

/// A 3×4 colour matrix: three rows of `[r, g, b, offset]`, applied to straight-alpha channels in
/// 0..1. Alpha is untouched by all of these (`opacity()` is handled separately because it is the
/// only one that is *not* a colour matrix in this sense).
type ColorMatrix = [[f32; 4]; 3];

/// The matrix for one colour filter, or `None` for the ops handled elsewhere.
fn color_matrix(op: FilterOp) -> Option<ColorMatrix> {
    Some(match op {
        // `brightness` scales, `contrast` scales about the 0.5 midpoint, `invert` reflects.
        FilterOp::Brightness(k) => [[k, 0.0, 0.0, 0.0], [0.0, k, 0.0, 0.0], [0.0, 0.0, k, 0.0]],
        FilterOp::Contrast(k) => {
            let o = 0.5 - 0.5 * k;
            [[k, 0.0, 0.0, o], [0.0, k, 0.0, o], [0.0, 0.0, k, o]]
        }
        FilterOp::Invert(a) => {
            let k = 1.0 - 2.0 * a;
            [[k, 0.0, 0.0, a], [0.0, k, 0.0, a], [0.0, 0.0, k, a]]
        }
        // `grayscale(a)` IS `saturate(1 - a)` — the spec defines it that way, so deriving it here
        // keeps the two from drifting apart.
        FilterOp::Grayscale(a) => return color_matrix(FilterOp::Saturate(1.0 - a)),
        FilterOp::Saturate(s) => [
            [LR + (1.0 - LR) * s, LG - LG * s, LB - LB * s, 0.0],
            [LR - LR * s, LG + (1.0 - LG) * s, LB - LB * s, 0.0],
            [LR - LR * s, LG - LG * s, LB + (1.0 - LB) * s, 0.0],
        ],
        FilterOp::Sepia(a) => {
            // Lerp identity → the spec's sepia matrix by `a`.
            const S: [[f32; 3]; 3] = [
                [0.393, 0.769, 0.189],
                [0.349, 0.686, 0.168],
                [0.272, 0.534, 0.131],
            ];
            let mut m: ColorMatrix = [[0.0; 4]; 3];
            for (i, row) in m.iter_mut().enumerate() {
                for (j, cell) in row.iter_mut().take(3).enumerate() {
                    let ident = if i == j { 1.0 } else { 0.0 };
                    *cell = ident * (1.0 - a) + S[i][j] * a;
                }
            }
            m
        }
        FilterOp::HueRotate(deg) => {
            let (s, c) = deg.to_radians().sin_cos();
            [
                [
                    LR + c * (1.0 - LR) - s * LR,
                    LG - c * LG - s * LG,
                    LB - c * LB + s * (1.0 - LB),
                    0.0,
                ],
                [
                    LR - c * LR + s * 0.143,
                    LG + c * (1.0 - LG) + s * 0.140,
                    LB - c * LB - s * 0.283,
                    0.0,
                ],
                [
                    LR - c * LR - s * (1.0 - LR),
                    LG - c * LG + s * LG,
                    LB + c * (1.0 - LB) + s * LB,
                    0.0,
                ],
            ]
        }
        _ => return None,
    })
}

/// Apply a colour matrix per pixel. Fully transparent pixels are skipped — their colour is
/// unobservable and demultiplying them is a divide by zero.
fn apply_color_matrix(px: &mut Pixmap, m: &ColorMatrix) {
    for p in px.pixels_mut() {
        if p.alpha() == 0 {
            continue;
        }
        let c = p.demultiply();
        let (r, g, b) = (
            c.red() as f32 / 255.0,
            c.green() as f32 / 255.0,
            c.blue() as f32 / 255.0,
        );
        let ch = |row: &[f32; 4]| {
            ((row[0] * r + row[1] * g + row[2] * b + row[3]).clamp(0.0, 1.0) * 255.0).round() as u8
        };
        // `premultiply()` re-establishes the invariant tiny-skia relies on (r,g,b <= a).
        *p =
            tiny_skia::ColorU8::from_rgba(ch(&m[0]), ch(&m[1]), ch(&m[2]), c.alpha()).premultiply();
    }
}

/// `opacity(k)` — scale alpha. On premultiplied data every channel scales together, which is both
/// correct and cheaper than a round-trip.
fn scale_alpha(px: &mut Pixmap, k: f32) {
    let k = k.clamp(0.0, 1.0);
    if k >= 1.0 {
        return;
    }
    for b in px.data_mut() {
        *b = ((*b as f32) * k).round() as u8;
    }
}

/// The box-blur radius that approximates a Gaussian of standard deviation `sigma`, per the SVG
/// filter spec's own three-box recipe (`d = floor(s * 3 * sqrt(2π) / 4 + 0.5)`).
fn box_radius(sigma: f32) -> usize {
    let d = (sigma * 3.0 * (2.0 * std::f32::consts::PI).sqrt() / 4.0 + 0.5).floor();
    // Cap it: `blur(9999px)` is a page that would otherwise stall the frame, and beyond a few
    // hundred px of standard deviation the result is a flat wash either way.
    ((d / 2.0).max(1.0) as usize).min(256)
}

/// `blur(sigma)` — three box blurs, which is the standard Gaussian approximation and the one the
/// SVG spec prescribes. Runs on premultiplied samples (blur is linear, so this is exact).
pub(crate) fn blur(px: &mut Pixmap, sigma: f32) {
    if !(sigma > 0.0) {
        return;
    }
    let (w, h) = (px.width() as usize, px.height() as usize);
    if w == 0 || h == 0 {
        return;
    }
    let r = box_radius(sigma);
    // W7.H7.a.a: blur only where ink can end up. Premultiplied transparent pixels are all-zero, and
    // three box passes of radius `r` spread ink at most 3r. The region is the ink bounding box grown
    // by 3r+1, clamped to the surface; a region edge that is not the surface edge sits on a pixel
    // that is zero in every pass, so edge-clamping there equals the zeros it replaces. Result is
    // byte-identical to blurring the whole surface.
    let data = px.data();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0usize, 0usize);
    for y in 0..h {
        let row = &data[y * w * 4..(y + 1) * w * 4];
        if let Some(first) = row.chunks_exact(4).position(|p| p != [0, 0, 0, 0]) {
            let last = row
                .chunks_exact(4)
                .rposition(|p| p != [0, 0, 0, 0])
                .unwrap();
            x0 = x0.min(first);
            x1 = x1.max(last + 1);
            y0 = y0.min(y);
            y1 = y1.max(y + 1);
        }
    }
    if x1 <= x0 {
        return; // nothing to spread
    }
    let m = 3 * r + 1;
    let (rx0, ry0) = (x0.saturating_sub(m), y0.saturating_sub(m));
    let (rx1, ry1) = ((x1 + m).min(w), (y1 + m).min(h));
    let (rw, rh) = (rx1 - rx0, ry1 - ry0);
    let mut a = vec![0u8; rw * rh * 4];
    for y in 0..rh {
        let s = ((ry0 + y) * w + rx0) * 4;
        a[y * rw * 4..(y + 1) * rw * 4].copy_from_slice(&data[s..s + rw * 4]);
    }
    if sigma >= HALF_RES_SIGMA && rw >= 16 && rh >= 16 {
        a = blur_half_res(&a, rw, rh, sigma);
    } else {
        let mut b = vec![0u8; a.len()];
        for _ in 0..3 {
            box_blur_axis(&a, &mut b, rw, rh, r, true);
            box_blur_axis(&b, &mut a, rw, rh, r, false);
        }
    }
    let dst = px.data_mut();
    for y in 0..rh {
        let d = ((ry0 + y) * w + rx0) * 4;
        dst[d..d + rw * 4].copy_from_slice(&a[y * rw * 4..(y + 1) * rw * 4]);
    }
}

/// Blurs with a standard deviation at or above this are computed at half resolution (the way Skia
/// does for large sigmas): a blur this wide has removed every detail the 2x2 average discards, and
/// it costs a quarter of the full-resolution passes. `blur_half_res_tracks_full_res` bounds the error.
const HALF_RES_SIGMA: f32 = 8.0;

/// Half-resolution blur of a premultiplied RGBA8 `w x h` strip: 2x2 box downsample, blur at
/// `sigma / 2`, bilinear upsample (the 9-3-3-1 weights a 2x upscale gives).
fn blur_half_res(src: &[u8], w: usize, h: usize, sigma: f32) -> Vec<u8> {
    let (hw, hh) = ((w + 1) / 2, (h + 1) / 2);
    let mut small = vec![0u8; hw * hh * 4];
    for y in 0..hh {
        let (ya, yb) = (2 * y, (2 * y + 1).min(h - 1));
        for x in 0..hw {
            let (xa, xb) = (2 * x, (2 * x + 1).min(w - 1));
            for c in 0..4 {
                let sum = src[(ya * w + xa) * 4 + c] as u32
                    + src[(ya * w + xb) * 4 + c] as u32
                    + src[(yb * w + xa) * 4 + c] as u32
                    + src[(yb * w + xb) * 4 + c] as u32;
                small[(y * hw + x) * 4 + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    let r = box_radius(sigma / 2.0);
    let mut tmp = vec![0u8; small.len()];
    for _ in 0..3 {
        box_blur_axis(&small, &mut tmp, hw, hh, r, true);
        box_blur_axis(&tmp, &mut small, hw, hh, r, false);
    }
    // Output pixel i sits at (i + 0.5) / 2 - 0.5 in source space: for even i that is 0.25 toward the
    // previous source pixel, for odd i 0.25 toward the next. Weights 3/4 near, 1/4 far.
    let mut out = vec![0u8; w * h * 4];
    let near_far = |i: usize, n: usize| -> (usize, usize) {
        let s = i / 2;
        let far = if i % 2 == 0 {
            s.saturating_sub(1)
        } else {
            (s + 1).min(n - 1)
        };
        (s, far)
    };
    for y in 0..h {
        let (yn, yf) = near_far(y, hh);
        for x in 0..w {
            let (xn, xf) = near_far(x, hw);
            for c in 0..4 {
                let g = |yy: usize, xx: usize| small[(yy * hw + xx) * 4 + c] as u32;
                let v = 9 * g(yn, xn) + 3 * g(yn, xf) + 3 * g(yf, xn) + g(yf, xf);
                out[(y * w + x) * 4 + c] = ((v + 8) / 16) as u8;
            }
        }
    }
    out
}

/// One box-blur pass along one axis with a sliding window, so the cost is O(pixels) regardless of
/// the radius. Samples outside the surface clamp to the edge pixel (SVG's `duplicate` edge mode).
fn box_blur_axis(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, horizontal: bool) {
    let win = (2 * r + 1) as u32;
    // `(n + win/2) / win` without a hardware divide (it was the loop's cost). Both forms are exact
    // for every reachable window sum n <= 255 * win; `blur_divide_is_exact` proves it exhaustively.
    //  - win <= 63: m = ceil(2^24 / win); n * m < 255 * 2^24 fits u32, error n*(m*win - 2^24) < 2^24.
    //  - larger windows: the same with 2^32 in u64.
    if win <= 63 {
        let m = ((1u32 << 24) + win - 1) / win;
        let half = win / 2;
        box_blur_axis_with(src, dst, w, h, r, horizontal, move |n| {
            (((n + half) * m) >> 24) as u8
        });
    } else {
        let m = ((1u64 << 32) + win as u64 - 1) / win as u64;
        let half = win / 2;
        box_blur_axis_with(src, dst, w, h, r, horizontal, move |n| {
            (((n + half) as u64 * m) >> 32) as u8
        });
    }
}

#[inline(always)]
fn box_blur_axis_with(
    src: &[u8],
    dst: &mut [u8],
    w: usize,
    h: usize,
    r: usize,
    horizontal: bool,
    div: impl Fn(u32) -> u8,
) {
    // **Round, do not truncate.** Six integer passes each biased downward by up to 1/window darken
    // a large flat region visibly — `blur()` must soften an area, not dim it. Rounding makes the
    // error unbiased instead of cumulative.
    if horizontal {
        // Each row is copied once into a left/right edge-replicated strip, so the sliding window is
        // the plain `pad[x + 2r + 1] - pad[x]` with no clamping or bounds checks in the hot loop.
        let mut pad: Vec<[u8; 4]> = vec![[0; 4]; w + 2 * r + 1];
        for lane in 0..h {
            let row = &src[lane * w * 4..(lane + 1) * w * 4];
            let out_row = &mut dst[lane * w * 4..(lane + 1) * w * 4];
            let px = |i: usize| [row[i * 4], row[i * 4 + 1], row[i * 4 + 2], row[i * 4 + 3]];
            for (i, p) in pad.iter_mut().enumerate() {
                *p = px(i.saturating_sub(r).min(w - 1));
            }
            let mut acc = [0u32; 4];
            for p in &pad[..2 * r + 1] {
                for i in 0..4 {
                    acc[i] += p[i] as u32;
                }
            }
            for ((o, out), inn) in out_row
                .chunks_exact_mut(4)
                .zip(&pad[..w])
                .zip(&pad[2 * r + 1..])
            {
                for i in 0..4 {
                    o[i] = div(acc[i]);
                    acc[i] = acc[i] + inn[i] as u32 - out[i] as u32;
                }
            }
        }
    } else {
        // Vertical: one accumulator per column, walked row by row, so every read and write is
        // sequential (the lane-at-a-time walk strides a whole row per sample and misses cache).
        let rowlen = w * 4;
        let row_of = |i: isize| (i.clamp(0, h as isize - 1) as usize) * rowlen;
        let mut acc = vec![0u32; rowlen];
        for k in -(r as isize)..=(r as isize) {
            let p = row_of(k);
            for (s, v) in acc.iter_mut().zip(&src[p..p + rowlen]) {
                *s += *v as u32;
            }
        }
        for y in 0..h {
            let o = y * rowlen;
            for (d, s) in dst[o..o + rowlen].iter_mut().zip(&acc) {
                *d = div(*s);
            }
            let out = row_of(y as isize - r as isize);
            let inn = row_of(y as isize + r as isize + 1);
            for ((s, i), ou) in acc
                .iter_mut()
                .zip(&src[inn..inn + rowlen])
                .zip(&src[out..out + rowlen])
            {
                *s = *s + *i as u32 - *ou as u32;
            }
        }
    }
}

/// `drop-shadow(dx dy blur color)` — a shadow of the surface's **alpha silhouette**, painted behind
/// it. That silhouette is the entire difference from `box-shadow`: a cut-out PNG or an icon glyph
/// casts the shape of its ink, not the shape of its box.
fn drop_shadow(px: &mut Pixmap, dx: f32, dy: f32, blur_px: f32, color: Rgba) {
    let Some(mut shadow) = Pixmap::new(px.width(), px.height()) else {
        return;
    };
    // Tint the source's alpha with the shadow colour, straight into premultiplied form.
    for (dstp, srcp) in shadow.pixels_mut().iter_mut().zip(px.pixels()) {
        let a = ((srcp.alpha() as u32) * (color.a as u32) / 255) as u8;
        *dstp = tiny_skia::ColorU8::from_rgba(color.r, color.g, color.b, a).premultiply();
    }
    blur(&mut shadow, blur_px);

    // Shadow first, then the original over it.
    let Some(mut out) = Pixmap::new(px.width(), px.height()) else {
        return;
    };
    let paint = tiny_skia::PixmapPaint::default();
    out.draw_pixmap(
        dx.round() as i32,
        dy.round() as i32,
        shadow.as_ref(),
        &paint,
        tiny_skia::Transform::identity(),
        None,
    );
    out.draw_pixmap(
        0,
        0,
        px.as_ref(),
        &paint,
        tiny_skia::Transform::identity(),
        None,
    );
    px.data_mut().copy_from_slice(out.data());
}

/// Clip an offscreen group's surface to a `clip-path` basic shape.
///
/// `reference` is the **border box of the element that declared the clip**, already translated into
/// the surface's coordinates — not the box of whatever descendant is being painted. Getting that
/// wrong is silent: percentages still resolve, the shape still draws, it is just in the wrong place
/// and the wrong size, which looks like a layout bug rather than a clip bug.
///
/// A shape we cannot build (a degenerate radius, a polygon with fewer than three points) clips
/// **nothing** rather than everything. Erasing the element would be the more "correct-looking"
/// failure and it is the wrong one: an unclipped element is visibly wrong and fixable, a vanished
/// one reads as content that was never there.
pub(crate) fn apply_clip_shape(px: &mut Pixmap, shape: &manuk_css::ClipShape, reference: Rect) {
    use manuk_css::ClipShape as CS;
    if reference.width <= 0.0 || reference.height <= 0.0 {
        return;
    }
    let (w, h) = (reference.width, reference.height);
    // A `<position>` / inset component: percentages against the matching axis of the reference box.
    let x_of = |d: manuk_css::Dim| reference.x + d.resolve(w, 0.0);
    let y_of = |d: manuk_css::Dim| reference.y + d.resolve(h, 0.0);
    // A `<shape-radius>`. `axis` is the box side a LENGTH-percentage resolves against; a bare
    // `circle(50%)` instead uses the CSS reference-box diagonal, which is neither side.
    let radius = |r: manuk_css::ShapeRadius, cx: f32, cy: f32, axis: f32| -> f32 {
        use manuk_css::ShapeRadius as SR;
        let (dx0, dx1) = ((cx - reference.x).abs(), (reference.x + w - cx).abs());
        let (dy0, dy1) = ((cy - reference.y).abs(), (reference.y + h - cy).abs());
        match r {
            SR::ClosestSide => dx0.min(dx1).min(dy0).min(dy1),
            SR::FarthestSide => dx0.max(dx1).max(dy0).max(dy1),
            SR::Len(manuk_css::Dim::Percent(p)) if axis <= 0.0 => {
                // The diagonal form: sqrt(w² + h²) / √2.
                (w * w + h * h).sqrt() / std::f32::consts::SQRT_2 * p / 100.0
            }
            SR::Len(d) => d.resolve(if axis > 0.0 { axis } else { w }, 0.0),
        }
    };

    // Built as an `Option<Path>` rather than a `PathBuilder` because the rounded `inset()` case
    // reuses `round_rect_path`, which already hands back a finished path.
    let mut path: Option<tiny_skia::Path> = None;
    let mut pb = tiny_skia::PathBuilder::new();
    let mut even_odd = false;
    match shape {
        CS::Inset {
            top,
            right,
            bottom,
            left,
            round,
        } => {
            let x0 = reference.x + left.resolve(w, 0.0);
            let y0 = reference.y + top.resolve(h, 0.0);
            let x1 = reference.x + w - right.resolve(w, 0.0);
            let y1 = reference.y + h - bottom.resolve(h, 0.0);
            // Overlapping insets produce an EMPTY shape, and that is the point of `inset(50%)` —
            // the `.visually-hidden` idiom. Clamping the rect to non-negative would render the
            // screen-reader-only text this is meant to remove.
            if x1 <= x0 || y1 <= y0 {
                px.data_mut().fill(0);
                return;
            }
            let r = round.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
            let Some(rect) = tiny_skia::Rect::from_ltrb(x0, y0, x1, y1) else {
                return;
            };
            let box_rect = Rect {
                x: x0,
                y: y0,
                width: x1 - x0,
                height: y1 - y0,
            };
            match (r > 0.0)
                .then(|| crate::round_rect_path(box_rect, r))
                .flatten()
            {
                Some(p) => path = Some(p),
                None => pb.push_rect(rect),
            }
        }
        CS::Circle { cx, cy, r } => {
            let (x, y) = (x_of(*cx), y_of(*cy));
            let rr = radius(*r, x, y, 0.0);
            if rr <= 0.0 {
                px.data_mut().fill(0);
                return;
            }
            pb.push_circle(x, y, rr);
        }
        CS::Ellipse { cx, cy, rx, ry } => {
            let (x, y) = (x_of(*cx), y_of(*cy));
            let (a, b) = (radius(*rx, x, y, w), radius(*ry, x, y, h));
            if a <= 0.0 || b <= 0.0 {
                px.data_mut().fill(0);
                return;
            }
            let Some(oval) = tiny_skia::Rect::from_ltrb(x - a, y - b, x + a, y + b) else {
                return;
            };
            pb.push_oval(oval);
        }
        CS::Polygon {
            even_odd: eo,
            points,
        } => {
            // CSS Shapes: a polygon with fewer than three vertices has no area, so its clip region is
            // EMPTY — everything is clipped. eBay's "Skip to main content" link hides itself with
            // `clip-path: polygon(0 0, 0 0)`; leaving it unclipped painted it over "Hi! Sign in".
            if points.len() < 3 {
                px.data_mut().fill(0);
                return;
            }
            even_odd = *eo;
            for (i, (px_d, py_d)) in points.iter().enumerate() {
                let (x, y) = (x_of(*px_d), y_of(*py_d));
                if i == 0 {
                    pb.move_to(x, y);
                } else {
                    pb.line_to(x, y);
                }
            }
            pb.close();
        }
    }
    let Some(path) = path.or_else(|| pb.finish()) else {
        return; // degenerate geometry — unclipped, never erased
    };
    let Some(mut mask) = tiny_skia::Mask::new(px.width(), px.height()) else {
        return;
    };
    mask.fill_path(
        &path,
        if even_odd {
            tiny_skia::FillRule::EvenOdd
        } else {
            tiny_skia::FillRule::Winding
        },
        true, // anti-aliased: a polygon's diagonal is the whole reason the property is used
        tiny_skia::Transform::identity(),
    );
    px.apply_mask(&mask);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fill a 1-pixel-tall surface with one opaque colour and read back the filtered pixel.
    fn one_px(color: Rgba, ops: &[FilterOp]) -> (u8, u8, u8, u8) {
        let mut px = Pixmap::new(1, 1).unwrap();
        px.pixels_mut()[0] =
            tiny_skia::ColorU8::from_rgba(color.r, color.g, color.b, color.a).premultiply();
        apply_filters(&mut px, ops);
        let p = px.pixels()[0].demultiply();
        (p.red(), p.green(), p.blue(), p.alpha())
    }

    /// W7.H7.a.a: the ink-bounded, row-sequential blur must equal the plain whole-surface blur
    /// byte for byte — on sparse ink in the middle, ink touching an edge, and a dense surface.
    #[test]
    fn blur_matches_the_whole_surface_reference() {
        fn reference(px: &mut Pixmap, sigma: f32) {
            let (w, h) = (px.width() as usize, px.height() as usize);
            let r = box_radius(sigma);
            let mut a = px.data().to_vec();
            let mut b = vec![0u8; a.len()];
            for _ in 0..3 {
                naive_axis(&a, &mut b, w, h, r, true);
                naive_axis(&b, &mut a, w, h, r, false);
            }
            px.data_mut().copy_from_slice(&a);
        }
        fn naive_axis(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, hor: bool) {
            let (lanes, len, stride, lane_stride) = if hor {
                (h, w, 4usize, w * 4)
            } else {
                (w, h, w * 4, 4usize)
            };
            let win = (2 * r + 1) as u32;
            for lane in 0..lanes {
                for x in 0..len {
                    let mut acc = [0u32; 4];
                    for k in -(r as isize)..=(r as isize) {
                        let i = (x as isize + k).clamp(0, len as isize - 1) as usize;
                        for c in 0..4 {
                            acc[c] += src[lane * lane_stride + i * stride + c] as u32;
                        }
                    }
                    for c in 0..4 {
                        dst[lane * lane_stride + x * stride + c] = ((acc[c] + win / 2) / win) as u8;
                    }
                }
            }
        }
        let mut seed = 0x1234_5678u32;
        let mut rnd = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 24) as u8
        };
        for (w, h, boxr, sigma) in [
            (
                90usize,
                70usize,
                (30usize, 20usize, 55usize, 40usize),
                2.0f32,
            ),
            (90, 70, (0, 0, 20, 15), 3.0),
            (90, 70, (60, 50, 90, 70), 1.5),
            (90, 70, (0, 0, 90, 70), 4.0),
        ] {
            let mut px = Pixmap::new(w as u32, h as u32).unwrap();
            for y in boxr.1..boxr.3 {
                for x in boxr.0..boxr.2 {
                    let a = rnd() | 1;
                    px.pixels_mut()[y * w + x] =
                        tiny_skia::ColorU8::from_rgba(rnd() % (a.max(1)), 7, 9, a).premultiply();
                }
            }
            let mut want = px.clone();
            reference(&mut want, sigma);
            blur(&mut px, sigma);
            assert_eq!(px.data(), want.data(), "box {boxr:?} sigma {sigma}");
        }
    }

    /// W7.H7.a.a: the half-resolution path (large sigmas) stays close to the full-resolution blur:
    /// mean absolute channel error and the worst pixel on a hard-edged, text-like pattern.
    #[test]
    fn blur_half_res_tracks_full_res() {
        let (w, h) = (160usize, 90usize);
        let mut px = Pixmap::new(w as u32, h as u32).unwrap();
        for y in 0..h {
            for x in 0..w {
                // Opaque page-like content: bars, a box and a gradient.
                let v = if (x / 7 + y / 5) % 3 == 0 {
                    230
                } else {
                    40u8.wrapping_add((x as u32 * 2) as u8) / 2
                };
                let (r, g, b) = if (40..90).contains(&x) && (20..60).contains(&y) {
                    (250, 20, 20)
                } else {
                    (v, v, v)
                };
                px.pixels_mut()[y * w + x] =
                    tiny_skia::ColorU8::from_rgba(r, g, b, 255).premultiply();
            }
        }
        let sigma = 12.5;
        let r = box_radius(sigma);
        let mut a = px.data().to_vec();
        let mut b = vec![0u8; a.len()];
        for _ in 0..3 {
            box_blur_axis(&a, &mut b, w, h, r, true);
            box_blur_axis(&b, &mut a, w, h, r, false);
        }
        let mut half = px.clone();
        blur(&mut half, sigma);
        let (mut sum, mut worst) = (0u64, 0i32);
        for (x, y) in a.iter().zip(half.data()) {
            let d = (*x as i32 - *y as i32).abs();
            sum += d as u64;
            worst = worst.max(d);
        }
        let mean = sum as f64 / a.len() as f64;
        assert!(mean < 3.0, "mean abs error {mean}");
        assert!(worst <= 24, "worst pixel error {worst} (mean {mean})");
    }

    /// The multiply-shift divides used by the blur equal integer `(n + win/2) / win` for every
    /// window the blur can use (radius 1..=256 -> odd win 3..=513) and every reachable sum.
    #[test]
    fn blur_divide_is_exact() {
        for r in 1..=256usize {
            let win = (2 * r + 1) as u32;
            let half = win / 2;
            let m32 = ((1u32 << 24) + win - 1) / win;
            let m64 = ((1u64 << 32) + win as u64 - 1) / win as u64;
            for n in 0..=255 * win {
                let want = (n + half) / win;
                if win <= 63 {
                    assert_eq!((((n + half) * m32) >> 24), want, "u32 win {win} n {n}");
                }
                assert_eq!(
                    (((n + half) as u64 * m64) >> 32) as u32,
                    want,
                    "u64 win {win} n {n}"
                );
            }
        }
    }

    #[test]
    #[ignore]
    fn bench_axes() {
        let (w, h) = (1008usize, 154usize);
        let src: Vec<u8> = (0..w * h * 4).map(|i| (i * 31 % 251) as u8).collect();
        let mut dst = vec![0u8; src.len()];
        for hor in [true, false] {
            let t = std::time::Instant::now();
            for _ in 0..50 {
                box_blur_axis(&src, &mut dst, w, h, 11, hor);
            }
            eprintln!("axis hor={hor}: {:?}/pass", t.elapsed() / 50);
        }
    }

    /// The colour matrices are spec constants, so they have exact expected answers. A filter that
    /// is merely "in the right direction" is the kind of approximation that never gets corrected.
    #[test]
    fn colour_filters_hit_their_spec_values() {
        let red = Rgba {
            r: 255,
            g: 0,
            b: 0,
            a: 255,
        };
        // grayscale(1) of pure red = the luminance coefficient, 0.213 * 255 = 54.3 → 54.
        let g = one_px(red, &[FilterOp::Grayscale(1.0)]);
        assert_eq!(
            (g.0, g.1, g.2),
            (54, 54, 54),
            "grayscale(1) of #f00 must be the 0.213 luminance grey; got {g:?}"
        );
        // grayscale(0) is the identity — an amount of zero must not touch the pixel.
        assert_eq!(one_px(red, &[FilterOp::Grayscale(0.0)]), (255, 0, 0, 255));
        // invert(1) of red is cyan.
        assert_eq!(one_px(red, &[FilterOp::Invert(1.0)]), (0, 255, 255, 255));
        // brightness(0) is black, and alpha survives it (a common way to dim a thumbnail).
        assert_eq!(one_px(red, &[FilterOp::Brightness(0.0)]), (0, 0, 0, 255));
        // opacity(0.5) halves alpha and nothing else.
        let o = one_px(red, &[FilterOp::Opacity(0.5)]);
        assert!(
            o.3 == 128 || o.3 == 127,
            "opacity(.5) must halve alpha; got {o:?}"
        );
        // sepia(1) of white is the row sums of the sepia matrix, clamped.
        let sep = one_px(
            Rgba {
                r: 255,
                g: 255,
                b: 255,
                a: 255,
            },
            &[FilterOp::Sepia(1.0)],
        );
        // Rows 1 and 2 sum past 1.0 and clamp; row 3 sums to 0.937 → 239.
        assert_eq!(
            (sep.0, sep.1, sep.2),
            (255, 255, 239),
            "sepia(1) of white must be the matrix row sums; got {sep:?}"
        );
    }

    /// **Order is not decorative.** The list is a pipeline, so a renderer that sorted or
    /// commuted it would silently produce a different picture on real pages.
    #[test]
    fn filter_order_changes_the_result() {
        let red = Rgba {
            r: 255,
            g: 0,
            b: 0,
            a: 255,
        };
        let a = one_px(red, &[FilterOp::Grayscale(1.0), FilterOp::Sepia(1.0)]);
        let b = one_px(red, &[FilterOp::Sepia(1.0), FilterOp::Grayscale(1.0)]);
        assert_ne!(
            a, b,
            "grayscale→sepia and sepia→grayscale must differ; both gave {a:?}"
        );
    }

    /// A blur must **soften an edge outward while leaving the interior alone**, and it must not
    /// dim what it blurs. Those are three separate failure modes and this pins all three.
    ///
    /// The subject is a filled block, not a single lit pixel — deliberately. An 8-bit surface
    /// *cannot* represent a delta spread over a few hundred pixels, so a single-pixel test would
    /// have measured the format's rounding rather than the blur, and no correct implementation
    /// could pass it. (It was written that way first, and failed for exactly that reason.)
    #[test]
    fn blur_softens_the_edge_without_dimming_the_interior() {
        const W: usize = 64;
        let mut px = Pixmap::new(W as u32, W as u32).unwrap();
        for y in 20..44 {
            for x in 20..44 {
                px.pixels_mut()[y * W + x] =
                    tiny_skia::ColorU8::from_rgba(255, 255, 255, 255).premultiply();
            }
        }
        let before: u32 = px.pixels().iter().map(|p| p.alpha() as u32).sum();
        let outside_before = px.pixels()[32 * W + 46].alpha();
        blur(&mut px, 3.0);
        let centre = px.pixels()[32 * W + 32].alpha();
        let outside = px.pixels()[32 * W + 46].alpha();
        let edge = px.pixels()[32 * W + 44].alpha();
        assert_eq!(outside_before, 0, "the probe point must start transparent");
        assert!(
            centre >= 250,
            "the interior of a blurred block must stay opaque; got {centre}"
        );
        assert!(
            outside > 0,
            "ink must spread 2px past the block's edge; got {outside}"
        );
        assert!(
            edge > 0 && edge < 250,
            "the edge itself must become a ramp, not a step; got {edge}"
        );
        let after: u32 = px.pixels().iter().map(|p| p.alpha() as u32).sum();
        // Blur conserves energy; rounded integer passes lose a fraction of a percent, not a fifth.
        assert!(
            after * 100 > before * 95 && after < before * 2,
            "blur must conserve alpha: {before} -> {after}"
        );
    }

    /// `blur(0)` and an empty list are both the identity — a no-op filter must not cost fidelity.
    #[test]
    fn zero_blur_is_the_identity() {
        let mut px = Pixmap::new(8, 8).unwrap();
        px.pixels_mut()[10] = tiny_skia::ColorU8::from_rgba(10, 20, 30, 255).premultiply();
        let before = px.data().to_vec();
        apply_filters(&mut px, &[FilterOp::Blur(0.0)]);
        assert_eq!(px.data(), &before[..], "blur(0) must change nothing");
    }

    /// `drop-shadow` casts the ALPHA SILHOUETTE, offset — so a pixel that was transparent at the
    /// offset position becomes shadow-coloured, and the source pixel survives on top.
    #[test]
    fn drop_shadow_casts_the_alpha_silhouette_offset() {
        let mut px = Pixmap::new(16, 16).unwrap();
        px.pixels_mut()[4 * 16 + 4] = tiny_skia::ColorU8::from_rgba(255, 0, 0, 255).premultiply();
        apply_filters(
            &mut px,
            &[FilterOp::DropShadow {
                dx: 3.0,
                dy: 0.0,
                blur: 0.0,
                color: Rgba {
                    r: 0,
                    g: 0,
                    b: 255,
                    a: 255,
                },
            }],
        );
        let src = px.pixels()[4 * 16 + 4].demultiply();
        let shadow = px.pixels()[4 * 16 + 7].demultiply();
        assert_eq!(
            (src.red(), src.green(), src.blue()),
            (255, 0, 0),
            "the source pixel must still be on top of its own shadow"
        );
        assert_eq!(
            (shadow.red(), shadow.green(), shadow.blue(), shadow.alpha()),
            (0, 0, 255, 255),
            "a blue drop-shadow offset 3px must land at +3px"
        );
    }
}
