//! Value parsing for the minimal cascade.
//!
//! Lengths/numbers go through `cssparser`'s tokenizer (the same one Stylo builds
//! on) so units, signs, and scientific notation are handled correctly. Colors are
//! parsed by hand for the common `#hex` / `rgb()` / named forms — the full CSS
//! Color grammar is Stylo's job.

use std::sync::atomic::{AtomicU32, Ordering};

use cssparser::{Parser, ParserInput, Token};

use crate::Dim;

/// The viewport size (CSS px) used to resolve `vw`/`vh`/`vmin`/`vmax` to px at parse
/// time, stored as `f32` bit patterns. Global (not per-cascade) because `parse_dim`
/// is called from ~20 sites that only thread `font_size`; the cascade entry points
/// set this before parsing. Eager resolution means a viewport resize needs a
/// re-cascade for viewport-unit lengths to update — which the page pipeline already
/// does on relayout. Defaults to a common desktop size so tests/pre-cascade parses
/// stay sane.
/// Device pixel ratio (physical px per CSS px) the host window reports; `window.devicePixelRatio`
/// reads it. Default 1.0. W7.H6.2.
static DPR: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());

/// Set the device pixel ratio (clamped to a sane 0.25..=8 range; non-finite -> 1).
pub fn set_device_pixel_ratio(r: f32) {
    let r = if r.is_finite() {
        r.clamp(0.25, 8.0)
    } else {
        1.0
    };
    DPR.store(r.to_bits(), Ordering::Relaxed);
    // Until a page lays out at a zoom of its own, the surface is `dpr` physical px per CSS px.
    set_view_scale(r);
}

/// Physical layout px per CSS px of the current surface (`user_zoom * dpr`). The width a cascade or
/// layout is handed is physical; the viewport the PAGE sees (`innerWidth`, `vw`, `@media (width)`)
/// is that divided by this. W7.H6.2.b.
static VIEW_SCALE: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());

/// Set the physical-px-per-CSS-px scale (non-finite or <= 0 -> 1).
pub fn set_view_scale(s: f32) {
    let s = if s.is_finite() && s > 0.0 { s } else { 1.0 };
    VIEW_SCALE.store(s.to_bits(), Ordering::Relaxed);
}

/// The scale last set by [`set_view_scale`] / [`set_device_pixel_ratio`] / a zoomed relayout.
pub fn view_scale() -> f32 {
    f32::from_bits(VIEW_SCALE.load(Ordering::Relaxed))
}

/// The device pixel ratio the host last reported (see [`set_device_pixel_ratio`]).
pub fn device_pixel_ratio() -> f32 {
    f32::from_bits(DPR.load(Ordering::Relaxed))
}

static VP_W: AtomicU32 = AtomicU32::new(1280.0_f32.to_bits());
static VP_H: AtomicU32 = AtomicU32::new(720.0_f32.to_bits());

/// ⚠⚠⚠ **THE INITIAL CONTAINING BLOCK IS NOT THE WINDOW, AND CONFLATING THEM IS WHY
/// `html { overflow: scroll }` RESOLVED `100vw` TO THE FULL WINDOW WIDTH.**
///
/// CSS Values 4 §5.1.1 resolves viewport-percentage units against the **initial containing block**,
/// and CSS Overflow puts the classic scrollbar *inside* the window and *outside* the ICB. So on a
/// page whose root element scrolls unconditionally, the two differ by the scrollbar's width —
/// and they differ for `@media (width:…)` and `documentElement.clientWidth` too, which are the same
/// question asked twice more. `window.innerWidth` is the one that keeps the WINDOW: Chrome, in a
/// 200px frame with `html { overflow: scroll }`, answers `innerWidth` **200** and `100vw`
/// **185px**.
///
/// Two stores, then, and the ICB one is what every *layout* question reads:
///
/// ```text
///     VP_W  / VP_H   the window's inner size   -> window.innerWidth / innerHeight
///     ICB_W / ICB_H  the initial containing block -> vw/vh/vmin/vmax/sv*/lv*/dv*,
///                                                   @media (width), documentElement.clientWidth,
///                                                   the ICB height a root `height: 100%` resolves against
/// ```
///
/// [`set_viewport`] resets the ICB to the window, so a host that knows nothing about scrollbars gets
/// today's behaviour exactly; only the page pipeline, which knows the root element's `overflow`
/// **after** the first cascade, narrows it with [`set_icb`].
static ICB_W: AtomicU32 = AtomicU32::new(1280.0_f32.to_bits());
static ICB_H: AtomicU32 = AtomicU32::new(720.0_f32.to_bits());

/// Set the viewport (window inner) size in CSS px. **Resets the ICB to match** — a new window is a
/// new page whose root `overflow` has not been cascaded yet, and leaving a stale gutter reserved
/// across a resize is how a 15px error becomes permanent.
pub fn set_viewport(w: f32, h: f32) {
    VP_W.store(w.to_bits(), Ordering::Relaxed);
    VP_H.store(h.to_bits(), Ordering::Relaxed);
    set_icb(w, h);
}

/// Set only the viewport width, preserving the last-known height. Cascade sites thread
/// an authoritative width but not always a height, so they update width alone.
pub fn set_viewport_width(w: f32) {
    VP_W.store(w.to_bits(), Ordering::Relaxed);
    ICB_W.store(w.to_bits(), Ordering::Relaxed);
}

/// Narrow (or restore) the initial containing block — see [`ICB_W`]. Called by the page pipeline
/// once it knows the root element's `overflow`.
pub fn set_icb(w: f32, h: f32) {
    ICB_W.store(w.to_bits(), Ordering::Relaxed);
    ICB_H.store(h.to_bits(), Ordering::Relaxed);
}

/// The initial containing block `(width, height)` in CSS px — the reference for viewport units,
/// `@media` sizes and the root element's client box. Equal to [`viewport_size`] unless the root
/// element reserves a scrollbar gutter.
pub fn icb_size() -> (f32, f32) {
    (
        f32::from_bits(ICB_W.load(Ordering::Relaxed)),
        f32::from_bits(ICB_H.load(Ordering::Relaxed)),
    )
}

/// The current viewport `(width, height)` in CSS px (see [`set_viewport`]). Public so the
/// Stylo cascade path can build its `Device` with the same viewport the minimal path uses.
pub fn viewport_size() -> (f32, f32) {
    (
        f32::from_bits(VP_W.load(Ordering::Relaxed)),
        f32::from_bits(VP_H.load(Ordering::Relaxed)),
    )
}

/// What a viewport-percentage unit resolves against — the **ICB**, not the window. See [`ICB_W`].
fn viewport() -> (f32, f32) {
    icb_size()
}

/// 8-bit RGBA color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const BLACK: Rgba = Rgba::new(0, 0, 0, 255);
    pub const WHITE: Rgba = Rgba::new(255, 255, 255, 255);
    pub const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Rgba { r, g, b, a }
    }
}

/// Run `f` over the first token of `input`, if any.
fn with_first_token<T>(input: &str, f: impl FnOnce(&Token) -> Option<T>) -> Option<T> {
    let mut pi = ParserInput::new(input);
    let mut p = Parser::new(&mut pi);
    let tok = p.next().ok()?;
    f(tok)
}

/// Convert a dimension `value`+`unit` to px, resolving font-relative units against
/// `font_size`. Returns `None` for units outside the subset.
fn dimension_to_px(value: f32, unit: &str, font_size: f32) -> Option<f32> {
    match unit.to_ascii_lowercase().as_str() {
        "px" => Some(value),
        "em" | "rem" => Some(value * font_size),
        "pt" => Some(value * 96.0 / 72.0),
        "pc" => Some(value * 16.0),
        "in" => Some(value * 96.0),
        "cm" => Some(value * 96.0 / 2.54),
        "mm" => Some(value * 96.0 / 25.4),
        "q" => Some(value * 96.0 / 101.6),
        "vw" | "vi" => Some(value * viewport().0 / 100.0),
        "vh" | "vb" => Some(value * viewport().1 / 100.0),
        "vmin" => Some(value * viewport().0.min(viewport().1) / 100.0),
        "vmax" => Some(value * viewport().0.max(viewport().1) / 100.0),
        _ => None,
    }
}

/// Parse a `<length-percentage> | auto` into a [`Dim`]. Unitless `0` is accepted, and the
/// additive form of `calc()` (`calc(<len/%> ± <len/%> …)`) is reduced to [`Dim::Calc`].
pub fn parse_dim(input: &str, font_size: f32) -> Dim {
    let t = input.trim();
    // `get` (not `[..5]`): a multibyte char straddling byte 5 is not a char boundary, and a page's CSS
    // value like `2J:.ѻ` must not panic the parser.
    if t.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("calc(")) {
        if let Some(d) = parse_calc(t, font_size) {
            return d;
        }
    }
    with_first_token(input, |tok| match tok {
        Token::Ident(id) if id.eq_ignore_ascii_case("auto") => Some(Dim::Auto),
        Token::Percentage { unit_value, .. } => Some(Dim::Percent(unit_value * 100.0)),
        Token::Dimension { value, unit, .. } => {
            dimension_to_px(*value, unit, font_size).map(Dim::Px)
        }
        Token::Number { value, .. } if *value == 0.0 => Some(Dim::Px(0.0)),
        _ => None,
    })
    .unwrap_or(Dim::Auto)
}

/// Evaluate a `calc()` expression: numbers, lengths, and percentages combined with
/// `+ - * /`, parentheses, and nested `calc()`. The result is the linear form
/// `px + pct% of the reference` (CSS forbids the non-linear combinations, e.g. `%*%`).
fn parse_calc(input: &str, font_size: f32) -> Option<Dim> {
    let low = input.trim().to_ascii_lowercase();
    let inner = low.strip_prefix("calc(")?;
    let inner = inner.strip_suffix(')')?;
    let toks = tokenize_calc(inner, font_size)?;
    let mut p = CalcParser { toks: &toks, i: 0 };
    let v = p.expr()?;
    if p.i != p.toks.len() {
        return None;
    }
    #[allow(clippy::redundant_guards)] // float literal patterns are not valid
    Some(match v {
        CalcVal::Num(n) => Dim::Px(n),
        CalcVal::Dim { px, pct } if pct == 0.0 => Dim::Px(px),
        CalcVal::Dim { px, pct } if px == 0.0 => Dim::Percent(pct),
        CalcVal::Dim { px, pct } => Dim::Calc { px, pct },
    })
}

/// A `calc()` operand: a dimensionless number or a length+percentage.
#[derive(Clone, Copy)]
enum CalcVal {
    Num(f32),
    Dim { px: f32, pct: f32 },
}

impl CalcVal {
    fn add(self, o: CalcVal, sub: bool) -> Option<CalcVal> {
        let s = if sub { -1.0 } else { 1.0 };
        match (self, o) {
            (CalcVal::Num(a), CalcVal::Num(b)) => Some(CalcVal::Num(a + s * b)),
            (CalcVal::Dim { px, pct }, CalcVal::Dim { px: p2, pct: c2 }) => Some(CalcVal::Dim {
                px: px + s * p2,
                pct: pct + s * c2,
            }),
            _ => None, // number ± dimension is invalid
        }
    }
    fn mul(self, o: CalcVal) -> Option<CalcVal> {
        match (self, o) {
            (CalcVal::Num(a), CalcVal::Num(b)) => Some(CalcVal::Num(a * b)),
            (CalcVal::Num(n), CalcVal::Dim { px, pct })
            | (CalcVal::Dim { px, pct }, CalcVal::Num(n)) => Some(CalcVal::Dim {
                px: px * n,
                pct: pct * n,
            }),
            _ => None, // dimension * dimension is invalid
        }
    }
    fn div(self, o: CalcVal) -> Option<CalcVal> {
        let CalcVal::Num(d) = o else { return None }; // may only divide by a number
        if d == 0.0 {
            return None;
        }
        Some(match self {
            CalcVal::Num(a) => CalcVal::Num(a / d),
            CalcVal::Dim { px, pct } => CalcVal::Dim {
                px: px / d,
                pct: pct / d,
            },
        })
    }
}

#[derive(Clone, Copy)]
enum CalcTok {
    Val(CalcVal),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
}

/// Tokenize a calc() body. Handles unit-suffixed numbers, `%`, operators, parens, and a
/// transparent nested `calc(`.
fn tokenize_calc(s: &str, fs: f32) -> Option<Vec<CalcTok>> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i] as char;
        if c.is_whitespace() {
            i += 1;
        } else if c == '+' {
            out.push(CalcTok::Plus);
            i += 1;
        } else if c == '-' {
            out.push(CalcTok::Minus);
            i += 1;
        } else if c == '*' {
            out.push(CalcTok::Star);
            i += 1;
        } else if c == '/' {
            out.push(CalcTok::Slash);
            i += 1;
        } else if c == '(' {
            out.push(CalcTok::LParen);
            i += 1;
        } else if c == ')' {
            out.push(CalcTok::RParen);
            i += 1;
        } else if b[i..].starts_with(b"calc(") {
            out.push(CalcTok::LParen); // nested calc is transparent
            i += 5;
        } else if c.is_ascii_digit() || c == '.' {
            // A number, optionally with a unit or `%`.
            let start = i;
            while i < b.len() && ((b[i] as char).is_ascii_digit() || b[i] == b'.') {
                i += 1;
            }
            let num: f32 = s[start..i].parse().ok()?;
            let ustart = i;
            while i < b.len() && ((b[i] as char).is_ascii_alphabetic() || b[i] == b'%') {
                i += 1;
            }
            let unit = &s[ustart..i];
            let val = if unit.is_empty() {
                CalcVal::Num(num)
            } else if unit == "%" {
                CalcVal::Dim { px: 0.0, pct: num }
            } else {
                CalcVal::Dim {
                    px: dimension_to_px(num, unit, fs)?,
                    pct: 0.0,
                }
            };
            out.push(CalcTok::Val(val));
        } else {
            return None;
        }
    }
    Some(out)
}

struct CalcParser<'a> {
    toks: &'a [CalcTok],
    i: usize,
}

impl CalcParser<'_> {
    fn peek(&self) -> Option<CalcTok> {
        self.toks.get(self.i).copied()
    }
    fn expr(&mut self) -> Option<CalcVal> {
        let mut v = self.term()?;
        while let Some(op @ (CalcTok::Plus | CalcTok::Minus)) = self.peek() {
            self.i += 1;
            let rhs = self.term()?;
            v = v.add(rhs, matches!(op, CalcTok::Minus))?;
        }
        Some(v)
    }
    fn term(&mut self) -> Option<CalcVal> {
        let mut v = self.factor()?;
        while let Some(op @ (CalcTok::Star | CalcTok::Slash)) = self.peek() {
            self.i += 1;
            let rhs = self.factor()?;
            v = if matches!(op, CalcTok::Star) {
                v.mul(rhs)?
            } else {
                v.div(rhs)?
            };
        }
        Some(v)
    }
    fn factor(&mut self) -> Option<CalcVal> {
        match self.peek()? {
            CalcTok::Minus => {
                self.i += 1;
                self.factor()?.mul(CalcVal::Num(-1.0))
            }
            CalcTok::Plus => {
                self.i += 1;
                self.factor()
            }
            CalcTok::LParen => {
                self.i += 1;
                let v = self.expr()?;
                matches!(self.peek(), Some(CalcTok::RParen)).then_some(())?;
                self.i += 1;
                Some(v)
            }
            CalcTok::Val(v) => {
                self.i += 1;
                Some(v)
            }
            _ => None,
        }
    }
}

/// Which axis an alignment longhand distributes along. `left`/`right` are the only keywords that
/// depend on it: they are legal on `justify-*` (the inline axis) and **invalid** on `align-*`, where
/// the whole declaration is dropped and the initial value stands. Threading the axis is what keeps
/// one shared parser from inventing `align-content: right`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AlignAxis {
    /// `justify-*` — the inline axis; accepts `left` / `right`.
    Inline,
    /// `align-*` — the block/cross axis; `left` / `right` are invalid here.
    Block,
}

/// A `<content-distribution> | <content-position>` value — the value set shared by
/// `justify-content` and `align-content` (CSS Box Alignment §4/§5).
///
/// **One function for both axes, deliberately.** These two properties were hand-written as separate
/// match blocks and only one of them existed; the pair reads as coverage of the family precisely
/// because the neighbouring arm is right (t980, t981). A shared parser makes a missing property a
/// missing *call site*, which grep finds, rather than a missing arm, which nothing finds.
///
/// Everything unrecognised — including the initial `normal` and an explicit `stretch` — is
/// [`crate::JustifyContent::Normal`], which is `stretch` in a grid and `flex-start` in a flex
/// container's main axis. Collapsing `normal` into `FlexStart` here is what silently disabled CSS
/// Grid §11.8 "Stretch auto Tracks" once already.
pub fn parse_content_distribution(input: &str, axis: AlignAxis) -> crate::JustifyContent {
    use crate::JustifyContent as J;
    let inline = axis == AlignAxis::Inline;
    match input.trim() {
        "center" => J::Center,
        "flex-end" | "end" => J::FlexEnd,
        "right" if inline => J::FlexEnd,
        "space-between" => J::SpaceBetween,
        "space-around" => J::SpaceAround,
        "space-evenly" => J::SpaceEvenly,
        "flex-start" | "start" => J::FlexStart,
        "left" if inline => J::FlexStart,
        _ => J::Normal,
    }
}

/// A `<self-position> | baseline | stretch` value — the value set shared by `align-items`,
/// `justify-items`, `align-self` and `justify-self`. See [`parse_content_distribution`] for why this
/// is one function rather than four match blocks, and [`AlignAxis`] for the one keyword pair that
/// still has to know which axis it is on.
pub fn parse_item_alignment(input: &str, axis: AlignAxis) -> crate::AlignItems {
    use crate::AlignItems as A;
    let inline = axis == AlignAxis::Inline;
    match input.trim() {
        "center" => A::Center,
        "flex-end" | "end" | "self-end" => A::FlexEnd,
        "right" if inline => A::FlexEnd,
        "flex-start" | "start" | "self-start" => A::FlexStart,
        "left" if inline => A::FlexStart,
        "baseline" | "first baseline" | "last baseline" => A::Baseline,
        "stretch" => A::Stretch,
        // ⚠ `normal` and every UNRECOGNISED value both land here, and that is deliberate: `normal`
        // IS the initial value, so an unparsable declaration falling back to it is exactly the
        // "declaration ignored" the cascade asks for. `stretch` gets its own arm above because it
        // is the one keyword `normal` is NOT a synonym for — see `AlignItems::Normal`.
        _ => A::Normal,
    }
}

/// Parse a `<length>` to px (no percent/auto). Used for line-height etc.
pub fn parse_length_px(input: &str, font_size: f32) -> Option<f32> {
    with_first_token(input, |tok| match tok {
        Token::Dimension { value, unit, .. } => dimension_to_px(*value, unit, font_size),
        Token::Number { value, .. } if *value == 0.0 => Some(0.0),
        _ => None,
    })
}

/// Resolve a `font-size` value against the parent's font size (for `em`/`%`).
pub fn resolve_font_size(input: &str, parent_font_size: f32) -> Option<f32> {
    // Absolute-size keywords (approximate CSS scale).
    match input.to_ascii_lowercase().as_str() {
        "xx-small" => return Some(9.6),
        "x-small" => return Some(12.0),
        "small" => return Some(13.33),
        "medium" => return Some(16.0),
        "large" => return Some(18.0),
        "x-large" => return Some(24.0),
        "xx-large" => return Some(32.0),
        "smaller" => return Some(parent_font_size / 1.2),
        "larger" => return Some(parent_font_size * 1.2),
        _ => {}
    }
    with_first_token(input, |tok| match tok {
        Token::Percentage { unit_value, .. } => Some(parent_font_size * unit_value),
        Token::Dimension { value, unit, .. } => dimension_to_px(*value, unit, parent_font_size),
        // **A unitless zero is a valid CSS length**, and `font-size: 0` is one of the most common
        // idioms on the web — it kills the whitespace gap between `inline-block`s and it is half of
        // the image-replacement recipe (`text-indent: -9999px; font-size: 0`). Falling through to
        // `None` here left the size INHERITED, so text the author had explicitly zeroed rendered at
        // full size. Stylo gets this right; MinimalCascade did not, and the two cascades disagreeing
        // about whether text is visible is exactly the class of divergence ADR-011 exists for.
        Token::Number { value, .. } if *value == 0.0 => Some(0.0),
        _ => None,
    })
}

/// Parse a color: named, `#rgb`/`#rgba`/`#rrggbb`/`#rrggbbaa`, or `rgb()`/`rgba()`.
pub fn parse_color(input: &str) -> Option<Rgba> {
    let s = input.trim();
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex(hex);
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("rgb") {
        return parse_rgb_func(&lower);
    }
    if lower.starts_with("hsl") {
        return parse_hsl_func(&lower);
    }
    named_color(&lower)
}

/// Parse `hsl()` / `hsla()` — hue in degrees (bare number or `deg`), saturation/lightness
/// as percentages, optional `/ alpha` or 4th component. Comma- or space-separated.
fn parse_hsl_func(s: &str) -> Option<Rgba> {
    let open = s.find('(')?;
    let close = s.rfind(')')?;
    // `get`, not `[..]`: a `)` before the `(` (e.g. `hsl)(`) makes the range invalid; it is not a color.
    let inner = s.get(open + 1..close)?.replace('/', " ");
    let parts: Vec<&str> = inner
        .split([',', ' '])
        .filter(|t| !t.trim().is_empty())
        .collect();
    if parts.len() < 3 {
        return None;
    }
    let hue: f32 = parts[0]
        .trim()
        .trim_end_matches("deg")
        .trim()
        .parse()
        .ok()?;
    let sat: f32 = parts[1].trim().trim_end_matches('%').trim().parse().ok()?;
    let light: f32 = parts[2].trim().trim_end_matches('%').trim().parse().ok()?;
    let a = if parts.len() >= 4 {
        let raw = parts[3].trim();
        let v: f32 = raw.trim_end_matches('%').parse().ok()?;
        let v = if raw.contains('%') { v / 100.0 } else { v };
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    } else {
        255
    };
    let (r, g, b) = hsl_to_rgb(hue, sat / 100.0, light / 100.0);
    Some(Rgba::new(r, g, b, a))
}

/// HSL → RGB (CSS Color 4). `h` in degrees, `s`/`l` in `0..=1`.
fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let h = h.rem_euclid(360.0) / 360.0;
    let hue = |p: f32, q: f32, mut t: f32| -> f32 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 1.0 / 2.0 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let (r, g, b) = if s == 0.0 {
        (l, l, l)
    } else {
        let q = if l < 0.5 {
            l * (1.0 + s)
        } else {
            l + s - l * s
        };
        let p = 2.0 * l - q;
        (
            hue(p, q, h + 1.0 / 3.0),
            hue(p, q, h),
            hue(p, q, h - 1.0 / 3.0),
        )
    };
    (
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    )
}

fn parse_hex(hex: &str) -> Option<Rgba> {
    let h = hex.as_bytes();
    let nib = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    match hex.len() {
        3 | 4 => {
            let mut v = [0u8; 4];
            v[3] = 15; // default alpha nibble
            for (i, &c) in h.iter().enumerate() {
                let n = nib(c)?;
                v[i] = n;
            }
            Some(Rgba::new(v[0] * 17, v[1] * 17, v[2] * 17, v[3] * 17))
        }
        6 | 8 => {
            let byte = |i: usize| -> Option<u8> { Some(nib(h[i])? * 16 + nib(h[i + 1])?) };
            let a = if hex.len() == 8 { byte(6)? } else { 255 };
            Some(Rgba::new(byte(0)?, byte(2)?, byte(4)?, a))
        }
        _ => None,
    }
}

fn parse_rgb_func(s: &str) -> Option<Rgba> {
    let open = s.find('(')?;
    let close = s.rfind(')')?;
    // `get`, not `[..]`: a `)` before the `(` (e.g. `rgb)(`) makes the range invalid; it is not a color.
    let inner = s.get(open + 1..close)?;
    // Accept comma- or space-separated; ignore an optional `/ alpha`.
    let inner = inner.replace('/', " ");
    let nums: Vec<&str> = inner
        .split([',', ' '])
        .filter(|t| !t.trim().is_empty())
        .collect();
    if nums.len() < 3 {
        return None;
    }
    let comp = |t: &str| -> Option<u8> {
        if let Some(pct) = t.strip_suffix('%') {
            let p: f32 = pct.trim().parse().ok()?;
            Some((p / 100.0 * 255.0).round().clamp(0.0, 255.0) as u8)
        } else {
            let n: f32 = t.trim().parse().ok()?;
            Some(n.round().clamp(0.0, 255.0) as u8)
        }
    };
    let r = comp(nums[0])?;
    let g = comp(nums[1])?;
    let b = comp(nums[2])?;
    let a = if nums.len() >= 4 {
        let av: f32 = nums[3].trim().trim_end_matches('%').parse().ok()?;
        let av = if nums[3].contains('%') {
            av / 100.0
        } else {
            av
        };
        (av * 255.0).round().clamp(0.0, 255.0) as u8
    } else {
        255
    };
    Some(Rgba::new(r, g, b, a))
}

/// A compact subset of the CSS named colors — enough for common content.
fn named_color(name: &str) -> Option<Rgba> {
    let c = |r, g, b| Some(Rgba::new(r, g, b, 255));
    match name {
        "transparent" => Some(Rgba::TRANSPARENT),
        "black" => c(0, 0, 0),
        "white" => c(255, 255, 255),
        "red" => c(255, 0, 0),
        "green" => c(0, 128, 0),
        "blue" => c(0, 0, 255),
        "lime" => c(0, 255, 0),
        "yellow" => c(255, 255, 0),
        "cyan" | "aqua" => c(0, 255, 255),
        "magenta" | "fuchsia" => c(255, 0, 255),
        "gray" | "grey" => c(128, 128, 128),
        "silver" => c(192, 192, 192),
        "maroon" => c(128, 0, 0),
        "olive" => c(128, 128, 0),
        "teal" => c(0, 128, 128),
        "navy" => c(0, 0, 128),
        "purple" => c(128, 0, 128),
        "orange" => c(255, 165, 0),
        "pink" => c(255, 192, 203),
        "brown" => c(165, 42, 42),
        "gold" => c(255, 215, 0),
        "lightgray" | "lightgrey" => c(211, 211, 211),
        "darkgray" | "darkgrey" => c(169, 169, 169),
        "whitesmoke" => c(245, 245, 245),
        "lightblue" => c(173, 216, 230),
        "steelblue" => c(70, 130, 180),
        "dodgerblue" => c(30, 144, 255),
        "royalblue" => c(65, 105, 225),
        "rebeccapurple" => c(102, 51, 153),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(parse_color("#f00"), Some(Rgba::new(255, 0, 0, 255)));
        assert_eq!(parse_color("#00ff00"), Some(Rgba::new(0, 255, 0, 255)));
        assert_eq!(parse_color("#0000ff80").unwrap().a, 128);
        assert_eq!(
            parse_color("rgb(10, 20, 30)"),
            Some(Rgba::new(10, 20, 30, 255))
        );
        assert_eq!(parse_color("rgba(0,0,0,0.5)").unwrap().a, 128);
        assert_eq!(
            parse_color("rebeccapurple"),
            Some(Rgba::new(102, 51, 153, 255))
        );
        assert_eq!(parse_color("nonsense"), None);
        // hsl(): red, green, a mid-grey, and hsla with alpha.
        assert_eq!(
            parse_color("hsl(0, 100%, 50%)"),
            Some(Rgba::new(255, 0, 0, 255))
        );
        assert_eq!(
            parse_color("hsl(120 100% 50%)"),
            Some(Rgba::new(0, 255, 0, 255))
        );
        assert_eq!(
            parse_color("hsl(0, 0%, 50%)"),
            Some(Rgba::new(128, 128, 128, 255))
        );
        assert_eq!(parse_color("hsla(240, 100%, 50%, 0.5)").unwrap().a, 128);
        assert_eq!(
            parse_color("hsl(240deg 100% 50%)"),
            Some(Rgba::new(0, 0, 255, 255))
        );
    }

    /// W7.S5.a (fuzz finds, `docs/sprint/w7/fuzz-repros/css_parse-parse_dim-charboundary.bin`): these
    /// inputs panicked the parser on a byte index that landed inside a multibyte char, or on a `)`
    /// before the `(` in rgb()/hsl(). A page's CSS must never abort the engine; the result is just "no value".
    #[test]
    fn hostile_multibyte_and_reversed_parens_never_panic() {
        for v in [
            "2J:.ѻ",       // the fuzz repro: byte 5 falls inside a 2-byte char
            "calc(à",      // calc prefix followed by a multibyte char
            "calc(1 à 2)", // multibyte char at a tokenizer step
            "à calc(1px)", // multibyte char before the calc prefix
        ] {
            std::hint::black_box(parse_dim(v, 16.0));
        }
        assert_eq!(parse_dim("2J:.ѻ", 16.0), Dim::Auto);
        assert_eq!(parse_dim("calc(à", 16.0), Dim::Auto);
        assert_eq!(parse_color("rgb)("), None);
        assert_eq!(parse_color("hsl)("), None);
        assert_eq!(parse_color("hsl)x("), None);
    }

    #[test]
    fn lengths() {
        assert_eq!(parse_dim("12px", 16.0), Dim::Px(12.0));
        assert_eq!(parse_dim("2em", 16.0), Dim::Px(32.0));
        assert_eq!(parse_dim("50%", 16.0), Dim::Percent(50.0));
        assert_eq!(parse_dim("auto", 16.0), Dim::Auto);
        assert_eq!(parse_dim("0", 16.0), Dim::Px(0.0));
        assert_eq!(resolve_font_size("150%", 16.0), Some(24.0));
        assert_eq!(resolve_font_size("large", 16.0), Some(18.0));
    }
}

#[cfg(test)]
mod calc_tests {
    use super::*;
    #[test]
    fn calc_full_evaluator() {
        // additive
        assert_eq!(
            parse_dim("calc(100% - 60px)", 16.0),
            Dim::Calc {
                px: -60.0,
                pct: 100.0
            }
        );
        // multiplication / division by a number
        assert_eq!(parse_dim("calc(100% / 3)", 16.0), Dim::Percent(100.0 / 3.0));
        assert_eq!(parse_dim("calc(50px * 2)", 16.0), Dim::Px(100.0));
        assert_eq!(parse_dim("calc(2 * 30px)", 16.0), Dim::Px(60.0));
        // parens + precedence
        assert_eq!(
            parse_dim("calc((100% - 20px) / 2)", 16.0),
            Dim::Calc {
                px: -10.0,
                pct: 50.0
            }
        );
        // nested calc
        assert_eq!(
            parse_dim("calc(100% - calc(10px + 10px))", 16.0),
            Dim::Calc {
                px: -20.0,
                pct: 100.0
            }
        );
        // unary minus
        assert_eq!(parse_dim("calc(-5px + 10px)", 16.0), Dim::Px(5.0));
        // em units inside calc
        assert_eq!(parse_dim("calc(2em + 8px)", 16.0), Dim::Px(40.0));
    }
}
